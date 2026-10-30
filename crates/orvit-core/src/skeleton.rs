//! Mapping vendor skeletons onto the Unity humanoid.
//!
//! Vendors stream transforms over their own hierarchy, which often has bones the humanoid
//! doesn't (spine segments, twist bones, an avatar root above the hips). [`SkeletonMap`]
//! runs FK over the whole source hierarchy and re-expresses each mapped bone relative to
//! its humanoid parent, which is what VMC expects.

use orvit_vmc::{BoneMask, Finger, HumanBone, Phalanx, Side};

use crate::frame::BodyPose;
use crate::math::Transform;

/// One bone of a vendor skeleton definition.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceBone {
    pub name: String,
    /// Index of the parent in the same list.
    pub parent: Option<usize>,
}

/// Strips namespaces and vendor prefixes: `Avatar:Hips`, `a|b|Hips`, `mixamorig:Hips`,
/// `Skeleton01_Hip`. `skeleton_name` removes a `<name>_` prefix (NatNet/Vicon subject).
pub fn base_name<'a>(raw: &'a str, skeleton_name: Option<&str>) -> &'a str {
    let mut s = raw.trim();
    if let Some(i) = s.rfind(['|', ':']) {
        s = &s[i + 1..];
    }
    if let Some(sk) = skeleton_name.filter(|n| !n.is_empty()) {
        for sep in ['_', '-', ' '] {
            if let Some(rest) = s.strip_prefix(sk).and_then(|r| r.strip_prefix(sep))
                && !rest.is_empty()
            {
                return rest;
            }
        }
    }
    s
}

/// Guesses the humanoid bone for a vendor bone name.
///
/// Covers Unity names, FBX/Mixamo (`LeftUpLeg`, `Spine1`), Motive (`LUArm`, `LThigh`,
/// `LIndex2`), Vicon, Blender style (`Upper_arm.L`, `Thumb Proximal.L`), and ChingMu.
pub fn infer_human_bone(raw: &str) -> Option<HumanBone> {
    let name = base_name(raw, None);
    if name.is_empty() {
        return None;
    }
    if let Some(b) = HumanBone::from_name(name) {
        return Some(b);
    }
    if let Some(b) = lookup_alias(name) {
        return Some(b);
    }
    heuristic(name)
}

fn lookup_alias(name: &str) -> Option<HumanBone> {
    use HumanBone::*;
    const ALIASES: &[(&str, HumanBone)] = &[
        // FBX / Mixamo / Vicon
        ("Spine1", Chest),
        ("Spine2", UpperChest),
        ("LeftArm", LeftUpperArm),
        ("RightArm", RightUpperArm),
        ("LeftForeArm", LeftLowerArm),
        ("RightForeArm", RightLowerArm),
        ("LeftUpLeg", LeftUpperLeg),
        ("RightUpLeg", RightUpperLeg),
        ("LeftLeg", LeftLowerLeg),
        ("RightLeg", RightLowerLeg),
        ("LeftToeBase", LeftToes),
        ("RightToeBase", RightToes),
        // Motive
        ("Hip", Hips),
        ("Ab", Spine),
        ("LShoulder", LeftShoulder),
        ("RShoulder", RightShoulder),
        ("LUArm", LeftUpperArm),
        ("RUArm", RightUpperArm),
        ("LFArm", LeftLowerArm),
        ("RFArm", RightLowerArm),
        ("LHand", LeftHand),
        ("RHand", RightHand),
        ("LThigh", LeftUpperLeg),
        ("RThigh", RightUpperLeg),
        ("LShin", LeftLowerLeg),
        ("RShin", RightLowerLeg),
        ("LFoot", LeftFoot),
        ("RFoot", RightFoot),
        ("LToe", LeftToes),
        ("RToe", RightToes),
    ];
    ALIASES.iter().find(|(a, _)| a.eq_ignore_ascii_case(name)).map(|(_, b)| *b)
}

/// Splits "LeftUpperArm", "upper_arm.L", "L_Thigh", "Thumb Proximal.L" into a side and a
/// lowercase alphanumeric stem.
fn split_side(name: &str) -> (Side, String) {
    let lower: String = name.to_ascii_lowercase();
    let mut side = Side::Center;
    let mut stem = lower.as_str();

    for (suffix, s) in [
        (".l", Side::Left),
        (".r", Side::Right),
        ("_l", Side::Left),
        ("_r", Side::Right),
        (" l", Side::Left),
        (" r", Side::Right),
        ("-l", Side::Left),
        ("-r", Side::Right),
        ("left", Side::Left),
        ("right", Side::Right),
    ] {
        if let Some(rest) = stem.strip_suffix(suffix) {
            side = s;
            stem = rest;
            break;
        }
    }
    if side == Side::Center {
        for (prefix, s) in [
            ("left", Side::Left),
            ("right", Side::Right),
            ("l_", Side::Left),
            ("r_", Side::Right),
            ("l.", Side::Left),
            ("r.", Side::Right),
        ] {
            if let Some(rest) = stem.strip_prefix(prefix) {
                side = s;
                stem = rest;
                break;
            }
        }
    }
    // Motive-style "LThumb1": a single capital L/R followed by another capital.
    if side == Side::Center {
        let b = name.as_bytes();
        if b.len() > 2 && (b[0] == b'L' || b[0] == b'R') && b[1].is_ascii_uppercase() {
            side = if b[0] == b'L' { Side::Left } else { Side::Right };
            stem = &lower[1..];
        }
    }
    let clean: String = stem.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    (side, clean)
}

fn heuristic(name: &str) -> Option<HumanBone> {
    use HumanBone::*;
    let (side, s) = split_side(name);
    let s = s.as_str();
    if s.is_empty()
        || s.contains("twist")
        || s.contains("roll")
        || s.ends_with("end")
        || s.ends_with("nub")
        || s.ends_with("top")
        || s.contains("helper")
    {
        return None;
    }

    // Fingers first: "index", "thumb" etc. would otherwise match "hand"-less rules.
    let finger = [
        ("thumb", Finger::Thumb),
        ("index", Finger::Index),
        ("middle", Finger::Middle),
        ("ring", Finger::Ring),
        ("little", Finger::Little),
        ("pinky", Finger::Little),
        ("pinkie", Finger::Little),
    ]
    .into_iter()
    .find(|(k, _)| s.contains(k));
    if let Some((_, finger)) = finger {
        let phalanx = if s.contains("proximal") || s.ends_with('1') {
            Phalanx::Proximal
        } else if s.contains("intermediate") || s.contains("middle") && finger != Finger::Middle || s.ends_with('2') {
            Phalanx::Intermediate
        } else if s.contains("distal") || s.ends_with('3') {
            Phalanx::Distal
        } else if finger == Finger::Middle && s.matches("middle").count() > 1 {
            Phalanx::Intermediate
        } else {
            return None;
        };
        return HumanBone::finger_bone(side, finger, phalanx);
    }

    let pick = |l: HumanBone, r: HumanBone| match side {
        Side::Left => Some(l),
        Side::Right => Some(r),
        Side::Center => None,
    };

    if side == Side::Center {
        return match s {
            "hips" | "hip" | "pelvis" => Some(Hips),
            "spine" | "spine0" | "ab" | "abdomen" => Some(Spine),
            "spine1" | "chest" => Some(Chest),
            "spine2" | "upperchest" | "chest2" => Some(UpperChest),
            "jaw" => Some(Jaw),
            _ if s.starts_with("neck") => Some(Neck),
            "head" => Some(Head),
            _ => None,
        };
    }

    if s.contains("shoulder") || s.contains("clavicle") || s.contains("collar") {
        return pick(LeftShoulder, RightShoulder);
    }
    if s.contains("forearm") || s.contains("lowerarm") || s == "farm" || s.contains("elbow") {
        return pick(LeftLowerArm, RightLowerArm);
    }
    if s.contains("upperarm") || s == "uarm" || s == "arm" || s == "uparm" {
        return pick(LeftUpperArm, RightUpperArm);
    }
    if s.contains("hand") || s.contains("wrist") {
        return pick(LeftHand, RightHand);
    }
    if s.contains("upleg") || s.contains("upperleg") || s.contains("thigh") || s == "uleg" {
        return pick(LeftUpperLeg, RightUpperLeg);
    }
    if s.contains("lowerleg") || s.contains("shin") || s.contains("calf") || s.contains("knee") || s == "leg" {
        return pick(LeftLowerLeg, RightLowerLeg);
    }
    if s.contains("toe") || s == "ball" {
        return pick(LeftToes, RightToes);
    }
    if s.contains("foot") || s.contains("ankle") {
        return pick(LeftFoot, RightFoot);
    }
    if s == "eye" {
        return pick(LeftEye, RightEye);
    }
    None
}

/// Precomputed mapping from a vendor skeleton to the humanoid.
#[derive(Debug, Clone)]
pub struct SkeletonMap {
    parents: Vec<Option<usize>>,
    /// Source index for each humanoid bone.
    source_of: [Option<usize>; orvit_vmc::BONE_COUNT],
    structure: BoneMask,
    /// Bones above Hips are treated as identity (ChingMu reports Hips in scene space).
    order: Vec<usize>,
    identity_above_hips: Vec<bool>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MapOptions {
    /// Ancestors of Hips contribute nothing; Hips is already in world space.
    pub hips_is_world: bool,
    /// Map finger bones. Off for sources whose finger data is unreliable.
    pub fingers: bool,
}

impl SkeletonMap {
    /// Builds the mapping using `resolve` to name bones (usually [`infer_human_bone`]).
    pub fn build(
        bones: &[SourceBone],
        opts: MapOptions,
        mut resolve: impl FnMut(usize, &str) -> Option<HumanBone>,
    ) -> Self {
        let n = bones.len();
        let parents: Vec<Option<usize>> = bones.iter().map(|b| b.parent.filter(|&p| p < n)).collect();

        // Depth with cycle protection.
        let depth = |mut i: usize| {
            let mut d = 0;
            while let Some(p) = parents[i] {
                d += 1;
                i = p;
                if d > n {
                    return usize::MAX;
                }
            }
            d
        };
        let depths: Vec<usize> = (0..n).map(depth).collect();

        let mut source_of: [Option<usize>; orvit_vmc::BONE_COUNT] = [None; orvit_vmc::BONE_COUNT];
        let mut structure = BoneMask::EMPTY;
        for (i, b) in bones.iter().enumerate() {
            if depths[i] == usize::MAX {
                continue;
            }
            let Some(h) = resolve(i, &b.name) else { continue };
            if h.is_finger() && !opts.fingers {
                continue;
            }
            // Several vendor bones can claim one humanoid bone (Spine2 and Spine3 both
            // look like UpperChest). Keep the one nearest the root; the rest are folded
            // into the chain by FK.
            match source_of[h.index()] {
                Some(prev) if depths[prev] <= depths[i] => {}
                _ => {
                    source_of[h.index()] = Some(i);
                    structure.insert(h);
                }
            }
        }

        // Parent-first evaluation order.
        let mut order: Vec<usize> = (0..n).filter(|&i| depths[i] != usize::MAX).collect();
        order.sort_by_key(|&i| depths[i]);

        let mut identity_above_hips = vec![false; n];
        if opts.hips_is_world
            && let Some(h) = source_of[HumanBone::Hips.index()]
        {
            let mut p = parents[h];
            while let Some(i) = p {
                identity_above_hips[i] = true;
                p = parents[i];
            }
        }

        Self { parents, source_of, structure, order, identity_above_hips }
    }

    pub fn structure(&self) -> BoneMask {
        self.structure
    }

    pub fn source_index(&self, b: HumanBone) -> Option<usize> {
        self.source_of[b.index()]
    }

    pub fn len(&self) -> usize {
        self.parents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
    }

    /// Converts one frame. `locals` are parent-relative transforms in Unity space, indexed
    /// like the definition; `valid[i] == false` drops that humanoid bone from the output
    /// while its data is still used for the chain. `world` is scratch space.
    pub fn apply(
        &self,
        locals: &[Transform],
        valid: impl Fn(usize) -> bool,
        world: &mut Vec<Transform>,
        out: &mut BodyPose,
    ) {
        let n = self.parents.len().min(locals.len());
        world.clear();
        world.resize(self.parents.len(), Transform::IDENTITY);
        for &i in &self.order {
            if i >= n {
                continue;
            }
            let local = if self.identity_above_hips[i] { Transform::IDENTITY } else { locals[i] };
            world[i] = match self.parents[i] {
                Some(p) => world[p].mul(&local),
                None => local,
            };
        }

        out.clear();
        for b in self.structure.topological() {
            let Some(src) = self.source_of[b.index()] else { continue };
            if src >= n || !valid(src) {
                continue;
            }
            let w = world[src];
            let local = match self.structure.resolved_parent(b) {
                Some(p) => {
                    let ps = self.source_of[p.index()].unwrap();
                    world[ps].inverse().mul(&w)
                }
                None => w,
            };
            out.set(b, local);
        }
        out.sanitize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HumanBone::*;
    use glam::{Quat, Vec3};

    #[test]
    fn infers_common_naming_schemes() {
        let cases: &[(&str, Option<HumanBone>)] = &[
            ("Hips", Some(Hips)),
            ("mixamorig:LeftUpLeg", Some(LeftUpperLeg)),
            ("Spine1", Some(Chest)),
            ("Spine2", Some(UpperChest)),
            ("LeftForeArm", Some(LeftLowerArm)),
            ("RightToeBase", Some(RightToes)),
            ("Hip", Some(Hips)),
            ("Ab", Some(Spine)),
            ("LUArm", Some(LeftUpperArm)),
            ("RFArm", Some(RightLowerArm)),
            ("LThigh", Some(LeftUpperLeg)),
            ("RShin", Some(RightLowerLeg)),
            ("LToe", Some(LeftToes)),
            ("LThumb1", Some(LeftThumbProximal)),
            ("RIndex3", Some(RightIndexDistal)),
            ("LPinky2", Some(LeftLittleIntermediate)),
            ("Shoulder.L", Some(LeftShoulder)),
            ("Upper_arm.L", Some(LeftUpperArm)),
            ("Lower_arm.R", Some(RightLowerArm)),
            ("Hand.R", Some(RightHand)),
            ("Upper_leg.L", Some(LeftUpperLeg)),
            ("Lower_leg.R", Some(RightLowerLeg)),
            ("Foot.L", Some(LeftFoot)),
            ("Toe.R", Some(RightToes)),
            ("Thumb Proximal.L", Some(LeftThumbProximal)),
            ("Middle Intermediate.R", Some(RightMiddleIntermediate)),
            ("Middle Distal.L", Some(LeftMiddleDistal)),
            ("Little Distal.R", Some(RightLittleDistal)),
            ("Chaenna", None),
            ("LeftArmTwist", None),
            ("HeadTop_End", None),
            ("Avatar:Neck", Some(Neck)),
            ("Neck1", Some(Neck)),
        ];
        for (name, expected) in cases {
            assert_eq!(infer_human_bone(name), *expected, "{name}");
        }
    }

    #[test]
    fn strips_skeleton_prefix() {
        assert_eq!(base_name("Bob_Hip", Some("Bob")), "Hip");
        assert_eq!(base_name("Skeleton01_LThigh", Some("Skeleton01")), "LThigh");
        assert_eq!(base_name("Bob:Hip", None), "Hip");
        assert_eq!(base_name("Bob_", Some("Bob")), "Bob_");
    }

    fn bones(list: &[(&str, Option<usize>)]) -> Vec<SourceBone> {
        list.iter().map(|(n, p)| SourceBone { name: n.to_string(), parent: *p }).collect()
    }

    #[test]
    fn unmapped_intermediate_bones_are_folded_in() {
        // Hips -> Spine -> Spine3(unmapped, rotated 90° about Z) -> Neck
        let def = bones(&[("Hips", None), ("Spine", Some(0)), ("Spine3", Some(1)), ("Neck", Some(2))]);
        let map = SkeletonMap::build(&def, MapOptions::default(), |_, n| infer_human_bone(n));
        assert!(!map.structure().contains(UpperChest));
        let rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let locals = [
            Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY),
            Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY),
            Transform::new(Vec3::new(0.0, 0.2, 0.0), rot),
            Transform::new(Vec3::new(0.3, 0.0, 0.0), Quat::IDENTITY),
        ];
        let mut world = Vec::new();
        let mut pose = BodyPose::default();
        map.apply(&locals, |_| true, &mut world, &mut pose);
        let neck = pose.get(Neck).unwrap();
        // Neck relative to Spine includes Spine3's offset and rotation.
        assert!((neck.pos - Vec3::new(0.0, 0.5, 0.0)).length() < 1e-5, "{}", neck.pos);
        assert!(neck.rot.dot(rot).abs() > 0.9999);
        // And world FK of the humanoid pose matches the source world pose.
        let w = pose.world();
        assert!((w[Neck.index()].unwrap().pos - world[3].pos).length() < 1e-5);
    }

    #[test]
    fn duplicate_claims_keep_the_shallowest() {
        let def =
            bones(&[("Hips", None), ("Spine", Some(0)), ("Spine1", Some(1)), ("Spine2", Some(2)), ("Spine2", Some(3))]);
        let map = SkeletonMap::build(&def, MapOptions::default(), |_, n| infer_human_bone(n));
        assert_eq!(map.source_index(UpperChest), Some(3));
    }

    #[test]
    fn hips_world_ignores_avatar_root() {
        let def = bones(&[("Chaenna", None), ("Hips", Some(0)), ("Spine", Some(1))]);
        let map =
            SkeletonMap::build(&def, MapOptions { hips_is_world: true, fingers: false }, |_, n| infer_human_bone(n));
        let locals = [
            Transform::new(Vec3::new(5.0, 0.0, 0.0), Quat::from_rotation_x(-1.57)),
            Transform::new(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY),
            Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY),
        ];
        let mut world = Vec::new();
        let mut pose = BodyPose::default();
        map.apply(&locals, |_| true, &mut world, &mut pose);
        assert_eq!(pose.get(Hips).unwrap().pos, Vec3::new(0.0, 1.0, 0.0));
    }

    #[test]
    fn invalid_bones_are_not_sent_but_children_stay_correct() {
        let def = bones(&[("Hips", None), ("Spine", Some(0)), ("Chest", Some(1))]);
        let map = SkeletonMap::build(&def, MapOptions::default(), |_, n| infer_human_bone(n));
        let locals = [
            Transform::IDENTITY,
            Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::from_rotation_y(0.3)),
            Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY),
        ];
        let mut world = Vec::new();
        let mut pose = BodyPose::default();
        map.apply(&locals, |i| i != 1, &mut world, &mut pose);
        assert!(!pose.mask.contains(Spine));
        // Chest is still relative to Spine (its structural parent).
        assert_eq!(pose.get(Chest).unwrap().pos, Vec3::new(0.0, 0.1, 0.0));
    }

    #[test]
    fn cycles_do_not_hang() {
        let def = bones(&[("Hips", Some(1)), ("Spine", Some(0))]);
        let map = SkeletonMap::build(&def, MapOptions::default(), |_, n| infer_human_bone(n));
        assert!(map.structure().is_empty());
    }
}
