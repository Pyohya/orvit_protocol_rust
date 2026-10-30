//! 입력 소스에서 엔진으로 넘어가는 데이터.
//!
//! 프레임은 전부 크기가 고정된 값이라 힙 할당 없이 채널로 넘어간다.

use std::time::Instant;

use glam::{Quat, Vec3};
use orvit_vmc::arkit::ARKIT_COUNT;
use orvit_vmc::{BONE_COUNT, BoneMask, HumanBone, Side};
use serde::{Deserialize, Serialize};

use crate::math::Transform;

/// 바디 트래킹 백엔드
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    #[serde(rename = "chingmu")]
    ChingMu,
    #[serde(rename = "optitrack")]
    OptiTrack,
    Vicon,
    /// 네트워크로 받는 다른 VMC performer
    VmcIn,
}

impl Backend {
    pub const ALL: [Backend; 4] = [Backend::ChingMu, Backend::OptiTrack, Backend::Vicon, Backend::VmcIn];

    pub fn label(self) -> &'static str {
        match self {
            Backend::ChingMu => "ChingMu",
            Backend::OptiTrack => "OptiTrack",
            Backend::Vicon => "Vicon",
            Backend::VmcIn => "VMC In",
        }
    }
}

/// 백엔드 안의 트래킹 대상 한 명 (ChingMu human id, NatNet skeleton id, Vicon subject
/// index, VMC-In listener id)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SubjectId {
    pub backend: Backend,
    pub id: u32,
}

/// prop을 움직일 수 있는 rigid body나 tracker
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PropSourceId {
    pub backend: Backend,
    pub id: u32,
}

/// Unity 공간 humanoid 포즈.
///
/// bone마다 *실제로 있는* humanoid 부모([`BoneMask::resolved_parent`]) 기준 transform을
/// 갖는다. VMC `Bone/Pos`에 싣는 값이 바로 이거다. `Hips`는 VMC root 기준 위치라서 root를
/// 안 보내면 그대로 world 위치가 된다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyPose {
    pub bones: [Transform; BONE_COUNT],
    pub mask: BoneMask,
}

impl Default for BodyPose {
    fn default() -> Self {
        Self { bones: [Transform::IDENTITY; BONE_COUNT], mask: BoneMask::EMPTY }
    }
}

impl BodyPose {
    #[inline]
    pub fn get(&self, b: HumanBone) -> Option<&Transform> {
        self.mask.contains(b).then(|| &self.bones[b.index()])
    }

    #[inline]
    pub fn set(&mut self, b: HumanBone, t: Transform) {
        self.bones[b.index()] = t;
        self.mask.insert(b);
    }

    pub fn clear(&mut self) {
        self.mask = BoneMask::EMPTY;
    }

    /// FK로 구한 world(root 공간) transform
    pub fn world(&self) -> [Option<Transform>; BONE_COUNT] {
        let mut out = [None; BONE_COUNT];
        for b in self.mask.topological() {
            let local = self.bones[b.index()];
            out[b.index()] = Some(match self.mask.resolved_parent(b) {
                Some(p) => out[p.index()].unwrap_or(Transform::IDENTITY).mul(&local),
                None => local,
            });
        }
        out
    }

    /// 샘플 하나가 튀어도 수신 측까지 가지 않게 non-finite bone은 뺀다.
    pub fn sanitize(&mut self) {
        for b in self.mask.iter() {
            if !self.bones[b.index()].is_finite() {
                self.mask.remove(b);
            }
        }
    }
}

/// ARKit-52 blendshape weights from one face device, already filtered and in 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceFrame {
    pub values: [f32; ARKIT_COUNT],
    /// Head rotation from the tracker, Unity space, when the device reports it.
    pub head: Option<Quat>,
}

impl Default for FaceFrame {
    fn default() -> Self {
        Self { values: [0.0; ARKIT_COUNT], head: None }
    }
}

/// Glove slider channels (StretchSense Hand Engine "slider/all").
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GloveSliders {
    pub thumb_bend: [f32; 3],
    pub thumb_splay: f32,
    pub index_bend: [f32; 3],
    pub middle_bend: [f32; 3],
    pub ring_bend: [f32; 3],
    pub pinky_bend: [f32; 3],
    pub global_splay: f32,
    /// Index, middle, ring, pinky.
    pub splay: [f32; 4],
}

/// Finger rotations for one hand, local to each bone's humanoid parent. Index order is
/// `Finger::ALL × Phalanx` (thumb proximal first, little distal last).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandPose {
    pub bones: [Transform; 15],
}

#[derive(Debug, Clone, PartialEq)]
pub enum HandInput {
    Sliders(GloveSliders),
    Pose(Box<HandPose>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropSample {
    pub pos: Vec3,
    pub rot: Quat,
    pub tracked: bool,
}

/// Status a source reports about itself; drives the UI and logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkState {
    Stopped,
    Connecting,
    Connected,
    /// Waiting before the next reconnect attempt.
    Retrying,
    Error(String),
}

/// A subject or device a source can see right now, for the mapping UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Discovered {
    pub id: u32,
    pub name: String,
    pub detail: String,
}

/// Everything a source can tell the engine.
#[derive(Debug, Clone)]
pub enum SourceEvent {
    Body {
        subject: SubjectId,
        pose: Box<BodyPose>,
        at: Instant,
    },
    Face {
        device: u32,
        frame: FaceFrame,
        at: Instant,
    },
    Hand {
        performer: u32,
        side: Side,
        input: HandInput,
        at: Instant,
    },
    Prop {
        source: PropSourceId,
        sample: PropSample,
        at: Instant,
    },
    /// Source link state, keyed by a stable source name ("chingmu", "face", ...).
    Status {
        source: &'static str,
        state: LinkState,
        detail: String,
    },
    /// Replaces the list of subjects/devices a source currently sees.
    Discovered {
        source: &'static str,
        kind: DiscoveredKind,
        items: Vec<Discovered>,
    },
    /// Extra per-glove information (battery, staged state).
    GloveInfo {
        performer: u32,
        side: Side,
        name: String,
        battery: Option<f32>,
        staged: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiscoveredKind {
    Subjects(Backend),
    Props(Backend),
    FaceDevices,
    Gloves,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_fk_skips_missing_bones() {
        let mut p = BodyPose::default();
        p.set(HumanBone::Hips, Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY));
        p.set(HumanBone::Spine, Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::from_rotation_z(0.5)));
        p.set(HumanBone::Chest, Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY));
        // No UpperChest/Neck: Head hangs off Chest.
        p.set(HumanBone::Head, Transform::new(Vec3::new(0.0, 0.3, 0.0), Quat::IDENTITY));
        let w = p.world();
        let head = w[HumanBone::Head.index()].unwrap();
        let chest = w[HumanBone::Chest.index()].unwrap();
        let expected = chest.pos + chest.rot * Vec3::new(0.0, 0.3, 0.0);
        assert!((head.pos - expected).length() < 1e-5);
    }

    #[test]
    fn sanitize_drops_nan() {
        let mut p = BodyPose::default();
        p.set(HumanBone::Hips, Transform::new(Vec3::NAN, Quat::IDENTITY));
        p.set(HumanBone::Spine, Transform::IDENTITY);
        p.sanitize();
        assert!(!p.mask.contains(HumanBone::Hips));
        assert!(p.mask.contains(HumanBone::Spine));
    }
}
