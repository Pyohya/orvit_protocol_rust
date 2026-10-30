//! Unity `HumanBodyBones`. VMC는 이 이름을 bone 이름으로 그대로 쓴다.

use serde::{Deserialize, Serialize};

macro_rules! human_bones {
    ($($name:ident = $idx:literal => $parent:ident),* $(,)?) => {
        /// 값은 `UnityEngine.HumanBodyBones`와 같다.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[repr(u8)]
        pub enum HumanBone {
            $($name = $idx),*
        }

        impl HumanBone {
            pub const ALL: [HumanBone; 55] = [$(HumanBone::$name),*];

            pub const fn name(self) -> &'static str {
                match self { $(HumanBone::$name => stringify!($name)),* }
            }

            /// 전체 Unity humanoid 계층 기준의 부모. 중간 optional bone은 skeleton에 따라 없을 수
            /// 있으니 [`BoneMask::resolved_parent`] 참고
            pub const fn nominal_parent(self) -> Option<HumanBone> {
                match self { $(HumanBone::$name => human_bones!(@parent $parent)),* }
            }

            pub fn from_name(name: &str) -> Option<HumanBone> {
                match name { $(stringify!($name) => Some(HumanBone::$name),)* _ => None }
            }
        }
    };
    (@parent None) => { None };
    (@parent $p:ident) => { Some(HumanBone::$p) };
}

human_bones! {
    Hips = 0 => None,
    LeftUpperLeg = 1 => Hips,
    RightUpperLeg = 2 => Hips,
    LeftLowerLeg = 3 => LeftUpperLeg,
    RightLowerLeg = 4 => RightUpperLeg,
    LeftFoot = 5 => LeftLowerLeg,
    RightFoot = 6 => RightLowerLeg,
    Spine = 7 => Hips,
    Chest = 8 => Spine,
    Neck = 9 => UpperChest,
    Head = 10 => Neck,
    LeftShoulder = 11 => UpperChest,
    RightShoulder = 12 => UpperChest,
    LeftUpperArm = 13 => LeftShoulder,
    RightUpperArm = 14 => RightShoulder,
    LeftLowerArm = 15 => LeftUpperArm,
    RightLowerArm = 16 => RightUpperArm,
    LeftHand = 17 => LeftLowerArm,
    RightHand = 18 => RightLowerArm,
    LeftToes = 19 => LeftFoot,
    RightToes = 20 => RightFoot,
    LeftEye = 21 => Head,
    RightEye = 22 => Head,
    Jaw = 23 => Head,
    LeftThumbProximal = 24 => LeftHand,
    LeftThumbIntermediate = 25 => LeftThumbProximal,
    LeftThumbDistal = 26 => LeftThumbIntermediate,
    LeftIndexProximal = 27 => LeftHand,
    LeftIndexIntermediate = 28 => LeftIndexProximal,
    LeftIndexDistal = 29 => LeftIndexIntermediate,
    LeftMiddleProximal = 30 => LeftHand,
    LeftMiddleIntermediate = 31 => LeftMiddleProximal,
    LeftMiddleDistal = 32 => LeftMiddleIntermediate,
    LeftRingProximal = 33 => LeftHand,
    LeftRingIntermediate = 34 => LeftRingProximal,
    LeftRingDistal = 35 => LeftRingIntermediate,
    LeftLittleProximal = 36 => LeftHand,
    LeftLittleIntermediate = 37 => LeftLittleProximal,
    LeftLittleDistal = 38 => LeftLittleIntermediate,
    RightThumbProximal = 39 => RightHand,
    RightThumbIntermediate = 40 => RightThumbProximal,
    RightThumbDistal = 41 => RightThumbIntermediate,
    RightIndexProximal = 42 => RightHand,
    RightIndexIntermediate = 43 => RightIndexProximal,
    RightIndexDistal = 44 => RightIndexIntermediate,
    RightMiddleProximal = 45 => RightHand,
    RightMiddleIntermediate = 46 => RightMiddleProximal,
    RightMiddleDistal = 47 => RightMiddleIntermediate,
    RightRingProximal = 48 => RightHand,
    RightRingIntermediate = 49 => RightRingProximal,
    RightRingDistal = 50 => RightRingIntermediate,
    RightLittleProximal = 51 => RightHand,
    RightLittleIntermediate = 52 => RightLittleProximal,
    RightLittleDistal = 53 => RightLittleIntermediate,
    UpperChest = 54 => Chest,
}

pub const BONE_COUNT: usize = 55;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Side {
    Center,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Finger {
    Thumb,
    Index,
    Middle,
    Ring,
    Little,
}

impl Finger {
    pub const ALL: [Finger; 5] = [Finger::Thumb, Finger::Index, Finger::Middle, Finger::Ring, Finger::Little];
}

/// 손가락 마디
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Phalanx {
    Proximal,
    Intermediate,
    Distal,
}

impl HumanBone {
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Option<HumanBone> {
        Self::ALL.iter().copied().find(|b| b.index() == i)
    }

    pub fn side(self) -> Side {
        let n = self.name();
        if n.starts_with("Left") {
            Side::Left
        } else if n.starts_with("Right") {
            Side::Right
        } else {
            Side::Center
        }
    }

    pub fn is_finger(self) -> bool {
        (24..=53).contains(&(self as u8))
    }

    /// Unity humanoid avatar 필수 bone. 나머지는 optional
    pub fn is_required(self) -> bool {
        use HumanBone::*;
        matches!(
            self,
            Hips | Spine
                | Chest
                | Head
                | LeftUpperArm
                | RightUpperArm
                | LeftLowerArm
                | RightLowerArm
                | LeftHand
                | RightHand
                | LeftUpperLeg
                | RightUpperLeg
                | LeftLowerLeg
                | RightLowerLeg
                | LeftFoot
                | RightFoot
        )
    }

    /// 좌우 반대쪽 bone. 가운데 bone은 자기 자신
    pub fn mirrored(self) -> HumanBone {
        let i = self as u8;
        let m = match i {
            1..=6 | 11..=22 => {
                // 이 범위는 좌우가 번갈아 나온다 (홀수 왼쪽, 짝수 오른쪽). 발가락 19/20, 눈 21/22도 같음
                if i % 2 == 1 { i + 1 } else { i - 1 }
            }
            24..=38 => i + 15,
            39..=53 => i - 15,
            _ => i,
        };
        Self::from_index(m as usize).unwrap_or(self)
    }

    pub fn finger_bone(side: Side, finger: Finger, phalanx: Phalanx) -> Option<HumanBone> {
        let base = match side {
            Side::Left => 24,
            Side::Right => 39,
            Side::Center => return None,
        };
        let f = finger as usize * 3;
        let p = phalanx as usize;
        Self::from_index(base + f + p)
    }
}

/// skeleton에 있는 bone 집합. `UpperChest`, `Neck` 같은 optional bone이 빠졌을 때 부모를
/// 찾는 데 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BoneMask(u64);

impl BoneMask {
    pub const EMPTY: BoneMask = BoneMask(0);
    pub const ALL: BoneMask = BoneMask((1u64 << BONE_COUNT) - 1);

    #[inline]
    pub fn contains(self, b: HumanBone) -> bool {
        self.0 & (1 << b as u8) != 0
    }

    #[inline]
    pub fn insert(&mut self, b: HumanBone) {
        self.0 |= 1 << b as u8;
    }

    #[inline]
    pub fn remove(&mut self, b: HumanBone) {
        self.0 &= !(1 << b as u8);
    }

    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = HumanBone> {
        HumanBone::ALL.into_iter().filter(move |b| self.contains(*b))
    }

    /// 있는 bone 중 가장 가까운 조상
    pub fn resolved_parent(self, b: HumanBone) -> Option<HumanBone> {
        let mut p = b.nominal_parent();
        while let Some(pb) = p {
            if self.contains(pb) {
                return Some(pb);
            }
            p = pb.nominal_parent();
        }
        None
    }

    /// 있는 bone만, 부모가 자식보다 먼저 오는 순서로
    pub fn topological(self) -> impl Iterator<Item = HumanBone> {
        TOPO_ORDER.into_iter().filter(move |b| self.contains(*b))
    }
}

/// 전체 계층을 부모 먼저 나열한 순서
const TOPO_ORDER: [HumanBone; 55] = {
    use HumanBone::*;
    [
        Hips,
        Spine,
        Chest,
        UpperChest,
        Neck,
        Head,
        LeftEye,
        RightEye,
        Jaw,
        LeftShoulder,
        LeftUpperArm,
        LeftLowerArm,
        LeftHand,
        RightShoulder,
        RightUpperArm,
        RightLowerArm,
        RightHand,
        LeftUpperLeg,
        LeftLowerLeg,
        LeftFoot,
        LeftToes,
        RightUpperLeg,
        RightLowerLeg,
        RightFoot,
        RightToes,
        LeftThumbProximal,
        LeftThumbIntermediate,
        LeftThumbDistal,
        LeftIndexProximal,
        LeftIndexIntermediate,
        LeftIndexDistal,
        LeftMiddleProximal,
        LeftMiddleIntermediate,
        LeftMiddleDistal,
        LeftRingProximal,
        LeftRingIntermediate,
        LeftRingDistal,
        LeftLittleProximal,
        LeftLittleIntermediate,
        LeftLittleDistal,
        RightThumbProximal,
        RightThumbIntermediate,
        RightThumbDistal,
        RightIndexProximal,
        RightIndexIntermediate,
        RightIndexDistal,
        RightMiddleProximal,
        RightMiddleIntermediate,
        RightMiddleDistal,
        RightRingProximal,
        RightRingIntermediate,
        RightRingDistal,
        RightLittleProximal,
        RightLittleIntermediate,
        RightLittleDistal,
    ]
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_match_unity() {
        for (i, b) in HumanBone::ALL.iter().enumerate() {
            assert_eq!(b.index(), i, "{b:?}");
        }
        assert_eq!(HumanBone::UpperChest as u8, 54);
        assert_eq!(HumanBone::LeftThumbProximal as u8, 24);
        assert_eq!(HumanBone::RightLittleDistal as u8, 53);
    }

    #[test]
    fn names_roundtrip() {
        for b in HumanBone::ALL {
            assert_eq!(HumanBone::from_name(b.name()), Some(b));
        }
    }

    #[test]
    fn mirror_is_involution_and_swaps_sides() {
        for b in HumanBone::ALL {
            let m = b.mirrored();
            assert_eq!(m.mirrored(), b);
            match b.side() {
                Side::Left => assert_eq!(m.name(), b.name().replacen("Left", "Right", 1)),
                Side::Right => assert_eq!(m.name(), b.name().replacen("Right", "Left", 1)),
                Side::Center => assert_eq!(m, b),
            }
        }
    }

    #[test]
    fn topo_order_is_complete_and_parent_first() {
        let mut seen = BoneMask::EMPTY;
        for b in TOPO_ORDER {
            if let Some(p) = b.nominal_parent() {
                assert!(seen.contains(p), "{b:?} before parent {p:?}");
            }
            seen.insert(b);
        }
        assert_eq!(seen, BoneMask::ALL);
    }

    #[test]
    fn missing_optional_bones_resolve_to_ancestor() {
        let mut m = BoneMask::EMPTY;
        for b in [HumanBone::Hips, HumanBone::Spine, HumanBone::Chest, HumanBone::Head, HumanBone::LeftUpperArm] {
            m.insert(b);
        }
        assert_eq!(m.resolved_parent(HumanBone::Head), Some(HumanBone::Chest));
        assert_eq!(m.resolved_parent(HumanBone::LeftUpperArm), Some(HumanBone::Chest));
        assert_eq!(m.resolved_parent(HumanBone::Hips), None);
    }

    #[test]
    fn finger_lookup() {
        assert_eq!(
            HumanBone::finger_bone(Side::Right, Finger::Ring, Phalanx::Intermediate),
            Some(HumanBone::RightRingIntermediate)
        );
        assert_eq!(
            HumanBone::finger_bone(Side::Left, Finger::Thumb, Phalanx::Proximal),
            Some(HumanBone::LeftThumbProximal)
        );
    }
}
