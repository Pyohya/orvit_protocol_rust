//! UI용 엔진 상태 스냅샷. 1초에 몇 번씩 새로 올린다.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use orvit_vmc::Side;

use crate::frame::{BodyPose, Discovered, DiscoveredKind, FaceFrame, LinkState};

/// 구간마다 센 이벤트 빈도.
///
/// 패킷이 몰려 오면 간격이 수십 µs라 1/Δt로 재면 수만 Hz가 나온다. 그래서 `WINDOW` 동안
/// 들어온 개수를 그 시간으로 나눈다.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rate {
    hz: f32,
    last: Option<Instant>,
    /// 지금 세고 있는 구간의 첫 이벤트
    since: Option<Instant>,
    /// `since` 뒤로 들어온 이벤트 수
    count: u32,
}

const WINDOW: Duration = Duration::from_millis(500);
/// 이만큼 끊겼다 다시 들어오면 처음부터 다시 센다
const STALE: Duration = Duration::from_secs(1);

impl Rate {
    pub fn tick(&mut self, now: Instant) {
        let stale = self.last.is_none_or(|t| now.saturating_duration_since(t) >= STALE);
        self.last = Some(now);
        let since = match self.since {
            Some(s) if !stale => s,
            _ => {
                self.since = Some(now);
                self.count = 0;
                self.hz = 0.0;
                return;
            }
        };
        self.count += 1;
        let span = now.saturating_duration_since(since);
        if span >= WINDOW {
            self.hz = self.count as f32 / span.as_secs_f32();
            self.since = Some(now);
            self.count = 0;
        }
    }

    /// 빈도(Hz). 이벤트가 끊기면 0
    pub fn hz(&self, now: Instant) -> f32 {
        match self.last {
            Some(t) if now.saturating_duration_since(t) < STALE => self.hz,
            _ => 0.0,
        }
    }

    pub fn last(&self) -> Option<Instant> {
        self.last
    }
}

#[derive(Debug, Clone)]
pub struct SourceStatus {
    pub state: LinkState,
    pub detail: String,
    pub since: Instant,
}

#[derive(Debug, Clone, Default)]
pub struct ActorTelemetry {
    pub id: u32,
    pub name: String,
    pub enabled: bool,
    pub body_hz: f32,
    pub face_hz: f32,
    pub hand_hz: [f32; 2],
    pub body_age_ms: Option<u64>,
    pub face_age_ms: Option<u64>,
    pub hand_age_ms: [Option<u64>; 2],
    /// 마지막으로 보낸 포즈 (미러링 후). 3D 뷰용
    pub pose: Option<BodyPose>,
    pub face: Option<FaceFrame>,
    pub targets: Vec<String>,
    pub frames_sent: u64,
    /// 재생 중인 테이크가 이 액터 출력으로 보내는 중. 그동안 실시간 입력은 안 보낸다
    pub on_playback: bool,
}

#[derive(Debug, Clone)]
pub struct GloveTelemetry {
    pub performer: u32,
    pub side: Side,
    pub name: String,
    pub battery: Option<f32>,
    pub staged: bool,
    pub hz: f32,
}

#[derive(Debug, Clone)]
pub struct PropTelemetry {
    pub name: String,
    pub tracked: bool,
    pub pos: glam::Vec3,
    pub hz: f32,
}

#[derive(Debug, Clone, Default)]
pub struct RecordingTelemetry {
    pub active: bool,
    pub take: String,
    pub elapsed_s: f32,
    pub frames: u64,
    pub actors: Vec<u32>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Telemetry {
    pub sources: BTreeMap<&'static str, SourceStatus>,
    pub discovered: BTreeMap<DiscoveredKindKey, Vec<Discovered>>,
    pub actors: Vec<ActorTelemetry>,
    pub gloves: Vec<GloveTelemetry>,
    pub props: Vec<PropTelemetry>,
    pub datagrams: u64,
    pub bytes: u64,
    pub send_errors: u64,
    pub last_send_error: Option<String>,
    pub output_paused: bool,
    pub playback_active: bool,
    pub recording: RecordingTelemetry,
    pub face_hz: BTreeMap<u32, f32>,
    pub subject_hz: BTreeMap<(crate::frame::Backend, u32), f32>,
    /// 엔진이 이벤트 하나를 처리하다 패닉한 횟수. 0이 아니면 버그다
    pub engine_faults: u64,
}

/// `BTreeMap` 키로 쓰려고 순서를 매긴 `DiscoveredKind`
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiscoveredKindKey(pub u8, pub u8);

impl From<DiscoveredKind> for DiscoveredKindKey {
    fn from(k: DiscoveredKind) -> Self {
        match k {
            DiscoveredKind::Subjects(b) => DiscoveredKindKey(0, b as u8),
            DiscoveredKind::Props(b) => DiscoveredKindKey(1, b as u8),
            DiscoveredKind::FaceDevices => DiscoveredKindKey(2, 0),
            DiscoveredKind::Gloves => DiscoveredKindKey(3, 0),
        }
    }
}

impl Telemetry {
    pub fn discovered(&self, kind: DiscoveredKind) -> &[Discovered] {
        self.discovered.get(&kind.into()).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bursts_do_not_inflate_the_rate() {
        // 120 Hz를 33 ms마다 4개씩 30 µs 간격으로 몰아 받는 경우
        let t0 = Instant::now();
        let mut r = Rate::default();
        let mut max = 0.0f32;
        for burst in 0..90u64 {
            for i in 0..4u64 {
                let at = t0 + Duration::from_micros(burst * 33_333 + i * 30);
                r.tick(at);
                max = max.max(r.hz(at));
            }
        }
        let end = t0 + Duration::from_micros(90 * 33_333);
        assert!((r.hz(end) - 120.0).abs() < 12.0, "{} Hz", r.hz(end));
        assert!(max < 140.0, "peak {max} Hz");
    }

    #[test]
    fn steady_stream_and_gaps() {
        let t0 = Instant::now();
        let mut r = Rate::default();
        let mut at = t0;
        for i in 0..120u32 {
            at = t0 + Duration::from_secs_f64(i as f64 / 60.0);
            r.tick(at);
        }
        assert!((r.hz(at) - 60.0).abs() < 1.0, "{} Hz", r.hz(at));
        assert_eq!(r.hz(at + Duration::from_secs(2)), 0.0);
        // 끊겼다 다시 들어오면 예전 구간을 섞지 않는다
        let back = at + Duration::from_secs(5);
        for i in 0..60u32 {
            r.tick(back + Duration::from_secs_f64(i as f64 / 30.0));
        }
        let last = back + Duration::from_secs_f64(59.0 / 30.0);
        assert!((r.hz(last) - 30.0).abs() < 1.0, "{} Hz", r.hz(last));
    }
}
