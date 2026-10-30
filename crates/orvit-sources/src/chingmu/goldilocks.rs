//! Goldilocks: ChingMu 리타겟과 원본(raw) 솔버 스켈레톤을 팔마다 섞는다.
//!
//! 리타겟은 접촉(머리에 손, 박수)이 정확하지만 벌린 자세에서 뻣뻣해 보이고, 원본 스켈레톤은
//! 그 반대다. 팔마다 원본 비율 가중치를 두고 접촉에서 멀면 원본, 가까우면 리타겟을 따른다.
//! 가중치는 지수 스무딩하고 팔 회전만 섞어서 본 길이는 바뀌지 않는다.
//!
//! 스냅 레이어(실험 기능, 기본 꺼짐)만 예외다. 손이 몸에 아주 가까우면 출력 손 위치를
//! 원본 손 쪽으로 옮긴다.

use std::time::Instant;

use glam::{Quat, Vec3};
use orvit_core::config::{GoldilocksMode, GoldilocksSettings};
use orvit_core::frame::BodyPose;
use orvit_core::math::{chingmu, slerp};
use orvit_vmc::HumanBone;

/// `CMHumanGlobalTLocalRTC`가 돌려주는 원본 스켈레톤 본 순서
pub mod raw {
    pub const HIPS: usize = 0;
    pub const SPINE: usize = 1;
    pub const SPINE1: usize = 2;
    pub const HEAD: usize = 6;
    pub const L_SHOULDER: usize = 7;
    pub const L_ARM: usize = 8;
    pub const L_FOREARM: usize = 9;
    pub const L_HAND: usize = 10;
    pub const R_SHOULDER: usize = 11;
    pub const R_ARM: usize = 12;
    pub const R_FOREARM: usize = 13;
    pub const R_HAND: usize = 14;
    pub const L_UPLEG: usize = 15;
    pub const R_UPLEG: usize = 19;
    pub const COUNT: usize = 23;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limb {
    Left = 0,
    Right = 1,
}

const ARM_BONES: [[(HumanBone, usize); 4]; 2] = [
    [
        (HumanBone::LeftShoulder, raw::L_SHOULDER),
        (HumanBone::LeftUpperArm, raw::L_ARM),
        (HumanBone::LeftLowerArm, raw::L_FOREARM),
        (HumanBone::LeftHand, raw::L_HAND),
    ],
    [
        (HumanBone::RightShoulder, raw::R_SHOULDER),
        (HumanBone::RightUpperArm, raw::R_ARM),
        (HumanBone::RightLowerArm, raw::R_FOREARM),
        (HumanBone::RightHand, raw::R_HAND),
    ],
];

/// (원본 본 A, 휴머노이드 A), (원본 본 B, 휴머노이드 B), 영향받는 팔
type Pair = ((usize, HumanBone), (usize, HumanBone), &'static [Limb]);

/// 자기 몸 접촉 쌍
const PAIRS: [Pair; 9] = {
    use HumanBone::*;
    use raw::*;
    [
        ((L_HAND, LeftHand), (SPINE, Spine), &[Limb::Left]),
        ((R_HAND, RightHand), (SPINE, Spine), &[Limb::Right]),
        ((L_HAND, LeftHand), (HEAD, Head), &[Limb::Left]),
        ((R_HAND, RightHand), (HEAD, Head), &[Limb::Right]),
        ((L_HAND, LeftHand), (L_UPLEG, LeftUpperLeg), &[Limb::Left]),
        ((R_HAND, RightHand), (R_UPLEG, RightUpperLeg), &[Limb::Right]),
        ((L_HAND, LeftHand), (R_HAND, RightHand), &[Limb::Left, Limb::Right]),
        ((L_HAND, LeftHand), (R_ARM, RightUpperArm), &[Limb::Left, Limb::Right]),
        ((R_HAND, RightHand), (L_ARM, LeftUpperArm), &[Limb::Left, Limb::Right]),
    ]
};

/// Unity 좌표계로 바꾼 원본 스켈레톤 한 프레임
#[derive(Debug, Clone)]
pub struct RawSkeleton {
    pub world_pos: [Vec3; raw::COUNT],
    pub local_rot: [glam::Quat; raw::COUNT],
    pub detected: [bool; raw::COUNT],
}

impl RawSkeleton {
    pub fn from_buffers(pos: &[f64], quat: &[f64], detected: &[i32]) -> Self {
        let mut s = Self {
            world_pos: [Vec3::ZERO; raw::COUNT],
            local_rot: [glam::Quat::IDENTITY; raw::COUNT],
            detected: [false; raw::COUNT],
        };
        for i in 0..raw::COUNT {
            s.world_pos[i] = chingmu::pos([pos[3 * i], pos[3 * i + 1], pos[3 * i + 2]], 0.001);
            s.local_rot[i] = chingmu::rot([quat[4 * i], quat[4 * i + 1], quat[4 * i + 2], quat[4 * i + 3]]);
            s.detected[i] = detected[i] == 1 && s.world_pos[i].is_finite();
        }
        s
    }
}

pub struct Goldilocks {
    /// 팔별 스무딩된 원본 비율 (1 = 원본, 0 = 리타겟)
    pub weights: [f32; 2],
    in_contact: [bool; PAIRS.len()],
    snapped: [bool; PAIRS.len()],
    last: Option<Instant>,
}

impl Default for Goldilocks {
    fn default() -> Self {
        Self { weights: [1.0; 2], in_contact: [false; PAIRS.len()], snapped: [false; PAIRS.len()], last: None }
    }
}

fn contact_weight(d_cm: f32, near: f32, far: f32) -> f32 {
    if far <= near {
        return if d_cm <= near { 0.0 } else { 1.0 };
    }
    ((d_cm - near) / (far - near)).clamp(0.0, 1.0)
}

impl Goldilocks {
    /// 접촉 거리로 정한 팔별 목표 원본 비율. `others`는 사람 간 접촉에 쓰는 다른 퍼포머의
    /// 원본 스켈레톤이다.
    pub fn targets(
        &mut self,
        cfg: &GoldilocksSettings,
        raw_sk: &RawSkeleton,
        retarget_world: &[Option<orvit_core::math::Transform>],
        others: &[&RawSkeleton],
    ) -> [f32; 2] {
        if cfg.mode == GoldilocksMode::Manual {
            return [cfg.manual_left.clamp(0.0, 1.0), cfg.manual_right.clamp(0.0, 1.0)];
        }
        let mut t = [1.0f32; 2];
        let ret_pos = |b: HumanBone| retarget_world.get(b.index()).copied().flatten().map(|t| t.pos);
        for (k, ((ra, ha), (rb, hb), limbs)) in PAIRS.iter().enumerate() {
            let raw_d = (raw_sk.detected[*ra] && raw_sk.detected[*rb])
                .then(|| raw_sk.world_pos[*ra].distance(raw_sk.world_pos[*rb]) * 100.0);
            let ret_d = match (ret_pos(*ha), ret_pos(*hb)) {
                (Some(a), Some(b)) => Some(a.distance(b) * 100.0),
                _ => None,
            };
            let Some(d) = [raw_d, ret_d].into_iter().flatten().reduce(f32::min) else {
                self.in_contact[k] = false;
                continue;
            };
            // 히스테리시스: far 미만이면 접촉, far + hysteresis 초과면 해제
            let exit = cfg.far_cm + cfg.hysteresis_cm.max(0.0);
            self.in_contact[k] = if self.in_contact[k] { d <= exit } else { d < cfg.far_cm };
            if self.in_contact[k] {
                let w = contact_weight(d, cfg.near_cm, cfg.far_cm);
                for l in *limbs {
                    t[*l as usize] = t[*l as usize].min(w);
                }
            }
        }
        if cfg.cross_human {
            for other in others {
                for (limb, hand) in [(0, raw::L_HAND), (1, raw::R_HAND)] {
                    if !raw_sk.detected[hand] {
                        continue;
                    }
                    let hp = raw_sk.world_pos[hand];
                    for ob in [raw::HIPS, raw::SPINE1, raw::HEAD, raw::L_HAND, raw::R_HAND, raw::L_ARM, raw::R_ARM] {
                        if other.detected[ob] {
                            let d = hp.distance(other.world_pos[ob]) * 100.0;
                            t[limb] = t[limb].min(contact_weight(d, cfg.near_cm, cfg.far_cm));
                        }
                    }
                }
            }
        }
        if !cfg.auto_left_arm {
            t[0] = 1.0;
        }
        if !cfg.auto_right_arm {
            t[1] = 1.0;
        }
        t
    }

    /// 가중치를 `targets` 쪽으로 옮기고 `pose`의 팔 회전을 섞는다.
    pub fn apply(
        &mut self,
        cfg: &GoldilocksSettings,
        targets: [f32; 2],
        raw_sk: &RawSkeleton,
        pose: &mut BodyPose,
        now: Instant,
    ) {
        let dt = self.last.map(|t| now.duration_since(t).as_secs_f32()).unwrap_or(0.0).min(0.1);
        self.last = Some(now);
        let k = 1.0 - (-cfg.smooth_speed.max(0.0) * dt).exp();
        for (w, t) in self.weights.iter_mut().zip(targets) {
            *w += (t - *w) * k;
            if *w < 1e-4 {
                *w = 0.0;
            } else if *w > 0.9999 {
                *w = 1.0;
            }
        }
        for (limb, bones) in ARM_BONES.iter().enumerate() {
            let w = self.weights[limb];
            if w <= 0.001 {
                continue;
            }
            for (hb, ri) in bones {
                if !raw_sk.detected[*ri] {
                    continue;
                }
                if let Some(t) = pose.get(*hb).copied() {
                    let mut t2 = t;
                    t2.rot = slerp(t.rot, raw_sk.local_rot[*ri], w);
                    pose.set(*hb, t2);
                }
            }
        }
    }

    /// 스냅 레이어. [`Goldilocks::apply`] 다음에 부른다.
    ///
    /// 접촉 쌍의 원본 거리가 `snap_enter_cm` 미만이면 붙고 `snap_exit_cm`을 넘으면 놓는다.
    /// 붙어 있는 동안 쌍의 첫 손을 `(1 - 원본 비율) * snap_strength`만큼 원본 손 쪽으로
    /// 옮기고, 손가락은 손을 따라온다. 움직인 손을 `[왼손, 오른손]`으로 돌려준다.
    pub fn snap(&mut self, cfg: &GoldilocksSettings, raw_sk: &RawSkeleton, pose: &mut BodyPose) -> [bool; 2] {
        if !cfg.snap_enabled {
            self.snapped = [false; PAIRS.len()];
            return [false; 2];
        }
        let enter = cfg.snap_enter_cm;
        let exit = cfg.snap_exit_cm.max(enter);
        for (k, ((ra, _), (rb, _), _)) in PAIRS.iter().enumerate() {
            self.snapped[k] = raw_sk.detected[*ra] && raw_sk.detected[*rb] && {
                let d = raw_sk.world_pos[*ra].distance(raw_sk.world_pos[*rb]) * 100.0;
                if self.snapped[k] { d <= exit } else { d < enter }
            };
        }
        if !self.snapped.contains(&true) {
            return [false; 2];
        }

        let world = pose.world();
        let strength = cfg.snap_strength.clamp(0.0, 1.0);
        let mut offset: [Option<Vec3>; 2] = [None; 2];
        for (k, ((ra, ha), _, _)) in PAIRS.iter().enumerate() {
            let limb = if *ra == raw::L_HAND { 0 } else { 1 };
            let Some(out) = world[ha.index()].filter(|_| self.snapped[k]) else { continue };
            let factor = (1.0 - self.weights[limb]) * strength;
            if factor >= 0.001 {
                offset[limb] = Some((raw_sk.world_pos[*ra] - out.pos) * factor);
            }
        }
        let mut moved = [false; 2];
        for (limb, hand) in [HumanBone::LeftHand, HumanBone::RightHand].into_iter().enumerate() {
            let (Some(d), Some(mut t)) = (offset[limb], pose.get(hand).copied()) else { continue };
            // offset은 월드 기준, 손 위치는 부모 기준
            let parent_rot =
                pose.mask.resolved_parent(hand).and_then(|p| world[p.index()]).map_or(Quat::IDENTITY, |p| p.rot);
            t.pos += parent_rot.inverse() * d;
            pose.set(hand, t);
            moved[limb] = true;
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orvit_core::math::Transform;

    fn skeleton_with_hands(l: Vec3, r: Vec3) -> RawSkeleton {
        let mut s = RawSkeleton {
            world_pos: [Vec3::new(0.0, -10.0, 0.0); raw::COUNT],
            local_rot: [Quat::IDENTITY; raw::COUNT],
            detected: [true; raw::COUNT],
        };
        s.world_pos[raw::L_HAND] = l;
        s.world_pos[raw::R_HAND] = r;
        s.world_pos[raw::HEAD] = Vec3::new(0.0, 1.7, 0.0);
        s.world_pos[raw::SPINE] = Vec3::new(0.0, 1.0, 0.0);
        s.world_pos[raw::L_UPLEG] = Vec3::new(0.1, 0.9, 0.0);
        s.world_pos[raw::R_UPLEG] = Vec3::new(-0.1, 0.9, 0.0);
        s.world_pos[raw::L_ARM] = Vec3::new(0.2, 1.4, 0.0);
        s.world_pos[raw::R_ARM] = Vec3::new(-0.2, 1.4, 0.0);
        s
    }

    #[test]
    fn open_pose_is_raw_and_clap_is_retarget() {
        let cfg = GoldilocksSettings { enabled: true, ..Default::default() };
        let mut g = Goldilocks::default();
        let open = skeleton_with_hands(Vec3::new(0.8, 1.4, 0.0), Vec3::new(-0.8, 1.4, 0.0));
        assert_eq!(g.targets(&cfg, &open, &[], &[]), [1.0, 1.0]);

        let clap = skeleton_with_hands(Vec3::new(0.02, 1.3, 0.3), Vec3::new(-0.02, 1.3, 0.3));
        let t = g.targets(&cfg, &clap, &[], &[]);
        assert_eq!(t, [0.0, 0.0], "4 cm면 near(15 cm) 안쪽");
    }

    #[test]
    fn hysteresis_keeps_contact_until_exit() {
        let cfg = GoldilocksSettings { enabled: true, ..Default::default() };
        let mut g = Goldilocks::default();
        // 30 cm: 접촉 중(far 40 미만), 가중치 (30-15)/25 = 0.6
        let s = skeleton_with_hands(Vec3::new(0.15, 1.3, 0.4), Vec3::new(-0.15, 1.3, 0.4));
        let t = g.targets(&cfg, &s, &[], &[]);
        assert!((t[0] - 0.6).abs() < 1e-4);
        // 42 cm: far는 넘었지만 far + hysteresis 안쪽이라 아직 접촉 (가중치는 1)
        let s = skeleton_with_hands(Vec3::new(0.21, 1.3, 0.4), Vec3::new(-0.21, 1.3, 0.4));
        g.targets(&cfg, &s, &[], &[]);
        assert!(g.in_contact[6]);
    }

    #[test]
    fn disabled_arm_stays_raw_and_manual_mode() {
        let mut cfg = GoldilocksSettings { enabled: true, auto_left_arm: false, ..Default::default() };
        let mut g = Goldilocks::default();
        let clap = skeleton_with_hands(Vec3::new(0.02, 1.3, 0.3), Vec3::new(-0.02, 1.3, 0.3));
        assert_eq!(g.targets(&cfg, &clap, &[], &[]), [1.0, 0.0]);
        cfg.mode = GoldilocksMode::Manual;
        cfg.manual_left = 0.25;
        cfg.manual_right = 0.75;
        assert_eq!(g.targets(&cfg, &clap, &[], &[]), [0.25, 0.75]);
    }

    #[test]
    fn blending_only_touches_arm_rotations() {
        let cfg = GoldilocksSettings { enabled: true, smooth_speed: 1000.0, ..Default::default() };
        let mut g = Goldilocks::default();
        let mut sk = skeleton_with_hands(Vec3::new(0.8, 1.4, 0.0), Vec3::new(-0.8, 1.4, 0.0));
        sk.local_rot[raw::L_FOREARM] = Quat::from_rotation_z(1.0);
        let mut pose = BodyPose::default();
        pose.set(HumanBone::LeftLowerArm, Transform::new(Vec3::new(0.25, 0.0, 0.0), Quat::IDENTITY));
        pose.set(HumanBone::Head, Transform::new(Vec3::Y, Quat::IDENTITY));
        let t0 = Instant::now();
        g.apply(&cfg, [1.0, 1.0], &sk, &mut pose, t0);
        g.apply(&cfg, [1.0, 1.0], &sk, &mut pose, t0 + std::time::Duration::from_millis(50));
        let la = pose.get(HumanBone::LeftLowerArm).unwrap();
        assert!(la.rot.dot(Quat::from_rotation_z(1.0)).abs() > 0.999);
        assert_eq!(la.pos, Vec3::new(0.25, 0.0, 0.0), "위치는 그대로");
        assert_eq!(pose.get(HumanBone::Head).unwrap().rot, Quat::IDENTITY);
    }

    fn snap_cfg() -> GoldilocksSettings {
        GoldilocksSettings { enabled: true, snap_enabled: true, ..Default::default() }
    }

    /// 부모 기준 변환이 틀리면 드러나도록 Hips를 90도 돌린 포즈
    fn snap_pose() -> BodyPose {
        let mut pose = BodyPose::default();
        pose.set(HumanBone::Hips, Transform::new(Vec3::Y, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)));
        pose.set(HumanBone::LeftHand, Transform::new(Vec3::new(0.5, 0.3, 0.1), Quat::IDENTITY));
        pose.set(HumanBone::RightHand, Transform::new(Vec3::new(-0.5, 0.3, 0.1), Quat::IDENTITY));
        pose
    }

    fn hand_world(pose: &BodyPose, b: HumanBone) -> Vec3 {
        pose.world()[b.index()].unwrap().pos
    }

    /// 가슴 높이에서 `cm`만큼 떨어진 두 손. 다른 접촉 지점과는 멀다.
    fn hands_apart(cm: f32) -> RawSkeleton {
        let h = cm / 200.0;
        skeleton_with_hands(Vec3::new(h, 1.3, 0.3), Vec3::new(-h, 1.3, 0.3))
    }

    #[test]
    fn snap_pulls_the_hand_towards_the_raw_hand() {
        let cfg = snap_cfg();
        let mut g = Goldilocks { weights: [0.0, 0.0], ..Default::default() };
        let sk = hands_apart(3.0);
        let mut pose = snap_pose();
        let before = hand_world(&pose, HumanBone::LeftHand);
        assert_eq!(g.snap(&cfg, &sk, &mut pose), [true, false], "박수는 쌍의 첫 손(왼손)만 옮김");
        let want = before + (sk.world_pos[raw::L_HAND] - before) * 0.8;
        assert!(hand_world(&pose, HumanBone::LeftHand).distance(want) < 1e-5);
        assert_eq!(pose.get(HumanBone::RightHand).unwrap().pos, Vec3::new(-0.5, 0.3, 0.1));
    }

    #[test]
    fn snap_does_nothing_when_off_or_out_of_range() {
        let mut g = Goldilocks { weights: [0.0, 0.0], ..Default::default() };
        let mut pose = snap_pose();
        let off = GoldilocksSettings { enabled: true, ..Default::default() };
        assert!(!off.snap_enabled, "기본은 꺼짐");
        assert_eq!(g.snap(&off, &hands_apart(3.0), &mut pose), [false, false]);
        assert_eq!(g.snap(&snap_cfg(), &hands_apart(20.0), &mut pose), [false, false]);
        assert_eq!(pose, snap_pose());
    }

    #[test]
    fn snap_strength_follows_the_retarget_share() {
        let cfg = snap_cfg();
        let mut g = Goldilocks { weights: [1.0, 1.0], ..Default::default() };
        let mut pose = snap_pose();
        assert_eq!(g.snap(&cfg, &hands_apart(3.0), &mut pose), [false, false], "원본 100% 팔은 스냅 안 함");

        g.weights = [0.5, 0.5];
        let sk = hands_apart(3.0);
        let before = hand_world(&pose, HumanBone::LeftHand);
        g.snap(&cfg, &sk, &mut pose);
        let want = before + (sk.world_pos[raw::L_HAND] - before) * 0.4;
        assert!(hand_world(&pose, HumanBone::LeftHand).distance(want) < 1e-5);
    }

    #[test]
    fn snap_hysteresis() {
        let cfg = snap_cfg();
        let mut g = Goldilocks { weights: [0.0, 0.0], ..Default::default() };
        let step = |g: &mut Goldilocks, cm: f32| g.snap(&cfg, &hands_apart(cm), &mut snap_pose())[0];
        assert!(!step(&mut g, 8.0), "enter와 exit 사이, 아직 안 붙음");
        assert!(step(&mut g, 3.0), "enter(5 cm) 미만");
        assert!(step(&mut g, 8.0), "exit(10 cm) 안쪽이라 유지");
        assert!(!step(&mut g, 12.0), "exit 넘으면 놓음");
        assert!(!step(&mut g, 8.0));
    }

    #[test]
    fn cross_human_contact_reduces_raw_share() {
        let cfg = GoldilocksSettings { enabled: true, ..Default::default() };
        let mut g = Goldilocks::default();
        let me = skeleton_with_hands(Vec3::new(0.8, 1.4, 0.0), Vec3::new(-0.8, 1.4, 0.0));
        let mut other = skeleton_with_hands(Vec3::new(5.0, 1.4, 0.0), Vec3::new(3.0, 1.4, 0.0));
        other.world_pos[raw::R_HAND] = Vec3::new(0.82, 1.4, 0.0);
        let t = g.targets(&cfg, &me, &[], &[&other]);
        assert_eq!(t[0], 0.0);
        assert_eq!(t[1], 1.0);
    }
}
