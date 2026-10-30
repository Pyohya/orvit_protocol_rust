//! 녹화 화면 커브 보기용 데이터. 테이크 한 트랙의 채널 값을 시간 버킷으로 줄여서 보낸다.
//! 버킷마다 min/max를 같이 보내서 줄여도 튀는 값이 사라지지 않는다.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use glam::Quat;
use orvit_core::math::unity_euler_deg;
use orvit_core::recording::orv::{FrameRef, TrackInfo};
use orvit_core::recording::{OrvTake, TakeManifest};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct CurvesDto {
    pub track: String,
    pub frames: usize,
    pub start_ms: f64,
    pub end_ms: f64,
    /// 버킷 하나의 길이(ms). i번째 버킷은 start_ms + i * bucket_ms부터
    pub bucket_ms: f64,
    pub bones: Vec<String>,
    pub blendshapes: Vec<String>,
    pub fingers: Vec<String>,
    pub props: Vec<String>,
    pub series: Vec<SeriesDto>,
}

#[derive(Debug, Serialize)]
pub struct SeriesDto {
    pub id: String,
    /// 버킷별 최솟값과 최댓값, 그 구간에 프레임이 없으면 null
    pub min: Vec<Option<f32>>,
    pub max: Vec<Option<f32>>,
}

/// 테이크의 `track`번 트랙에서 `channels`를 최대 `max_points`개 버킷으로 줄여 읽는다.
///
/// 채널 id는 `body:Hips:px`처럼 `<묶음>:<이름>:<성분>`이다. 묶음은 body, fingers, props,
/// 성분은 px py pz(위치), qx qy qz qw(쿼터니언), ex ey ez(Unity 오일러 각, 도)다.
/// 표정은 `face:jawOpen`처럼 성분 없이 쓴다. 테이크에 없는 채널은 빠진다.
#[tauri::command]
pub async fn take_curves(path: String, track: usize, channels: Vec<String>, max_points: usize) -> Result<CurvesDto, String> {
    tauri::async_runtime::spawn_blocking(move || load(Path::new(&path), track, &channels, max_points))
        .await
        .map_err(|e| e.to_string())?
}

fn load(path: &Path, track: usize, channels: &[String], max_points: usize) -> Result<CurvesDto, String> {
    let (file, name) = track_file(path, track)?;
    let take = cached(&file)?;
    let mut out = sample(&take, channels, max_points);
    out.track = name
        .or_else(|| take.header.performer_name.clone())
        .unwrap_or_else(|| file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    Ok(out)
}

fn track_file(path: &Path, track: usize) -> Result<(PathBuf, Option<String>), String> {
    if !path.extension().is_some_and(|e| e == "orvs") {
        return Ok((path.to_path_buf(), None));
    }
    let m: TakeManifest =
        orvit_core::config::load_json(path).map_err(|e| format!("테이크 정보를 읽지 못했어요: {e}"))?;
    let t = m.tracks.get(track).ok_or_else(|| format!("{}번 트랙이 없어요", track + 1))?;
    // 매니페스트 폴더 밖 파일은 열지 않음
    if Path::new(&t.file).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(format!("트랙 파일 경로가 테이크 폴더 밖을 가리켜요: {}", t.file));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    Ok((dir.join(&t.file), Some(t.name.clone())))
}

/// 마지막으로 읽은 트랙 하나. 채널을 바꾸거나 창 크기가 바뀔 때마다 gzip을 다시 풀지 않으려고 둔다.
static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
type Cached = (PathBuf, Option<SystemTime>, Arc<OrvTake>);

fn cached(file: &Path) -> Result<Arc<OrvTake>, String> {
    let stamp = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, s, take)) = c.as_ref()
        && p == file
        && *s == stamp
    {
        return Ok(take.clone());
    }
    let take = Arc::new(OrvTake::load(file).map_err(|e| format!("테이크를 읽지 못했어요: {e}"))?);
    *c = Some((file.to_path_buf(), stamp, take.clone()));
    Ok(take)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Group {
    Body,
    Face,
    Fingers,
    Props,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Comp {
    Pos(usize),
    Quat(usize),
    Euler(usize),
    Value,
}

struct Channel {
    id: String,
    group: Group,
    index: usize,
    comp: Comp,
    prev_q: Option<Quat>,
    prev_e: Option<f32>,
}

impl Channel {
    fn parse(id: &str, t: &TrackInfo) -> Option<Self> {
        let (group, rest) = id.split_once(':')?;
        let (group, names, name, comp) = match group {
            "face" => (Group::Face, &t.blendshape_names, rest, Comp::Value),
            "body" | "fingers" | "props" => {
                let (name, comp) = rest.rsplit_once(':')?;
                let comp = match comp {
                    "px" => Comp::Pos(0),
                    "py" => Comp::Pos(1),
                    "pz" => Comp::Pos(2),
                    "qx" => Comp::Quat(0),
                    "qy" => Comp::Quat(1),
                    "qz" => Comp::Quat(2),
                    "qw" => Comp::Quat(3),
                    "ex" => Comp::Euler(0),
                    "ey" => Comp::Euler(1),
                    "ez" => Comp::Euler(2),
                    _ => return None,
                };
                match group {
                    "body" => (Group::Body, &t.bone_names, name, comp),
                    "fingers" => (Group::Fingers, &t.finger_bone_names, name, comp),
                    _ => (Group::Props, &t.prop_names, name, comp),
                }
            }
            _ => return None,
        };
        let index = names.iter().position(|n| n == name)?;
        Some(Self { id: id.to_string(), group, index, comp, prev_q: None, prev_e: None })
    }

    fn value(&mut self, f: &FrameRef) -> Option<f32> {
        let data = match self.group {
            Group::Body => f.body,
            Group::Face => f.face,
            Group::Fingers => f.fingers,
            Group::Props => f.props,
        };
        if self.comp == Comp::Value {
            return data.get(self.index).copied().filter(|v| v.is_finite());
        }
        let e = data.get(self.index * 7..self.index * 7 + 7)?;
        let v = match self.comp {
            Comp::Pos(c) => e[c],
            Comp::Quat(c) => {
                // q와 -q는 같은 회전이라 직전 값과 같은 쪽으로 맞춰서 선이 뒤집히지 않게 한다.
                let mut q = Quat::from_xyzw(e[3], e[4], e[5], e[6]);
                if self.prev_q.is_some_and(|p| p.dot(q) < 0.0) {
                    q = -q;
                }
                self.prev_q = Some(q);
                q.to_array()[c]
            }
            Comp::Euler(c) => {
                let q = Quat::from_xyzw(e[3], e[4], e[5], e[6]);
                if !q.is_finite() || q.length_squared() < 1e-12 {
                    return None;
                }
                let mut a = unity_euler_deg(q.normalize())[c];
                // ±180도 경계에서 360 점프하지 않게 직전 값 근처로 펼침
                if let Some(p) = self.prev_e {
                    a += 360.0 * ((p - a) / 360.0).round();
                }
                self.prev_e = Some(a);
                a
            }
            Comp::Value => unreachable!(),
        };
        v.is_finite().then_some(v)
    }
}

fn sample(take: &OrvTake, channels: &[String], max_points: usize) -> CurvesDto {
    let h = &take.header.tracks;
    let start_ms = take.first_ms();
    let end_ms = take.last_ms();
    let n = max_points.clamp(1, 4096).min(take.len().max(1));
    let bucket_ms = (end_ms - start_ms).max(1e-3) / n as f64;
    let mut chans: Vec<Channel> = channels.iter().filter_map(|c| Channel::parse(c, h)).collect();
    let mut series: Vec<SeriesDto> =
        chans.iter().map(|c| SeriesDto { id: c.id.clone(), min: vec![None; n], max: vec![None; n] }).collect();

    // 버킷별 min/max
    for i in 0..take.len() {
        let f = take.frame(i);
        let b = (((f.t_ms - start_ms) / bucket_ms).max(0.0) as usize).min(n - 1);
        for (ch, s) in chans.iter_mut().zip(series.iter_mut()) {
            if let Some(v) = ch.value(&f) {
                s.min[b] = Some(s.min[b].map_or(v, |m: f32| m.min(v)));
                s.max[b] = Some(s.max[b].map_or(v, |m: f32| m.max(v)));
            }
        }
    }

    CurvesDto {
        track: String::new(),
        frames: take.len(),
        start_ms,
        end_ms,
        bucket_ms,
        bones: h.bone_names.clone(),
        blendshapes: h.blendshape_names.clone(),
        fingers: h.finger_bone_names.clone(),
        props: h.prop_names.clone(),
        series,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orvit_core::recording::orv::{MAGIC, TRACK_BODY, TRACK_FACE};

    /// 본 두 개(Hips, Head)와 표정 하나(jawOpen)짜리 테이크를 메모리에서 만든다.
    fn take(frames: &[(f64, u8, [f32; 14], f32)]) -> OrvTake {
        let header = serde_json::json!({
            "version": 1, "fps": 60.0, "totalFrames": 0, "durationMs": 0.0, "performerId": 0,
            "recordedAt": "2026-10-30T00:00:00Z",
            "tracks": { "boneNames": ["Hips", "Head"], "blendshapeNames": ["jawOpen"] },
        });
        let text = serde_json::to_vec(&header).unwrap();
        let mut b = MAGIC.to_vec();
        b.extend_from_slice(&(text.len() as u32).to_be_bytes());
        b.extend_from_slice(&text);
        for (t, mask, body, face) in frames {
            b.extend_from_slice(&t.to_be_bytes());
            b.push(*mask);
            if mask & TRACK_BODY != 0 {
                body.iter().for_each(|v| b.extend_from_slice(&v.to_be_bytes()));
            }
            if mask & TRACK_FACE != 0 {
                b.extend_from_slice(&face.to_be_bytes());
            }
        }
        OrvTake::parse(&b).unwrap()
    }

    fn body(hips_x: f32, head: Quat) -> [f32; 14] {
        [hips_x, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.5, 0.0, head.x, head.y, head.z, head.w]
    }

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn buckets_keep_spikes() {
        let frames: Vec<_> = (0..1000)
            .map(|i| (i as f64 * 10.0, TRACK_BODY, body(if i == 500 { 5.0 } else { 0.0 }, Quat::IDENTITY), 0.0))
            .collect();
        let c = sample(&take(&frames), &ids(&["body:Hips:px"]), 10);
        assert_eq!(c.series.len(), 1);
        let s = &c.series[0];
        assert_eq!(s.max.len(), 10);
        let spike = (5000.0 / c.bucket_ms) as usize;
        assert_eq!(s.max[spike], Some(5.0), "버킷 하나에 1프레임짜리 스파이크도 남음");
        assert_eq!(s.min[spike], Some(0.0));
        assert!(s.max.iter().enumerate().all(|(i, v)| i == spike || *v == Some(0.0)));
        assert_eq!(c.bones, ["Hips", "Head"]);
    }

    #[test]
    fn unknown_channels_are_dropped_and_tracks_follow_the_mask() {
        let frames: Vec<_> = (0..20)
            .map(|i| {
                let mask = if i % 2 == 0 { TRACK_BODY | TRACK_FACE } else { TRACK_BODY };
                (i as f64 * 16.0, mask, body(0.0, Quat::IDENTITY), i as f32 / 20.0)
            })
            .collect();
        let c = sample(&take(&frames), &ids(&["face:jawOpen", "body:Nope:px", "body:Hips:pw", "face:eyeBlinkLeft"]), 20);
        assert_eq!(c.series.len(), 1);
        let jaw = &c.series[0];
        assert_eq!(jaw.id, "face:jawOpen");
        assert_eq!(jaw.max.iter().flatten().count(), 10, "표정 없는 프레임은 건너뜀");
        assert_eq!(jaw.max.iter().flatten().fold(0.0f32, |a, b| a.max(*b)), 0.9);
    }

    #[test]
    fn quaternion_sign_and_euler_stay_continuous() {
        // Y축으로 170도 -> 190도, 쿼터니언 부호는 프레임마다 뒤집어서 저장
        let frames: Vec<_> = (0..21)
            .map(|i| {
                let q = Quat::from_rotation_y((170.0 + i as f32).to_radians());
                (i as f64 * 10.0, TRACK_BODY, body(0.0, if i % 2 == 0 { q } else { -q }), 0.0)
            })
            .collect();
        let c = sample(&take(&frames), &ids(&["body:Head:qw", "body:Head:ey"]), 21);
        let qw: Vec<f32> = c.series[0].max.iter().flatten().copied().collect();
        assert!(qw.windows(2).all(|w| (w[0] - w[1]).abs() < 0.02), "{qw:?}");
        let ey: Vec<f32> = c.series[1].max.iter().flatten().copied().collect();
        assert!((ey[0] - 170.0).abs() < 0.01 && (ey[20] - 190.0).abs() < 0.01, "{ey:?}");
        assert!(ey.windows(2).all(|w| (w[1] - w[0] - 1.0).abs() < 0.01));
    }

    #[test]
    fn manifest_track_must_stay_in_the_take_folder() {
        let dir = std::env::temp_dir().join(format!("orvit-curves-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.orvs");
        let m = serde_json::json!({ "tracks": [
            { "performerId": 0, "name": "하루", "file": "하루.orv" },
            { "performerId": 1, "name": "미오", "file": "../미오.orv" },
        ]});
        std::fs::write(&path, m.to_string()).unwrap();
        let (file, name) = track_file(&path, 0).unwrap();
        assert_eq!(file, dir.join("하루.orv"));
        assert_eq!(name.as_deref(), Some("하루"));
        assert!(track_file(&path, 1).is_err());
        assert!(track_file(&path, 2).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
