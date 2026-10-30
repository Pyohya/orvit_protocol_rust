//! Finds takes under the recordings folder: multi-track manifests (.orvs), single
//! tracks (.orv) and tracks recovered after a crash (.orv.raw).

use std::path::{Path, PathBuf};

use orvit_core::recording::TakeManifest;
use serde::Serialize;

use super::dto::{TakeDto, secs};

pub fn scan(root: &Path) -> Vec<TakeDto> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0;
    while let Some(dir) = stack.pop() {
        visited += 1;
        if visited > 500 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let entries: Vec<_> = rd.flatten().collect();
        let has_manifest = entries.iter().any(|e| e.path().extension().is_some_and(|x| x == "orvs"));
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let modified = e.metadata().and_then(|m| m.modified()).ok().map(secs);
            if name.ends_with(".orvs") {
                let m: TakeManifest = orvit_core::config::load_json(&p).unwrap_or_default();
                out.push(TakeDto {
                    name: name.trim_end_matches(".orvs").to_string(),
                    kind: "multi",
                    tracks: m.tracks.iter().map(|t| t.name.clone()).collect(),
                    duration_ms: m.duration_ms,
                    modified,
                    path: p.display().to_string(),
                });
            } else if !has_manifest && (name.ends_with(".orv") || name.ends_with(".orv.raw")) {
                let recovered = name.ends_with(".raw");
                let path = if recovered { PathBuf::from(p.to_string_lossy().trim_end_matches(".raw")) } else { p };
                out.push(TakeDto {
                    name: name.trim_end_matches(".raw").trim_end_matches(".orv").to_string(),
                    kind: if recovered { "recovered" } else { "single" },
                    tracks: Vec::new(),
                    duration_ms: 0.0,
                    modified,
                    path: path.display().to_string(),
                });
            }
        }
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.modified));
    out
}

/// The .orv files of a take: every track of a manifest, or the file itself.
fn track_files(path: &Path) -> Vec<PathBuf> {
    if path.extension().is_some_and(|e| e == "orvs") {
        let m: TakeManifest = orvit_core::config::load_json(path).unwrap_or_default();
        m.tracks.iter().map(|t| path.parent().unwrap_or(Path::new(".")).join(&t.file)).collect()
    } else {
        vec![path.to_path_buf()]
    }
}

/// Writes each track of a take as BVH next to it. Returns one line per file.
pub fn export_bvh(path: &Path) -> Vec<Result<String, String>> {
    track_files(path)
        .into_iter()
        .map(|f| {
            let out = f.with_extension("bvh");
            orvit_core::recording::OrvTake::load(&f)
                .map_err(|e| e.to_string())
                .and_then(|t| orvit_core::recording::bvh::export(&t, None, &out).map_err(|e| e.to_string()))
                .map(|n| format!("{} ({n} 프레임)", out.display()))
                .map_err(|e| format!("{}: {e}", f.display()))
        })
        .collect()
}

/// One exported file.
#[derive(Debug, Clone, Serialize)]
pub struct ExportDone {
    pub path: String,
    pub frames: usize,
    pub notes: Vec<String>,
}

/// `to` is the target with its particle: "FBX로", "Unity .anim으로".
fn finish(to: &str, src: &Path, out: &Path, r: Result<(usize, Vec<String>), String>) -> Result<ExportDone, String> {
    match r {
        Ok((frames, notes)) => {
            tracing::info!("{to} 내보냈어요: {} ({frames} 프레임)", out.display());
            for n in &notes {
                tracing::info!("{n}");
            }
            Ok(ExportDone { path: out.display().to_string(), frames, notes })
        }
        Err(e) => {
            let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            tracing::warn!("{to} 내보내지 못했어요 ({name}): {e}");
            Err(format!("{name}: {e}"))
        }
    }
}

/// Writes each track as FBX next to it: bones only, or on `character`.
pub fn export_fbx(path: &Path, character: Option<&Path>) -> Vec<Result<ExportDone, String>> {
    use orvit_core::recording::fbx;
    let opts = fbx::FbxOptions { fps: None, character: character.map(Path::to_path_buf) };
    track_files(path)
        .into_iter()
        .map(|f| {
            let out = fbx::default_out(&f, character.is_some());
            let r = fbx::export_file(&f, &opts, &out).map(|r| (r.frames, r.warnings)).map_err(|e| e.to_string());
            finish("FBX로", &f, &out, r)
        })
        .collect()
}

/// Writes each track's face as a Unity .anim next to it.
pub fn export_anim(path: &Path, mesh_path: &str) -> Vec<Result<ExportDone, String>> {
    use orvit_core::recording::anim;
    let opts = anim::AnimOptions { mesh_path: mesh_path.trim().to_string() };
    track_files(path)
        .into_iter()
        .map(|f| {
            let out = anim::default_out(&f);
            let r = anim::export_file(&f, &opts, &out).map(|r| (r.frames, r.warnings)).map_err(|e| e.to_string());
            finish("Unity .anim으로", &f, &out, r)
        })
        .collect()
}
