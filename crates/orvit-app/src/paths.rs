//! Where the app keeps its files.
//!
//! - `--data-dir <dir>` wins.
//! - Portable mode: a `data` folder (or `portable.txt`) next to the executable.
//! - Otherwise `%APPDATA%\Orvit\Orvit Protocol` (platform equivalent elsewhere).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data: PathBuf,
    pub settings: PathBuf,
    pub state: PathBuf,
    /// Sign-in and license, see `account.rs`.
    pub account: PathBuf,
    pub scenes: PathBuf,
    pub recordings: PathBuf,
    pub models: PathBuf,
    pub logs: PathBuf,
    pub portable: bool,
}

impl AppPaths {
    pub fn resolve(explicit: Option<PathBuf>) -> Self {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let (data, portable) = if let Some(d) = explicit {
            (d, false)
        } else if let Some(dir) =
            exe_dir.as_ref().filter(|d| d.join("portable.txt").exists() || d.join("data").is_dir())
        {
            (dir.join("data"), true)
        } else if let Some(p) = directories::ProjectDirs::from("com", "Orvit", "Orvit Protocol") {
            (p.data_dir().to_path_buf(), false)
        } else {
            (PathBuf::from("orvit-data"), false)
        };
        let p = Self {
            settings: data.join("settings.json"),
            state: data.join("state.json"),
            account: data.join("account.json"),
            scenes: data.join("scenes"),
            recordings: data.join("recordings"),
            models: data.join("models"),
            logs: data.join("logs"),
            data,
            portable,
        };
        for d in [&p.data, &p.scenes, &p.recordings, &p.models, &p.logs] {
            let _ = std::fs::create_dir_all(d);
        }
        p.seed_models(exe_dir.as_deref());
        p
    }

    /// Copies bundled finger models (next to the exe, or the repo's `models` in dev
    /// builds) into the data folder without overwriting user edits.
    fn seed_models(&self, exe_dir: Option<&Path>) {
        let mut sources = Vec::new();
        if let Some(d) = exe_dir {
            sources.push(d.join("models"));
            // target/{debug,release}/orvit.exe -> repo/models
            sources.push(d.join("../../models"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            sources.push(cwd.join("models"));
        }
        for src in sources {
            let Ok(rd) = std::fs::read_dir(&src) else { continue };
            for e in rd.flatten() {
                let path = e.path();
                if path.extension().is_some_and(|x| x == "json")
                    && let Some(name) = path.file_name()
                {
                    let dst = self.models.join(name);
                    if !dst.exists() {
                        let _ = std::fs::copy(&path, &dst);
                    }
                }
            }
        }
    }

    pub fn scene_file(&self, name: &str) -> PathBuf {
        self.scenes.join(format!("{}.json", orvit_core::config::sanitize_file_stem(name)))
    }

    pub fn list_scenes(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.scenes)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        (p.extension().is_some_and(|x| x == "json"))
                            .then(|| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                            .flatten()
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|s| s.to_lowercase());
        out
    }

    pub fn list_models(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(&self.models)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let p = e.path();
                        (p.extension().is_some_and(|x| x == "json"))
                            .then(|| p.file_name().unwrap().to_string_lossy().into_owned())
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort();
        out
    }

    pub fn recordings_dir(&self, configured: &str) -> PathBuf {
        if configured.trim().is_empty() { self.recordings.clone() } else { PathBuf::from(configured.trim()) }
    }
}

/// UI state that isn't configuration (last scene, window layout).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppState {
    pub last_scene: Option<String>,
}
