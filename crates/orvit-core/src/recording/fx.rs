//! Playback effects on the body track: frame stepping, temporal smoothing, denoising.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::face::OneEuro;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StepMode {
    #[default]
    Off,
    /// Hold each pose for N frames ("on twos" = 2).
    Every(u8),
    /// Alternate 2 and 3 frame holds.
    TwoThree,
    /// Alternate 3 and 4 frame holds.
    ThreeFour,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FxSettings {
    pub step: StepMode,
    pub smooth: bool,
    /// Frames in the moving-average window (odd numbers centre it).
    pub smooth_window: u32,
    /// 0..1 blend between raw and smoothed.
    pub smooth_strength: f32,
    pub denoise: bool,
    pub denoise_min_cutoff: f32,
    pub denoise_beta: f32,
    /// Apply denoise before smoothing.
    pub denoise_first: bool,
}

impl Default for FxSettings {
    fn default() -> Self {
        Self {
            step: StepMode::Off,
            smooth: false,
            smooth_window: 5,
            smooth_strength: 1.0,
            denoise: false,
            denoise_min_cutoff: 1.0,
            denoise_beta: 0.05,
            denoise_first: false,
        }
    }
}

impl FxSettings {
    pub fn is_identity(&self) -> bool {
        self.step == StepMode::Off && !self.smooth && !self.denoise
    }
}

/// Maps a frame index to the index that should be shown when stepping.
pub fn step_index(mode: StepMode, i: usize) -> usize {
    match mode {
        StepMode::Off => i,
        StepMode::Every(n) => {
            let n = n.max(1) as usize;
            i - i % n
        }
        StepMode::TwoThree => alternating(i, 2, 3),
        StepMode::ThreeFour => alternating(i, 3, 4),
    }
}

fn alternating(i: usize, a: usize, b: usize) -> usize {
    let period = a + b;
    let base = i - i % period;
    let r = i % period;
    if r < a { base } else { base + a }
}

/// Averages quaternions in a window by sign-aligned summation, which is accurate for the
/// small spreads between neighbouring frames.
pub fn average_quat(qs: impl Iterator<Item = Quat>) -> Quat {
    let mut acc = glam::Vec4::ZERO;
    let mut first: Option<Quat> = None;
    for q in qs {
        let f = *first.get_or_insert(q);
        let q = if f.dot(q) < 0.0 { -q } else { q };
        acc += glam::Vec4::from(q);
    }
    if acc.length_squared() < 1e-12 { Quat::IDENTITY } else { Quat::from_vec4(acc).normalize() }
}

/// One Euro state for a whole body track (7 channels per bone).
pub struct BodyDenoiser {
    filters: Vec<OneEuro>,
    prev_rot: Vec<Quat>,
}

impl BodyDenoiser {
    pub fn new(bones: usize, min_cutoff: f32, beta: f32) -> Self {
        Self { filters: vec![OneEuro::new(min_cutoff, beta, 1.0); bones * 7], prev_rot: vec![Quat::IDENTITY; bones] }
    }

    pub fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
    }

    /// Filters `values` (7 floats per bone) in place. `dt` is media time, so the filter
    /// behaves the same at every playback speed.
    pub fn apply(&mut self, values: &mut [f32], dt: f32) {
        for (b, chunk) in values.chunks_exact_mut(7).enumerate() {
            if b * 7 + 7 > self.filters.len() {
                break;
            }
            // Keep quaternion signs continuous before filtering components.
            let mut q = Quat::from_xyzw(chunk[3], chunk[4], chunk[5], chunk[6]);
            if self.prev_rot[b].dot(q) < 0.0 {
                q = -q;
            }
            let comps = [chunk[0], chunk[1], chunk[2], q.x, q.y, q.z, q.w];
            let mut out = [0.0f32; 7];
            for k in 0..7 {
                out[k] = self.filters[b * 7 + k].filter(comps[k], dt);
            }
            let q = Quat::from_xyzw(out[3], out[4], out[5], out[6]).normalize();
            self.prev_rot[b] = q;
            chunk.copy_from_slice(&[out[0], out[1], out[2], q.x, q.y, q.z, q.w]);
        }
    }
}

/// Centered moving average of frame `i` over `window` frames, blended by `strength`.
/// `frame(j)` returns the body values (7 floats per bone) of frame `j`.
pub fn smooth_at<'a>(
    i: usize,
    len: usize,
    window: u32,
    strength: f32,
    frame: impl Fn(usize) -> &'a [f32],
    out: &mut [f32],
) {
    let half = (window.max(1) as usize) / 2;
    let lo = i.saturating_sub(half);
    let hi = (i + half).min(len.saturating_sub(1));
    let center = frame(i);
    let bones = out.len() / 7;
    for b in 0..bones {
        let mut pos = Vec3::ZERO;
        let mut n = 0.0;
        for j in lo..=hi {
            let f = frame(j);
            if f.len() >= b * 7 + 7 {
                pos += Vec3::new(f[b * 7], f[b * 7 + 1], f[b * 7 + 2]);
                n += 1.0;
            }
        }
        let rot = average_quat((lo..=hi).filter_map(|j| {
            let f = frame(j);
            (f.len() >= b * 7 + 7).then(|| Quat::from_xyzw(f[b * 7 + 3], f[b * 7 + 4], f[b * 7 + 5], f[b * 7 + 6]))
        }));
        let c_pos = Vec3::new(center[b * 7], center[b * 7 + 1], center[b * 7 + 2]);
        let c_rot = Quat::from_xyzw(center[b * 7 + 3], center[b * 7 + 4], center[b * 7 + 5], center[b * 7 + 6]);
        let s = strength.clamp(0.0, 1.0);
        let p = c_pos.lerp(if n > 0.0 { pos / n } else { c_pos }, s);
        let r = crate::math::slerp(c_rot, rot, s);
        out[b * 7..b * 7 + 7].copy_from_slice(&[p.x, p.y, p.z, r.x, r.y, r.z, r.w]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping() {
        let seq: Vec<usize> = (0..8).map(|i| step_index(StepMode::Every(2), i)).collect();
        assert_eq!(seq, vec![0, 0, 2, 2, 4, 4, 6, 6]);
        let seq: Vec<usize> = (0..10).map(|i| step_index(StepMode::TwoThree, i)).collect();
        assert_eq!(seq, vec![0, 0, 2, 2, 2, 5, 5, 7, 7, 7]);
        assert_eq!(step_index(StepMode::Off, 7), 7);
    }

    #[test]
    fn quat_average_handles_sign_flips() {
        let q = Quat::from_rotation_y(0.3);
        let avg = average_quat([q, -q, q].into_iter());
        assert!(avg.dot(q).abs() > 0.9999);
    }

    #[test]
    fn smoothing_flattens_a_spike() {
        let frames: Vec<Vec<f32>> = (0..5)
            .map(|i| {
                let y = if i == 2 { 1.0 } else { 0.0 };
                vec![0.0, y, 0.0, 0.0, 0.0, 0.0, 1.0]
            })
            .collect();
        let mut out = [0.0f32; 7];
        smooth_at(2, 5, 5, 1.0, |j| &frames[j], &mut out);
        assert!((out[1] - 0.2).abs() < 1e-6);
    }
}
