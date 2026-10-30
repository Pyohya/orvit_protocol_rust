//! Coordinate conventions and rotation helpers.
//!
//! Everything inside the engine is in Unity space: left-handed, +Y up, +Z forward,
//! metres. Each vendor converter below is a reflection or rotation of the axes; for a
//! reflection `M` (det = -1) a quaternion `(v, w)` maps to `(-M·v, w)`, which keeps local
//! rotations valid because conjugating by `M` commutes with composing transforms.

use glam::{Quat, Vec3};

/// Rigid transform: rotate, then translate.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Transform {
    pub pos: Vec3,
    pub rot: Quat,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform = Transform { pos: Vec3::ZERO, rot: Quat::IDENTITY };

    pub const fn new(pos: Vec3, rot: Quat) -> Self {
        Self { pos, rot }
    }

    /// `self ∘ child`: the child's transform expressed in this transform's parent space.
    #[inline]
    pub fn mul(&self, child: &Transform) -> Transform {
        Transform { pos: self.pos + self.rot * child.pos, rot: (self.rot * child.rot).normalize() }
    }

    #[inline]
    pub fn inverse(&self) -> Transform {
        let inv = self.rot.inverse();
        Transform { pos: inv * -self.pos, rot: inv }
    }

    pub fn is_finite(&self) -> bool {
        self.pos.is_finite() && self.rot.is_finite()
    }
}

/// Returns a unit quaternion, or identity when the input is degenerate or non-finite.
/// `w = 0` is a valid 180° turn, not a degenerate input.
#[inline]
pub fn sane_quat(x: f64, y: f64, z: f64, w: f64) -> Quat {
    let len2 = x * x + y * y + z * z + w * w;
    if !len2.is_finite() || len2 < 1e-12 {
        return Quat::IDENTITY;
    }
    let inv = 1.0 / len2.sqrt();
    Quat::from_xyzw((x * inv) as f32, (y * inv) as f32, (z * inv) as f32, (w * inv) as f32)
}

#[inline]
pub fn sane_vec(x: f64, y: f64, z: f64) -> Option<Vec3> {
    let v = Vec3::new(x as f32, y as f32, z as f32);
    v.is_finite().then_some(v)
}

/// ChingMu: right-handed, Z-up, millimetres.
/// Position `(x, z, y) / 1000`, rotation `(qx, qz, qy, -qw)` (equivalently `(-qx, -qz, -qy, qw)`).
pub mod chingmu {
    use super::*;

    #[inline]
    pub fn pos(p: [f64; 3], scale_to_m: f64) -> Vec3 {
        Vec3::new((p[0] * scale_to_m) as f32, (p[2] * scale_to_m) as f32, (p[1] * scale_to_m) as f32)
    }

    #[inline]
    pub fn rot(q: [f64; 4]) -> Quat {
        sane_quat(-q[0], -q[2], -q[1], q[3])
    }
}

/// OptiTrack NatNet: right-handed, Y-up, metres. Mirror X.
pub mod natnet {
    use super::*;

    #[inline]
    pub fn pos(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(-x, y, z)
    }

    #[inline]
    pub fn rot(x: f32, y: f32, z: f32, w: f32) -> Quat {
        sane_quat(x as f64, -y as f64, -z as f64, w as f64)
    }
}

/// Vicon DataStream: right-handed, Z-up, X-forward, millimetres.
/// Unity `(x, y, z) = (-vy, vz, vx) / 1000`, rotation `(qy, -qz, -qx, qw)`.
pub mod vicon {
    use super::*;

    #[inline]
    pub fn pos(p: [f64; 3]) -> Vec3 {
        Vec3::new((-p[1] * 0.001) as f32, (p[2] * 0.001) as f32, (p[0] * 0.001) as f32)
    }

    #[inline]
    pub fn rot(q: [f64; 4]) -> Quat {
        sane_quat(q[1], -q[2], -q[0], q[3])
    }
}

/// Reflect a local transform across the YZ plane (the VMC mirror convention).
#[inline]
pub fn mirror(t: Transform) -> Transform {
    Transform { pos: Vec3::new(-t.pos.x, t.pos.y, t.pos.z), rot: Quat::from_xyzw(t.rot.x, -t.rot.y, -t.rot.z, t.rot.w) }
}

/// Scales the rotation angle of `q` by `k` (finger curl amplification). The half angle is
/// capped at 90° so the result never wraps past a half turn.
pub fn amplify(q: Quat, k: f32) -> Quat {
    if (k - 1.0).abs() < 1e-6 {
        return q;
    }
    let q = if q.w < 0.0 { -q } else { q };
    let half = q.w.clamp(-1.0, 1.0).acos();
    let s = half.sin();
    if s < 1e-6 {
        return q;
    }
    let new_half = (half * k.max(0.0)).min(std::f32::consts::FRAC_PI_2);
    let f = new_half.sin() / s;
    Quat::from_xyzw(q.x * f, q.y * f, q.z * f, new_half.cos()).normalize()
}

/// Slerp that clamps `t` and takes the short path.
pub fn slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return if a.dot(b) < 0.0 { -b } else { b };
    }
    a.slerp(b, t).normalize()
}

/// Unity Euler angles (degrees), applied Z, then X, then Y, as VRChat's OSC trackers expect.
pub fn unity_euler_deg(q: Quat) -> Vec3 {
    let (x, y, z, w) = (q.x, q.y, q.z, q.w);
    let sinx = (2.0 * (w * x - y * z)).clamp(-1.0, 1.0);
    let ex = sinx.asin();
    let (ey, ez) = if sinx.abs() > 0.9999 {
        ((-2.0 * (x * z - w * y)).atan2(1.0 - 2.0 * (y * y + z * z)), 0.0)
    } else {
        (
            (2.0 * (x * z + w * y)).atan2(1.0 - 2.0 * (x * x + y * y)),
            (2.0 * (x * y + w * z)).atan2(1.0 - 2.0 * (x * x + z * z)),
        )
    };
    Vec3::new(ex.to_degrees(), ey.to_degrees(), ez.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::EulerRot;

    fn approx_q(a: Quat, b: Quat) -> bool {
        a.dot(b).abs() > 0.9999
    }

    #[test]
    fn sane_quat_keeps_half_turns() {
        // 180° about X, w = 0
        let q = sane_quat(1.0, 0.0, 0.0, 0.0);
        assert!(approx_q(q, Quat::from_rotation_x(std::f32::consts::PI)));
        assert_eq!(sane_quat(0.0, 0.0, 0.0, 0.0), Quat::IDENTITY);
        assert_eq!(sane_quat(f64::NAN, 0.0, 0.0, 1.0), Quat::IDENTITY);
    }

    /// A reflection conversion must map rotated vectors consistently:
    /// convert(q) * convert(v) == convert(q * v).
    fn check_reflection(conv_p: impl Fn(Vec3) -> Vec3, conv_q: impl Fn(Quat) -> Quat) {
        let q = Quat::from_euler(EulerRot::XYZ, 0.3, -1.1, 0.7);
        let v = Vec3::new(0.2, -0.5, 0.9);
        let lhs = conv_q(q) * conv_p(v);
        let rhs = conv_p(q * v);
        assert!((lhs - rhs).length() < 1e-5, "{lhs} vs {rhs}");
    }

    #[test]
    fn chingmu_conversion_is_consistent() {
        check_reflection(
            |v| chingmu::pos([v.x as f64, v.y as f64, v.z as f64], 1.0),
            |q| chingmu::rot([q.x as f64, q.y as f64, q.z as f64, q.w as f64]),
        );
    }

    #[test]
    fn natnet_conversion_is_consistent() {
        check_reflection(|v| natnet::pos(v.x, v.y, v.z), |q| natnet::rot(q.x, q.y, q.z, q.w));
    }

    #[test]
    fn vicon_conversion_is_consistent() {
        check_reflection(
            |v| vicon::pos([v.x as f64 * 1000.0, v.y as f64 * 1000.0, v.z as f64 * 1000.0]),
            |q| vicon::rot([q.x as f64, q.y as f64, q.z as f64, q.w as f64]),
        );
    }

    #[test]
    fn mirror_is_consistent() {
        check_reflection(
            |v| mirror(Transform::new(v, Quat::IDENTITY)).pos,
            |q| mirror(Transform::new(Vec3::ZERO, q)).rot,
        );
    }

    #[test]
    fn transform_compose_and_inverse() {
        let a = Transform::new(Vec3::new(1.0, 2.0, 3.0), Quat::from_rotation_y(0.5));
        let b = Transform::new(Vec3::new(-0.3, 0.1, 0.2), Quat::from_rotation_x(-0.2));
        let ab = a.mul(&b);
        let back = a.inverse().mul(&ab);
        assert!((back.pos - b.pos).length() < 1e-5);
        assert!(approx_q(back.rot, b.rot));
    }

    #[test]
    fn amplify_scales_angle() {
        let q = Quat::from_rotation_z(0.4);
        let a = amplify(q, 1.5);
        assert!(approx_q(a, Quat::from_rotation_z(0.6)));
        assert_eq!(amplify(q, 1.0), q);
        // Capped at a half turn.
        let big = amplify(Quat::from_rotation_z(2.5), 4.0);
        assert!((big.w).abs() < 1e-4);
    }

    #[test]
    fn unity_euler_matches_zxy() {
        let q = Quat::from_euler(EulerRot::YXZ, 0.4, 0.2, -0.3);
        let e = unity_euler_deg(q);
        let back = Quat::from_euler(EulerRot::YXZ, e.y.to_radians(), e.x.to_radians(), e.z.to_radians());
        assert!(approx_q(q, back));
    }
}
