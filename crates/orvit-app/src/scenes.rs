//! Scene files on disk, for the hub: list with a summary, create, rename, duplicate, delete.
//! The runtime only ever has one scene open; these work without it.

use std::time::SystemTime;

use orvit_core::config::{self, Scene, sanitize_file_stem};

use crate::paths::{AppPaths, AppState};

#[derive(Debug, Clone)]
pub struct SceneSummary {
    pub name: String,
    pub actors: Vec<String>,
    /// Main output port of each actor.
    pub ports: Vec<u16>,
    pub modified: Option<SystemTime>,
    /// Set when the file exists but can't be read.
    pub error: Option<String>,
}

pub fn list(paths: &AppPaths) -> Vec<SceneSummary> {
    let mut out: Vec<SceneSummary> = paths
        .list_scenes()
        .into_iter()
        .map(|name| {
            let file = paths.scene_file(&name);
            let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            match config::load_json::<Scene>(&file) {
                Ok(s) => SceneSummary {
                    actors: s.actors.iter().map(|a| a.name.clone()).collect(),
                    ports: s.actors.iter().filter_map(|a| a.main_port()).collect(),
                    name,
                    modified,
                    error: None,
                },
                Err(e) => {
                    SceneSummary { name, actors: Vec::new(), ports: Vec::new(), modified, error: Some(e.to_string()) }
                }
            }
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out
}

/// The scene opened last, if it still exists.
pub fn last_opened(paths: &AppPaths) -> Option<String> {
    let state: AppState = config::load_json(&paths.state).unwrap_or_default();
    state.last_scene.filter(|n| paths.scene_file(n).exists())
}

fn check_free(paths: &AppPaths, name: &str) -> Result<String, String> {
    // Check before sanitizing: the sanitizer turns an empty name into "scene".
    if name.trim().is_empty() {
        return Err("이름을 입력하세요.".into());
    }
    let name = sanitize_file_stem(name.trim());
    if paths.scene_file(&name).exists() {
        return Err(format!("'{name}' 씬이 이미 있습니다."));
    }
    Ok(name)
}

pub fn create(paths: &AppPaths, name: &str) -> Result<String, String> {
    let name = check_free(paths, name)?;
    config::save_json(&paths.scene_file(&name), &Scene { name: name.clone(), ..Default::default() })
        .map_err(|e| e.to_string())?;
    Ok(name)
}

pub fn rename(paths: &AppPaths, old: &str, new: &str) -> Result<String, String> {
    if sanitize_file_stem(new.trim()) == old {
        return Ok(old.to_string());
    }
    let new = check_free(paths, new)?;
    let mut scene: Scene = config::load_json(&paths.scene_file(old)).map_err(|e| e.to_string())?;
    scene.name = new.clone();
    config::save_json(&paths.scene_file(&new), &scene).map_err(|e| e.to_string())?;
    std::fs::remove_file(paths.scene_file(old)).map_err(|e| e.to_string())?;
    let state: AppState = config::load_json(&paths.state).unwrap_or_default();
    if state.last_scene.as_deref() == Some(old) {
        let _ = config::save_json(&paths.state, &AppState { last_scene: Some(new.clone()) });
    }
    Ok(new)
}

/// Copies `name` to the first free "name 복사본", "name 복사본 2", ...
pub fn duplicate(paths: &AppPaths, name: &str) -> Result<String, String> {
    let mut scene: Scene = config::load_json(&paths.scene_file(name)).map_err(|e| e.to_string())?;
    let new = (1..)
        .map(|i| if i == 1 { format!("{name} 복사본") } else { format!("{name} 복사본 {i}") })
        .find(|n| !paths.scene_file(n).exists())
        .unwrap_or_default();
    scene.name = new.clone();
    config::save_json(&paths.scene_file(&new), &scene).map_err(|e| e.to_string())?;
    Ok(new)
}

pub fn delete(paths: &AppPaths, name: &str) -> Result<(), String> {
    std::fs::remove_file(paths.scene_file(name)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths() -> (tempdir::Dir, AppPaths) {
        let dir = tempdir::Dir::new();
        let paths = AppPaths::resolve(Some(dir.0.clone()));
        (dir, paths)
    }

    mod tempdir {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
                let p = std::env::temp_dir().join(format!("orvit-scenes-{n}"));
                std::fs::create_dir_all(&p).unwrap();
                Self(p)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn create_rename_duplicate_delete() {
        let (_dir, paths) = temp_paths();
        assert_eq!(create(&paths, "  Live  ").unwrap(), "Live");
        assert!(create(&paths, "Live").is_err());
        assert!(create(&paths, "   ").is_err());
        assert_eq!(duplicate(&paths, "Live").unwrap(), "Live 복사본");
        assert_eq!(duplicate(&paths, "Live").unwrap(), "Live 복사본 2");
        assert_eq!(rename(&paths, "Live", "Show").unwrap(), "Show");
        assert!(rename(&paths, "Show", "Live 복사본").is_err());
        let names: Vec<String> = list(&paths).into_iter().map(|s| s.name).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&"Show".to_string()) && !names.contains(&"Live".to_string()));
        let show: Scene = config::load_json(&paths.scene_file("Show")).unwrap();
        assert_eq!(show.name, "Show");
        delete(&paths, "Show").unwrap();
        assert_eq!(list(&paths).len(), 2);
    }
}
