//! UI용 엔진 상태 스냅샷. 1초에 몇 번씩 새로 올린다.

use std::collections::BTreeMap;
use std::time::Instant;

use orvit_vmc::Side;

use crate::frame::{BodyPose, Discovered, DiscoveredKind, FaceFrame, LinkState};

/// 지수 평활한 이벤트 빈도
#[derive(Debug, Clone, Copy, Default)]
pub struct Rate {
    hz: f32,
    last: Option<Instant>,
}

impl Rate {
    pub fn tick(&mut self, now: Instant) {
        if let Some(prev) = self.last {
            let dt = now.duration_since(prev).as_secs_f32();
            if dt > 0.0 {
                let inst = 1.0 / dt;
                self.hz = if self.hz == 0.0 { inst } else { self.hz + 0.1 * (inst - self.hz) };
            }
        }
        self.last = Some(now);
    }

    /// 빈도(Hz). 이벤트가 끊기면 0
    pub fn hz(&self, now: Instant) -> f32 {
        match self.last {
            Some(t) if now.duration_since(t).as_secs_f32() < 1.0 => self.hz,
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
