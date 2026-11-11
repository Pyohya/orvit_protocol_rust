pub mod anim;
pub mod bvh;
pub mod fbx;
pub mod fx;
pub mod orv;
pub mod player;
pub mod session;

use std::path::{Path, PathBuf};

pub use orv::{OrvHeader, OrvTake, OrvWriter, TakeManifest};
pub use player::{LoopRange, PlayTrack, Player, PlayerCmd, PlayerOptions, PlayerStatus};

/// File name of a take without `.orv` / `.orv.raw`.
pub(crate) fn take_stem(take: &Path) -> String {
    let file = take.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = file.to_ascii_lowercase();
    let cut = if lower.ends_with(".orv.raw") {
        8
    } else if lower.ends_with(".orv") {
        4
    } else {
        0
    };
    file[..file.len() - cut].to_string()
}

/// `<folder>/<take stem><suffix>`.
pub(crate) fn sibling(take: &Path, suffix: &str) -> PathBuf {
    take.with_file_name(format!("{}{suffix}", take_stem(take)))
}

/// Whether two paths name the same file (case-insensitive on Windows).
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| std::fs::canonicalize(p).or_else(|_| std::path::absolute(p)).unwrap_or_else(|_| p.to_path_buf());
    let (a, b) = (full(a), full(b));
    if cfg!(windows) { a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase() } else { a == b }
}

#[cfg(test)]
mod tests {
    use super::orv::{OrvHeader, TRACK_BODY, TRACK_FACE, TRACK_FINGERS, TRACK_PROPS, TrackInfo};
    use super::*;
    use std::io::Read;

    /// xorshift: the same damage every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    fn raw_take() -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.orv");
        let header = OrvHeader {
            version: 1,
            fps: 60.0,
            tracks: TrackInfo {
                bone_names: ["Hips", "Spine", "Chest", "Neck", "Head", "LeftUpperArm", "LeftLowerArm", "LeftHand"]
                    .map(String::from)
                    .to_vec(),
                blendshape_names: orvit_vmc::arkit::ARKIT_52.iter().map(|s| s.to_string()).collect(),
                finger_bone_names: vec!["LeftIndexProximal".into(), "LeftIndexIntermediate".into()],
                prop_names: vec!["Sword".into()],
            },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 1,
            performer_name: Some("Kim".into()),
            recorded_at: "2026-11-10T00:00:00Z".into(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        };
        let mut w = OrvWriter::create(&path, header).unwrap();
        let body: Vec<f32> = (0..8).flat_map(|i| [i as f32 * 0.1, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]).collect();
        let fingers: Vec<f32> = (0..2).flat_map(|_| [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]).collect();
        for i in 0..40 {
            let mask = TRACK_BODY | TRACK_FACE | TRACK_FINGERS | if i % 2 == 0 { TRACK_PROPS } else { 0 };
            w.push(i as f64 * 16.6, mask, &body, &[0.25; 52], &fingers, &[1.0; 7]).unwrap();
        }
        let out = w.finalize().unwrap();
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(out).unwrap()).read_to_end(&mut raw).unwrap();
        raw
    }

    /// A take cut short or with bytes changed (bad disk, interrupted copy) must give an
    /// error or a shorter take: reading, exporting or playing it must not panic.
    #[test]
    fn damaged_takes_never_panic() {
        let good = raw_take();
        let dir = tempfile::tempdir().unwrap();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut parsed = 0;
        for round in 0..1500 {
            let mut bytes = good.clone();
            match round % 4 {
                0 => bytes.truncate(rng.below(good.len())),
                1 => {
                    for _ in 0..1 + rng.below(8) {
                        let i = rng.below(bytes.len());
                        bytes[i] = rng.next() as u8;
                    }
                }
                // damage inside the JSON header, where the sizes of everything come from
                2 => {
                    for _ in 0..1 + rng.below(3) {
                        let i = 8 + rng.below(600);
                        bytes[i] = b"0123456789-e.,:\"[]{}n"[rng.below(21)];
                    }
                }
                // non-finite and absurd numbers in the frames
                _ => {
                    for _ in 0..1 + rng.below(20) {
                        let i = rng.below(bytes.len() - 4);
                        let v = [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e38, -1e38][rng.below(5)];
                        bytes[i..i + 4].copy_from_slice(&v.to_be_bytes());
                    }
                }
            }
            let Ok(take) = OrvTake::parse(&bytes) else { continue };
            parsed += 1;
            for i in 0..take.len() {
                let f = take.frame(i);
                let _ = (f.body.len(), f.face.len(), f.fingers.len(), f.props.len());
            }
            let _ = take.index_at(take.last_ms());
            let _ = bvh::to_string(&take, None);
            let _ = anim::to_string(&take, "clip", &anim::AnimOptions { mesh_path: "Face".into() });
            if round % 5 == 0 {
                let _ = fbx::to_bytes(&take, &fbx::FbxOptions { fps: None, character: None });
            }
            if round % 50 == 0 {
                // play it for a moment, seeking around
                let path = dir.path().join(format!("d{round}.orv.raw"));
                std::fs::write(&path, &bytes).unwrap();
                let track = PlayTrack {
                    name: String::new(),
                    performer_id: 1,
                    file: dir.path().join(format!("d{round}.orv")),
                    targets: vec!["127.0.0.1:9".parse().unwrap()],
                };
                let opts = PlayerOptions {
                    max_datagram: 1400,
                    send_status: true,
                    looping: true,
                    speed: 4.0,
                    fx: Default::default(),
                };
                if let Ok(p) = Player::start(vec![track], opts) {
                    for ms in [0.0, 1e12, -5.0, 300.0] {
                        p.send(PlayerCmd::Seek(ms));
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    assert!(p.is_running(), "round {round}: the player thread died");
                }
            }
        }
        assert!(parsed > 300, "only {parsed} damaged takes still parsed");
    }

    /// Timestamps that go backwards (a damaged or hand-made take).
    #[test]
    fn a_take_whose_time_runs_backwards_still_plays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("back.orv");
        let header = OrvHeader {
            version: 1,
            fps: 60.0,
            tracks: TrackInfo { bone_names: vec!["Hips".into()], ..Default::default() },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 1,
            performer_name: None,
            recorded_at: String::new(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        };
        let mut w = OrvWriter::create(&path, header).unwrap();
        for t in [100.0, 80.0, 50.0] {
            w.push(t, TRACK_BODY, &[0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0], &[], &[], &[]).unwrap();
        }
        let file = w.finalize().unwrap();
        let track =
            PlayTrack { name: String::new(), performer_id: 1, file, targets: vec!["127.0.0.1:9".parse().unwrap()] };
        let opts =
            PlayerOptions { max_datagram: 1400, send_status: true, looping: false, speed: 1.0, fx: Default::default() };
        let p = Player::start(vec![track], opts).unwrap();
        p.send(PlayerCmd::Seek(60.0));
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(p.is_running(), "the player thread died");
    }
}
