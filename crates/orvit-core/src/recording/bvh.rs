//! BVH export of a take's body track.
//!
//! Rewritten from scratch: the old exporter declared leaf joints as `End Site` but still
//! wrote their rotations, so every frame had more values than channels and the file was
//! unreadable. Here every recorded humanoid bone is a JOINT with three rotation channels,
//! leaves get an End Site, offsets come from the recorded bone positions, the data is
//! converted from Unity's left-handed axes to the right-handed Y-up BVH convention, and
//! frames are resampled on the real timestamps.

use std::fmt::Write as _;
use std::path::Path;

use glam::{EulerRot, Quat, Vec3};
use orvit_vmc::{BoneMask, HumanBone};

use super::orv::OrvTake;

/// Metres → centimetres, the unit most DCC tools assume for BVH.
const SCALE: f32 = 100.0;

fn to_rh(p: Vec3) -> Vec3 {
    Vec3::new(p.x, p.y, -p.z)
}

fn to_rh_q(q: Quat) -> Quat {
    Quat::from_xyzw(-q.x, -q.y, q.z, q.w)
}

#[derive(Debug, thiserror::Error)]
pub enum BvhError {
    #[error("the take has no body track")]
    NoBody,
    #[error("the take has no Hips bone")]
    NoHips,
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

pub fn export(take: &OrvTake, fps: Option<f64>, path: &Path) -> Result<usize, BvhError> {
    let text = to_string(take, fps)?;
    let frames = text.lines().find(|l| l.starts_with("Frames:")).and_then(|l| l[7..].trim().parse().ok()).unwrap_or(0);
    std::fs::write(path, text)?;
    Ok(frames)
}

pub fn to_string(take: &OrvTake, fps: Option<f64>) -> Result<String, BvhError> {
    let names = &take.header.tracks.bone_names;
    if names.is_empty() {
        return Err(BvhError::NoBody);
    }
    // Column of each humanoid bone in the body track.
    let mut col: [Option<usize>; orvit_vmc::BONE_COUNT] = [None; orvit_vmc::BONE_COUNT];
    let mut mask = BoneMask::EMPTY;
    for (i, n) in names.iter().enumerate() {
        if let Some(b) = HumanBone::from_name(n)
            && col[b.index()].is_none()
        {
            col[b.index()] = Some(i);
            mask.insert(b);
        }
    }
    if !mask.contains(HumanBone::Hips) {
        return Err(BvhError::NoHips);
    }
    let body_frames: Vec<usize> = (0..take.len()).filter(|&i| !take.frame(i).body.is_empty()).collect();
    let Some(&first) = body_frames.first() else { return Err(BvhError::NoBody) };

    let read = |frame: usize, b: HumanBone| -> (Vec3, Quat) {
        let body = take.frame(frame).body;
        let c = col[b.index()].unwrap();
        let v = &body[c * 7..c * 7 + 7];
        (Vec3::new(v[0], v[1], v[2]), crate::math::sane_quat(v[3] as f64, v[4] as f64, v[5] as f64, v[6] as f64))
    };

    let children = |b: HumanBone| -> Vec<HumanBone> {
        mask.topological().filter(|c| mask.resolved_parent(*c) == Some(b)).collect()
    };

    // Hierarchy.
    let mut out = String::from("HIERARCHY\n");
    let mut order = Vec::new();
    fn write_joint(
        out: &mut String,
        order: &mut Vec<HumanBone>,
        b: HumanBone,
        depth: usize,
        offset: Vec3,
        children: &dyn Fn(HumanBone) -> Vec<HumanBone>,
        offset_of: &dyn Fn(HumanBone) -> Vec3,
    ) {
        let ind = "\t".repeat(depth);
        if depth == 0 {
            let _ = writeln!(out, "ROOT {}", b.name());
        } else {
            let _ = writeln!(out, "{ind}JOINT {}", b.name());
        }
        let _ = writeln!(out, "{ind}{{");
        let _ = writeln!(out, "{ind}\tOFFSET {:.6} {:.6} {:.6}", offset.x, offset.y, offset.z);
        if depth == 0 {
            let _ = writeln!(out, "{ind}\tCHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation");
        } else {
            let _ = writeln!(out, "{ind}\tCHANNELS 3 Zrotation Xrotation Yrotation");
        }
        order.push(b);
        let kids = children(b);
        if kids.is_empty() {
            // Continue along the bone's own direction for a sensible end site.
            let tip = if offset.length() > 1e-4 {
                offset.normalize() * (offset.length() * 0.5).max(2.0)
            } else {
                Vec3::Y * 5.0
            };
            let _ = writeln!(
                out,
                "{ind}\tEnd Site\n{ind}\t{{\n{ind}\t\tOFFSET {:.6} {:.6} {:.6}\n{ind}\t}}",
                tip.x, tip.y, tip.z
            );
        }
        for k in kids {
            write_joint(out, order, k, depth + 1, offset_of(k), children, offset_of);
        }
        let _ = writeln!(out, "{ind}}}");
    }
    let offset_of = |b: HumanBone| to_rh(read(first, b).0) * SCALE;
    write_joint(&mut out, &mut order, HumanBone::Hips, 0, Vec3::ZERO, &children, &offset_of);

    // Motion, resampled on timestamps.
    let fps = fps.or(Some(take.header.fps)).filter(|f| *f > 0.0).unwrap_or(60.0);
    let t0 = take.frame(first).t_ms;
    let t1 = take.frame(*body_frames.last().unwrap()).t_ms;
    let count = (((t1 - t0) / 1000.0 * fps).floor() as usize) + 1;
    let _ = writeln!(out, "MOTION\nFrames: {count}\nFrame Time: {:.6}", 1.0 / fps);

    let mut prev_euler: Vec<Vec3> = vec![Vec3::ZERO; order.len()];
    for k in 0..count {
        let t = t0 + k as f64 * 1000.0 / fps;
        // Nearest body frame at or before t.
        let fi = take.index_at(t).unwrap_or(first);
        let fi = (0..=fi).rev().find(|&i| !take.frame(i).body.is_empty()).unwrap_or(first);
        let mut line = String::with_capacity(order.len() * 30);
        for (j, b) in order.iter().enumerate() {
            let (p, q) = read(fi, *b);
            if j == 0 {
                let p = to_rh(p) * SCALE;
                let _ = write!(line, "{:.4} {:.4} {:.4} ", p.x, p.y, p.z);
            }
            let (z, x, y) = to_rh_q(q).to_euler(EulerRot::ZXY);
            let mut e = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
            // Unwrap so curves don't jump by 360°.
            for a in 0..3 {
                let d = e[a] - prev_euler[j][a];
                e[a] -= 360.0 * (d / 360.0).round();
            }
            prev_euler[j] = e;
            let _ = write!(line, "{:.4} {:.4} {:.4} ", e.z, e.x, e.y);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::orv::{OrvHeader, OrvWriter, TRACK_BODY, TrackInfo};

    #[test]
    fn channel_count_matches_values() {
        let dir = tempfile::tempdir().unwrap();
        let names = ["Hips", "Spine", "Head", "LeftUpperArm", "LeftHand"];
        let header = OrvHeader {
            version: 1,
            fps: 30.0,
            tracks: TrackInfo { bone_names: names.iter().map(|s| s.to_string()).collect(), ..Default::default() },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 0,
            performer_name: None,
            recorded_at: String::new(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        };
        let path = dir.path().join("t.orv");
        let mut w = OrvWriter::create(&path, header).unwrap();
        for i in 0..31 {
            let mut body = Vec::new();
            for _ in &names {
                let q = Quat::from_rotation_y(i as f32 * 0.1);
                body.extend_from_slice(&[0.0, 0.1, 0.0, q.x, q.y, q.z, q.w]);
            }
            w.push(i as f64 * 1000.0 / 30.0, TRACK_BODY, &body, &[], &[], &[]).unwrap();
        }
        let take = OrvTake::load(&w.finalize().unwrap()).unwrap();
        let text = to_string(&take, None).unwrap();

        let channels: usize = text
            .lines()
            .filter_map(|l| l.trim().strip_prefix("CHANNELS "))
            .map(|l| l.split_whitespace().next().unwrap().parse::<usize>().unwrap())
            .sum();
        assert_eq!(channels, 6 + 3 * 4);
        let motion = text.split("Frame Time:").nth(1).unwrap();
        let rows: Vec<&str> = motion.lines().skip(1).filter(|l| !l.is_empty()).collect();
        assert_eq!(rows.len(), 31);
        for r in rows {
            assert_eq!(r.split_whitespace().count(), channels);
        }
        assert!(text.contains("JOINT Head"));
        assert!(text.contains("End Site"));
    }
}
