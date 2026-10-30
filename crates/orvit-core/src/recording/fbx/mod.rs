//! FBX export of a take.
//!
//! Two modes, as in the old app:
//! - bones only: a skeleton built from the recorded humanoid bones, with their animation;
//! - on a character: the take's animation written onto the skeleton (and blendshapes) of
//!   the character FBX it was recorded with. Everything else in that file is kept as is.
//!
//! Axes and units follow the old exporter: Unity's left-handed metres become right-handed
//! Y-up centimetres, rotations are FBX Euler angles in degrees, and keys sit on the
//! recorded timestamps unless a frame rate is given.

pub mod binary;
mod face;
mod generate;
mod rig;
mod scene;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use glam::{DQuat, DVec3, EulerRot};
use orvit_vmc::{BoneMask, HumanBone};

use super::orv::{FrameRef, OrvError, OrvTake};

/// FBX time units per second.
pub const KTIME_PER_SEC: f64 = 46_186_158_000.0;
const MAX_KEYS: usize = 5_000_000;

#[derive(Debug, Clone, Default)]
pub struct FbxOptions {
    /// Resample at this rate. `None` keeps one key per recorded frame.
    pub fps: Option<f64>,
    /// Character FBX to put the animation on. `None` writes a bare skeleton.
    pub character: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct FbxReport {
    pub frames: usize,
    pub bones: usize,
    pub face_channels: usize,
    pub warnings: Vec<String>,
}

/// Why a character FBX doesn't fit the take.
#[derive(Debug, Clone)]
pub struct Issue {
    pub code: &'static str,
    pub message: String,
}

fn issue(code: &'static str, message: String) -> Issue {
    Issue { code, message }
}

#[derive(Debug, thiserror::Error)]
pub enum FbxError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("녹화를 읽지 못했어요: {0}")]
    Take(#[from] OrvError),
    #[error("캐릭터 FBX를 읽지 못했어요: {0}")]
    Character(String),
    #[error("{0}")]
    Data(String),
    #[error("{}", mismatch_text(.0))]
    Mismatch(Vec<Issue>),
}

fn mismatch_text(issues: &[Issue]) -> String {
    let mut s = String::from("캐릭터 FBX가 녹화와 맞지 않아요: ");
    s.push_str(&issues.iter().take(3).map(|i| i.message.as_str()).collect::<Vec<_>>().join(" / "));
    if issues.len() > 3 {
        s.push_str(&format!(" 외 {}개", issues.len() - 3));
    }
    s
}

fn data(msg: impl Into<String>) -> FbxError {
    FbxError::Data(msg.into())
}

/// Next to the take: `Kim_1.fbx`, or `Kim_1_retargeted.fbx` on a character.
pub fn default_out(take: &Path, character: bool) -> PathBuf {
    if character { super::sibling(take, "_retargeted.fbx") } else { super::sibling(take, ".fbx") }
}

/// Loads `source`, converts it and writes `out`.
pub fn export_file(source: &Path, opts: &FbxOptions, out: &Path) -> Result<FbxReport, FbxError> {
    if super::same_path(source, out) || opts.character.as_deref().is_some_and(|c| super::same_path(c, out)) {
        return Err(data("원본 파일과 다른 저장 경로를 골라 주세요"));
    }
    let take = OrvTake::load(source)?;
    let (bytes, report) = to_bytes(&take, opts)?;
    std::fs::write(out, bytes)?;
    Ok(report)
}

pub fn to_bytes(take: &OrvTake, opts: &FbxOptions) -> Result<(Vec<u8>, FbxReport), FbxError> {
    let skel = skeleton(take)?;
    let keys = keys(take, opts.fps)?;
    let tracks = &take.header.tracks;
    let mut warnings = Vec::new();
    let (bytes, bones, face_channels) = match &opts.character {
        None => {
            if skel.joints.is_empty() {
                return Err(data(
                    "FBX로 내보내려면 몸(Body) 녹화가 필요해요. 얼굴만 녹화했다면 표정이 있는 캐릭터 FBX에 적용해 주세요",
                ));
            }
            if !skel.skipped.is_empty() {
                warnings.push(format!("휴머노이드 본이 아니라서 뺀 본이 있어요: {}", skel.skipped.join(", ")));
            }
            if !tracks.blendshape_names.is_empty() {
                warnings.push(
                    "얼굴 표정은 넣지 않았어요. 캐릭터 FBX에 적용하거나 Unity .anim으로 따로 내보내 주세요".into(),
                );
            }
            let clip = sample(take, &keys, &skel.joints)?;
            let doc = generate::skeleton_document(&skel.joints, &clip, &keys);
            (binary::write(&doc).map_err(|e| data(e.0))?, skel.joints.len(), 0)
        }
        Some(path) => {
            if skel.joints.is_empty() && tracks.blendshape_names.is_empty() {
                return Err(data("캐릭터에 적용할 몸이나 얼굴 녹화가 없어요"));
            }
            let doc = binary::parse(&std::fs::read(path)?).map_err(|e| FbxError::Character(e.0))?;
            rig::apply(take, &keys, &skel, doc, &mut warnings)?
        }
    };
    if !tracks.prop_names.is_empty() {
        warnings.push("소품 모션은 FBX에 넣지 않았어요".into());
    }
    Ok((bytes, FbxReport { frames: keys.ktime.len(), bones, face_channels, warnings }))
}

// Skeleton

#[derive(Debug, Clone, Copy)]
enum Col {
    Body(usize),
    Finger(usize),
}

#[derive(Debug, Clone)]
struct Joint {
    name: String,
    bone: HumanBone,
    parent: Option<usize>,
    col: Col,
}

struct Skeleton {
    /// Depth first from Hips, parents before children.
    joints: Vec<Joint>,
    /// Recorded names that aren't humanoid bones.
    skipped: Vec<String>,
}

/// Humanoid hierarchy of the recorded bones. Old takes may carry `meta.skeletonParents`,
/// which wins over the nominal humanoid parent.
fn skeleton(take: &OrvTake) -> Result<Skeleton, FbxError> {
    let t = &take.header.tracks;
    let mut found: Vec<(HumanBone, Col)> = Vec::new();
    let mut skipped = Vec::new();
    let named = t.bone_names.iter().enumerate().map(|(i, n)| (n, Col::Body(i)));
    let fingers = t.finger_bone_names.iter().enumerate().map(|(i, n)| (n, Col::Finger(i)));
    for (name, col) in named.chain(fingers) {
        match HumanBone::from_name(name) {
            Some(b) if !found.iter().any(|(x, _)| *x == b) => found.push((b, col)),
            Some(_) => {}
            None => skipped.push(name.clone()),
        }
    }
    if found.is_empty() {
        return Ok(Skeleton { joints: Vec::new(), skipped });
    }
    let mut mask = BoneMask::EMPTY;
    for (b, _) in &found {
        mask.insert(*b);
    }
    if !mask.contains(HumanBone::Hips) {
        return Err(data("FBX로 내보내려면 Hips가 들어 있는 몸 녹화가 필요해요"));
    }
    let saved = take.header.meta.as_ref().and_then(|m| m.get("skeletonParents")).and_then(|v| v.as_object());
    let parent_of = |b: HumanBone| -> Option<HumanBone> {
        if b == HumanBone::Hips {
            return None;
        }
        let mut p = match saved.and_then(|s| s.get(b.name())).and_then(|v| v.as_str()).and_then(HumanBone::from_name) {
            Some(p) if p != b => Some(p),
            _ => b.nominal_parent(),
        };
        while let Some(pb) = p {
            if mask.contains(pb) {
                return Some(pb);
            }
            p = pb.nominal_parent();
        }
        None
    };
    let parents: Vec<Option<HumanBone>> = found.iter().map(|(b, _)| parent_of(*b)).collect();

    fn visit(
        b: HumanBone,
        parent: Option<usize>,
        found: &[(HumanBone, Col)],
        parents: &[Option<HumanBone>],
        out: &mut Vec<Joint>,
    ) {
        let Some(&(_, col)) = found.iter().find(|(x, _)| *x == b) else { return };
        out.push(Joint { name: b.name().to_string(), bone: b, parent, col });
        let me = out.len() - 1;
        for (k, (c, _)) in found.iter().enumerate() {
            if parents[k] == Some(b) {
                visit(*c, Some(me), found, parents, out);
            }
        }
    }
    let mut joints = Vec::with_capacity(found.len());
    visit(HumanBone::Hips, None, &found, &parents, &mut joints);
    if joints.len() != found.len() {
        return Err(data("골반(Hips)에 이어지지 않는 녹화 본이 있어요"));
    }
    Ok(Skeleton { joints, skipped })
}

// Key times

struct Keys {
    /// Take time of each key, ms.
    t_ms: Vec<f64>,
    ktime: Vec<i64>,
    /// Interpolate between recorded frames (resampling) instead of holding the last one.
    lerp: bool,
    fps: f64,
}

fn ktime(sec: f64) -> i64 {
    (sec * KTIME_PER_SEC).round() as i64
}

fn keys(take: &OrvTake, fps: Option<f64>) -> Result<Keys, FbxError> {
    if take.is_empty() {
        return Err(data("빈 녹화예요"));
    }
    let valid = |f: &f64| f.is_finite() && *f > 0.0;
    let t0 = take.first_ms();
    match fps.filter(valid) {
        Some(f) => {
            let span = (take.last_ms() - t0).max(0.0);
            let n = (span / 1000.0 * f).floor() as usize + 1;
            if n > MAX_KEYS {
                return Err(data("프레임 수가 너무 많아요. fps를 낮춰 주세요"));
            }
            Ok(Keys {
                t_ms: (0..n).map(|k| t0 + k as f64 * 1000.0 / f).collect(),
                ktime: (0..n).map(|k| ktime(k as f64 / f)).collect(),
                lerp: true,
                fps: f,
            })
        }
        None => {
            let mut t_ms = Vec::with_capacity(take.len());
            let mut kt: Vec<i64> = Vec::with_capacity(take.len());
            for i in 0..take.len() {
                let t = take.frame(i).t_ms;
                let k = ktime((t - t0) / 1000.0);
                if kt.last().is_some_and(|&last| k <= last) {
                    return Err(data("녹화 프레임 시간이 앞으로 가지 않는 구간이 있어요. fps를 지정해 다시 내보내 주세요"));
                }
                t_ms.push(t);
                kt.push(k);
            }
            Ok(Keys { t_ms, ktime: kt, lerp: false, fps: Some(take.header.fps).filter(valid).unwrap_or(60.0) })
        }
    }
}

/// Recorded frames (a, b) and blend weight for each key, over the frames that carry one
/// track. Before the first such frame the first one is held, so a late-starting track
/// doesn't collapse to zero.
fn spans(take: &OrvTake, keys: &Keys, has: impl Fn(&FrameRef) -> bool) -> Option<Vec<(usize, usize, f64)>> {
    let frames: Vec<usize> = (0..take.len()).filter(|&i| has(&take.frame(i))).collect();
    if frames.is_empty() {
        return None;
    }
    let at = |i: usize| take.frame(frames[i]).t_ms;
    Some(
        keys.t_ms
            .iter()
            .map(|&t| {
                let j = frames.partition_point(|&f| take.frame(f).t_ms <= t);
                match (j.checked_sub(1), (j < frames.len()).then_some(j)) {
                    (Some(a), Some(b)) if keys.lerp => {
                        let (ta, tb) = (at(a), at(b));
                        let w = if tb > ta { (t - ta) / (tb - ta) } else { 0.0 };
                        (frames[a], frames[b], w)
                    }
                    (Some(a), _) => (frames[a], frames[a], 0.0),
                    (None, Some(b)) => (frames[b], frames[b], 0.0),
                    (None, None) => unreachable!(),
                }
            })
            .collect(),
    )
}

// Sampling

/// Per joint, per key: local position (cm, right-handed) and rotation (right-handed).
struct Clip {
    pos: Vec<Vec<DVec3>>,
    rot: Vec<Vec<DQuat>>,
}

fn sample(take: &OrvTake, keys: &Keys, joints: &[Joint]) -> Result<Clip, FbxError> {
    let body = spans(take, keys, |f| !f.body.is_empty());
    let fingers = spans(take, keys, |f| !f.fingers.is_empty());
    let mut clip = Clip { pos: Vec::with_capacity(joints.len()), rot: Vec::with_capacity(joints.len()) };
    for j in joints {
        let (spans, c) = match j.col {
            Col::Body(c) => (&body, c),
            Col::Finger(c) => (&fingers, c),
        };
        let Some(spans) = spans else { return Err(data(format!("본 데이터가 없는 녹화예요: {}", j.name))) };
        let read = |i: usize| -> Result<(DVec3, DQuat), FbxError> {
            let f = take.frame(i);
            let s = if matches!(j.col, Col::Body(_)) { f.body } else { f.fingers };
            let v = &s[c * 7..c * 7 + 7];
            if v.iter().any(|x| !x.is_finite()) {
                return Err(data(format!("본 데이터에 올바르지 않은 값이 있어요: {}", j.name)));
            }
            // Unity left-handed -> right-handed (reflect Z), metres -> cm.
            let q = DQuat::from_xyzw(-v[3] as f64, -v[4] as f64, v[5] as f64, v[6] as f64);
            if q.length() < 1e-8 {
                return Err(data(format!("회전 값이 비어 있는 본이 있어요: {}", j.name)));
            }
            let p = DVec3::new(v[0] as f64, v[1] as f64, -v[2] as f64) * 100.0;
            Ok((p, q.normalize()))
        };
        let mut pos = Vec::with_capacity(spans.len());
        let mut rot = Vec::with_capacity(spans.len());
        for &(a, b, w) in spans {
            let (pa, qa) = read(a)?;
            if a == b || w <= 0.0 {
                pos.push(pa);
                rot.push(qa);
            } else {
                let (pb, qb) = read(b)?;
                let qb = if qa.dot(qb) < 0.0 { -qb } else { qb };
                pos.push(pa.lerp(pb, w));
                rot.push(qa.slerp(qb, w).normalize());
            }
        }
        clip.pos.push(pos);
        clip.rot.push(rot);
    }
    Ok(clip)
}

// FBX Euler angles

/// Rotation from FBX Euler angles (degrees, stored X Y Z) for `RotationOrder` 0..=5.
/// Order "ABC" applies A first, so the matrix is R_C * R_B * R_A.
fn fbx_rot(deg: DVec3, order: u8) -> DQuat {
    let x = DQuat::from_rotation_x(deg.x.to_radians());
    let y = DQuat::from_rotation_y(deg.y.to_radians());
    let z = DQuat::from_rotation_z(deg.z.to_radians());
    match order {
        1 => y * z * x,
        2 => x * z * y,
        3 => z * x * y,
        4 => y * x * z,
        5 => x * y * z,
        _ => z * y * x,
    }
}

/// Inverse of [`fbx_rot`].
fn fbx_euler(q: DQuat, order: u8) -> DVec3 {
    let (v, rot) = match order {
        1 => (q.to_euler(EulerRot::YZX), [2, 0, 1]),
        2 => (q.to_euler(EulerRot::XZY), [0, 2, 1]),
        3 => (q.to_euler(EulerRot::ZXY), [1, 2, 0]),
        4 => (q.to_euler(EulerRot::YXZ), [1, 0, 2]),
        5 => (q.to_euler(EulerRot::XYZ), [0, 1, 2]),
        _ => (q.to_euler(EulerRot::ZYX), [2, 1, 0]),
    };
    // `rot[k]` is the position of axis k (x, y, z) in glam's returned tuple.
    let a = [v.0, v.1, v.2];
    DVec3::new(a[rot[0]], a[rot[1]], a[rot[2]]) * (180.0 / std::f64::consts::PI)
}

/// Euler curves in degrees that stay continuous: each key takes whichever of the two
/// equivalent solutions, unwrapped by whole turns, lies nearest the previous key. The old
/// exporter only unwrapped, so a turn past 90 degrees about the middle axis flipped the
/// other two by 180 between neighbouring keys.
fn euler_curves(rot: &[DQuat], order: u8) -> [Vec<f32>; 3] {
    // Middle axis of the rotation sequence; its dual is (a + 180, 180 - b, c + 180).
    let mid = match order {
        1 | 2 => 2,
        3 | 4 => 0,
        _ => 1,
    };
    let mut out = [Vec::with_capacity(rot.len()), Vec::with_capacity(rot.len()), Vec::with_capacity(rot.len())];
    let mut prev: Option<DVec3> = None;
    for &q in rot {
        let mut e = fbx_euler(q, order);
        if let Some(p) = prev {
            let near = |mut v: DVec3| {
                for k in 0..3 {
                    v[k] += 360.0 * ((p[k] - v[k]) / 360.0).round();
                }
                v
            };
            let mut dual = e + DVec3::splat(180.0);
            dual[mid] = 180.0 - e[mid];
            let (a, b) = (near(e), near(dual));
            e = if b.distance_squared(p) < a.distance_squared(p) { b } else { a };
        }
        prev = Some(e);
        for k in 0..3 {
            out[k].push(e[k] as f32);
        }
    }
    out
}
