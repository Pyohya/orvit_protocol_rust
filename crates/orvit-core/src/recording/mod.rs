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
