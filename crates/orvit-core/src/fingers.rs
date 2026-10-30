//! Glove sliders -> finger bone rotations, driven by per-character retarget models.
//!
//! A model (`models/*.json`) lists, per hand, joints with a bend driver, a bend range, the
//! start/end rotation of the bend, and a splay driver with the fully-splayed rotation at
//! both ends of the bend. For bend `t` and splay `s`:
//!
//! ```text
//! bent    = slerp(startQuatBend,  endQuatBend,  t)
//! splayed = slerp(startQuatSplay, endQuatSplay, t)   // splay pose at the same bend
//! final   = slerp(bent, splayed, s)
//! ```
//!
//! A joint may appear several times with consecutive `bendStart..bendEnd` ranges (the
//! thumb metacarpal uses 0-0.5 and 0.5-1).

use std::path::Path;

use glam::{Quat, Vec3};
use orvit_vmc::{Finger, HumanBone, Phalanx, Side};
use serde::Deserialize;

use crate::frame::{GloveSliders, HandPose};
use crate::math::{Transform, slerp};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JointJson {
    joint_name: String,
    bend_driver: String,
    #[serde(default)]
    bend_start: Option<f32>,
    #[serde(default)]
    bend_end: Option<f32>,
    start_quat_bend: [f32; 4],
    end_quat_bend: [f32; 4],
    #[serde(default)]
    splay_driver: Option<String>,
    #[serde(default = "identity4")]
    start_quat_splay: [f32; 4],
    #[serde(default = "identity4")]
    end_quat_splay: [f32; 4],
    #[serde(default)]
    bone_loc: [f32; 3],
}

fn identity4() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ModelJson {
    #[serde(default)]
    left: Vec<JointJson>,
    #[serde(default)]
    right: Vec<JointJson>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    None,
    ThumbBend(u8),
    ThumbSplay,
    IndexBend(u8),
    MiddleBend(u8),
    RingBend(u8),
    PinkyBend(u8),
    GlobalSplay,
    IndexSplay,
    MiddleSplay,
    RingSplay,
    PinkySplay,
}

impl Driver {
    fn parse(s: &str) -> Option<Driver> {
        let bend = |prefix: &str| -> Option<u8> {
            let n: u8 = s.strip_prefix(prefix)?.parse().ok()?;
            (1..=3).contains(&n).then_some(n - 1)
        };
        Some(match s {
            "" | "None" | "none" => Driver::None,
            "thumbSplay" => Driver::ThumbSplay,
            "globalSplay" => Driver::GlobalSplay,
            "indexSplay" => Driver::IndexSplay,
            "middleSplay" => Driver::MiddleSplay,
            "ringSplay" => Driver::RingSplay,
            "pinkySplay" | "littleSplay" => Driver::PinkySplay,
            _ => bend("thumbBend")
                .map(Driver::ThumbBend)
                .or_else(|| bend("indexBend").map(Driver::IndexBend))
                .or_else(|| bend("middleBend").map(Driver::MiddleBend))
                .or_else(|| bend("ringBend").map(Driver::RingBend))
                .or_else(|| bend("pinkyBend").or_else(|| bend("littleBend")).map(Driver::PinkyBend))?,
        })
    }

    pub fn read(self, s: &GloveSliders) -> f32 {
        match self {
            Driver::None => 0.0,
            Driver::ThumbBend(i) => s.thumb_bend[i as usize],
            Driver::ThumbSplay => s.thumb_splay,
            Driver::IndexBend(i) => s.index_bend[i as usize],
            Driver::MiddleBend(i) => s.middle_bend[i as usize],
            Driver::RingBend(i) => s.ring_bend[i as usize],
            Driver::PinkyBend(i) => s.pinky_bend[i as usize],
            Driver::GlobalSplay => s.global_splay,
            Driver::IndexSplay => s.splay[0],
            Driver::MiddleSplay => s.splay[1],
            Driver::RingSplay => s.splay[2],
            Driver::PinkySplay => s.splay[3],
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Segment {
    start: f32,
    end: f32,
    bend: (Quat, Quat),
    splay: (Quat, Quat),
    splay_driver: Driver,
}

#[derive(Debug, Clone)]
struct Joint {
    /// Index into the 15-bone hand layout.
    slot: usize,
    bend_driver: Driver,
    loc: Vec3,
    segments: Vec<Segment>,
}

/// A loaded finger retarget model.
#[derive(Debug, Clone)]
pub struct FingerModel {
    pub name: String,
    hands: [Vec<Joint>; 2],
}

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    #[error("joint {joint}: unknown driver '{driver}'")]
    Driver { joint: String, driver: String },
}

fn q(a: [f32; 4]) -> Quat {
    let v = Quat::from_xyzw(a[0], a[1], a[2], a[3]);
    if v.length_squared() < 1e-8 || !v.is_finite() { Quat::IDENTITY } else { v.normalize() }
}

/// Slot in the 15-bone hand layout for a model joint name. The model's metacarpal is
/// Unity's thumb proximal, and so on down the thumb.
fn slot_for(joint: &str) -> Option<usize> {
    let stem = joint.strip_prefix("Left").or_else(|| joint.strip_prefix("Right"))?;
    let (finger, phalanx) = match stem {
        "ThumbMetacarpal" => (Finger::Thumb, Phalanx::Proximal),
        "ThumbProximal" => (Finger::Thumb, Phalanx::Intermediate),
        "ThumbDistal" => (Finger::Thumb, Phalanx::Distal),
        _ => {
            let finger = [
                ("Index", Finger::Index),
                ("Middle", Finger::Middle),
                ("Ring", Finger::Ring),
                ("Little", Finger::Little),
            ]
            .into_iter()
            .find(|(k, _)| stem.starts_with(k))?;
            let rest = &stem[finger.0.len()..];
            let phalanx = match rest {
                "Proximal" => Phalanx::Proximal,
                "Intermediate" => Phalanx::Intermediate,
                "Distal" => Phalanx::Distal,
                _ => return None,
            };
            (finger.1, phalanx)
        }
    };
    Some(finger as usize * 3 + phalanx as usize)
}

/// Humanoid bone for a slot of the 15-bone layout.
pub fn hand_bone(side: Side, slot: usize) -> HumanBone {
    let finger = Finger::ALL[slot / 3];
    let phalanx = [Phalanx::Proximal, Phalanx::Intermediate, Phalanx::Distal][slot % 3];
    HumanBone::finger_bone(side, finger, phalanx).expect("left/right side")
}

impl FingerModel {
    pub fn load(path: &Path) -> Result<Self, ModelError> {
        let text = std::fs::read_to_string(path)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Self::parse(&name, &text)
    }

    pub fn parse(name: &str, text: &str) -> Result<Self, ModelError> {
        let json: ModelJson = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))?;
        let build = |list: &[JointJson]| -> Result<Vec<Joint>, ModelError> {
            let mut joints: Vec<Joint> = Vec::new();
            for j in list {
                let Some(slot) = slot_for(&j.joint_name) else { continue };
                let parse = |d: &str| {
                    Driver::parse(d)
                        .ok_or_else(|| ModelError::Driver { joint: j.joint_name.clone(), driver: d.to_string() })
                };
                let bend_driver = parse(&j.bend_driver)?;
                let splay_driver = parse(j.splay_driver.as_deref().unwrap_or("None"))?;
                let seg = Segment {
                    start: j.bend_start.unwrap_or(0.0),
                    end: j.bend_end.unwrap_or(1.0),
                    bend: (q(j.start_quat_bend), q(j.end_quat_bend)),
                    splay: (q(j.start_quat_splay), q(j.end_quat_splay)),
                    splay_driver,
                };
                let loc = Vec3::from_array(j.bone_loc);
                match joints.iter_mut().find(|x| x.slot == slot) {
                    Some(existing) => existing.segments.push(seg),
                    None => joints.push(Joint { slot, bend_driver, loc, segments: vec![seg] }),
                }
            }
            for j in &mut joints {
                j.segments.sort_by(|a, b| a.start.total_cmp(&b.start));
            }
            Ok(joints)
        };
        Ok(Self { name: name.to_string(), hands: [build(&json.left)?, build(&json.right)?] })
    }

    /// Evaluates one hand. Slots the model doesn't define keep `fallback`'s value.
    pub fn evaluate(&self, side: Side, sliders: &GloveSliders, out: &mut HandPose) -> u16 {
        let joints = match side {
            Side::Left => &self.hands[0],
            Side::Right => &self.hands[1],
            Side::Center => return 0,
        };
        let mut written = 0u16;
        for j in joints {
            let t = j.bend_driver.read(sliders).clamp(0.0, 1.0);
            let seg =
                j.segments.iter().find(|s| t <= s.end).or(j.segments.last()).expect("joint has at least one segment");
            let span = seg.end - seg.start;
            let local_t = if span.abs() < 1e-6 { 0.0 } else { (t - seg.start) / span };
            let bent = slerp(seg.bend.0, seg.bend.1, local_t);
            let splayed = slerp(seg.splay.0, seg.splay.1, local_t);
            let s = seg.splay_driver.read(sliders);
            let rot = slerp(bent, splayed, s);
            out.bones[j.slot] = Transform::new(j.loc, rot);
            written |= 1 << j.slot;
        }
        written
    }
}

impl Default for HandPose {
    fn default() -> Self {
        Self { bones: [Transform::IDENTITY; 15] }
    }
}

/// Hand Engine null marker (`i32::MIN`); anything this negative means "no data".
const NULL_THRESHOLD: f32 = -1.0e6;

fn slider(v: Option<f32>) -> f32 {
    match v {
        Some(x) if x.is_finite() && x > NULL_THRESHOLD => x,
        _ => 0.0,
    }
}

/// Parses `/v1/animation/slider/all` (26 arguments). Returns performer id, side, sliders.
pub fn parse_slider_all(args: &[orvit_osc::Arg]) -> Option<(u32, Side, GloveSliders)> {
    if args.len() < 22 {
        return None;
    }
    let performer = args[1].as_i32()?;
    if performer < 0 {
        return None;
    }
    let side = if args[2].as_i32()? == 2 { Side::Right } else { Side::Left };
    let f = |i: usize| slider(args.get(i).and_then(|a| a.as_f32()));
    let s = GloveSliders {
        thumb_bend: [f(5), f(6), f(7)],
        thumb_splay: f(8),
        index_bend: [f(9), f(10), f(11)],
        middle_bend: [f(12), f(13), f(14)],
        ring_bend: [f(15), f(16), f(17)],
        pinky_bend: [f(18), f(19), f(20)],
        global_splay: f(21),
        splay: [f(22), f(23), f(24), f(25)],
    };
    Some((performer as u32, side, s))
}

/// Scales slider channels: thumb channels by `thumb`, the rest by `finger`.
pub fn amplify_sliders(s: &GloveSliders, finger: f32, thumb: f32) -> GloveSliders {
    if (finger - 1.0).abs() < 1e-6 && (thumb - 1.0).abs() < 1e-6 {
        return *s;
    }
    let a = |v: f32, k: f32| (v * k).clamp(-1.0, 1.0);
    let a3 = |v: [f32; 3], k: f32| v.map(|x| a(x, k));
    GloveSliders {
        thumb_bend: a3(s.thumb_bend, thumb),
        thumb_splay: a(s.thumb_splay, thumb),
        index_bend: a3(s.index_bend, finger),
        middle_bend: a3(s.middle_bend, finger),
        ring_bend: a3(s.ring_bend, finger),
        pinky_bend: a3(s.pinky_bend, finger),
        global_splay: a(s.global_splay, finger),
        splay: s.splay.map(|x| a(x, finger)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = r#"{
      "revision": "RevG",
      "Left": [
        {"jointName":"LeftIndexProximal","bendDriver":"indexBend1","bendStart":0,"bendEnd":1,
         "startQuatBend":[0,0,0,1],"endQuatBend":[0,0,0.7071068,0.7071068],
         "splayDriver":"globalSplay","startQuatSplay":[0,0.2164396,0,0.976296],
         "endQuatSplay":[0,0,0.7071068,0.7071068],"boneLoc":[-0.077,0,0.0229]},
        {"jointName":"LeftThumbMetacarpal","bendDriver":"thumbBend1","bendStart":0,"bendEnd":0.5,
         "startQuatBend":[0,0,0,1],"endQuatBend":[0,0.3826834,0,0.9238795],
         "splayDriver":"thumbSplay","startQuatSplay":[0,0,0,1],"endQuatSplay":[0,0,0,1],"boneLoc":[0,0,0]},
        {"jointName":"LeftThumbMetacarpal","bendDriver":"thumbBend1","bendStart":0.5,"bendEnd":1,
         "startQuatBend":[0,0.3826834,0,0.9238795],"endQuatBend":[0,0.7071068,0,0.7071068],
         "splayDriver":"thumbSplay","startQuatSplay":[0,0,0,1],"endQuatSplay":[0,0,0,1],"boneLoc":[0,0,0]}
      ],
      "Right": []
    }"#;

    fn angle(q: Quat) -> f32 {
        2.0 * q.w.abs().clamp(-1.0, 1.0).acos()
    }

    #[test]
    fn bend_interpolates() {
        let m = FingerModel::parse("t", MODEL).unwrap();
        let mut out = HandPose::default();
        let s = GloveSliders { index_bend: [0.5, 0.0, 0.0], ..Default::default() };
        let mask = m.evaluate(Side::Left, &s, &mut out);
        let slot = Finger::Index as usize * 3;
        assert!(mask & (1 << slot) != 0);
        assert!((angle(out.bones[slot].rot) - 45f32.to_radians()).abs() < 1e-3);
        assert_eq!(out.bones[slot].pos, Vec3::new(-0.077, 0.0, 0.0229));
        assert_eq!(hand_bone(Side::Left, slot), HumanBone::LeftIndexProximal);
    }

    #[test]
    fn segmented_joint_uses_file_ranges() {
        let m = FingerModel::parse("t", MODEL).unwrap();
        let mut out = HandPose::default();
        for (t, deg) in [(0.25, 22.5f32), (0.5, 45.0), (0.75, 67.5), (1.0, 90.0)] {
            let s = GloveSliders { thumb_bend: [t, 0.0, 0.0], ..Default::default() };
            m.evaluate(Side::Left, &s, &mut out);
            assert!((angle(out.bones[0].rot) - deg.to_radians()).abs() < 1e-3, "t={t}");
        }
    }

    #[test]
    fn splay_blends_toward_splay_pose() {
        let m = FingerModel::parse("t", MODEL).unwrap();
        let mut out = HandPose::default();
        let s = GloveSliders { global_splay: 1.0, ..Default::default() };
        m.evaluate(Side::Left, &s, &mut out);
        let slot = Finger::Index as usize * 3;
        assert!((angle(out.bones[slot].rot) - 25f32.to_radians()).abs() < 1e-2);
    }

    #[test]
    fn real_model_file_loads() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/RAYNOS-chan-1.0.4-Studio.json");
        if path.exists() {
            let m = FingerModel::load(&path).unwrap();
            let mut out = HandPose::default();
            let mask = m.evaluate(Side::Right, &GloveSliders::default(), &mut out);
            assert_eq!(mask.count_ones(), 15);
        }
    }

    #[test]
    fn slider_all_parsing() {
        use orvit_osc::Arg;
        let mut args = vec![Arg::Int(0), Arg::Int(3), Arg::Int(2), Arg::Str("d"), Arg::Str("RevG")];
        for i in 5..26 {
            args.push(Arg::Float(i as f32 / 100.0));
        }
        args[9] = Arg::Int(i32::MIN);
        let (pid, side, s) = parse_slider_all(&args).unwrap();
        assert_eq!(pid, 3);
        assert_eq!(side, Side::Right);
        assert_eq!(s.index_bend[0], 0.0, "null sentinel becomes 0");
        assert_eq!(s.thumb_bend[0], 0.05);
        assert_eq!(s.global_splay, 0.21);
    }

    #[test]
    fn amplification_clamps() {
        let s = GloveSliders { index_bend: [0.8, 0.0, 0.0], thumb_bend: [0.4, 0.0, 0.0], ..Default::default() };
        let a = amplify_sliders(&s, 2.0, 1.5);
        assert_eq!(a.index_bend[0], 1.0);
        assert!((a.thumb_bend[0] - 0.6).abs() < 1e-6);
    }
}
