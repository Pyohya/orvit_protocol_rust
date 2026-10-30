//! Bone map cache, in the old app's `boneMaps/<host>_human<id>.bone_map.json` format so
//! existing caches keep working. Used when the server doesn't resend the hierarchy.

use std::path::{Path, PathBuf};

use orvit_core::skeleton::{SourceBone, infer_human_bone};
use serde::{Deserialize, Serialize};

use super::ffi::{MAX_BONES, SENSOR_BASE};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    generated_at: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    human_id: u32,
    #[serde(default)]
    base_sensor: i32,
    rows: Vec<Row>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    bone_index: usize,
    #[serde(default)]
    sensor: Option<i32>,
    #[serde(default)]
    parent_sensor: Option<i32>,
    #[serde(default)]
    parent_index: Option<i64>,
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vmc_name: Option<String>,
}

fn path(dir: &Path, host: &str, human: u32) -> PathBuf {
    let safe: String =
        host.chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '.' | '@' | '-') { c } else { '_' }).collect();
    dir.join(format!("{safe}_human{human}.bone_map.json"))
}

pub fn save(dir: &Path, host: &str, human: u32, bones: &[SourceBone]) -> std::io::Result<()> {
    let base = SENSOR_BASE + human as i32 * MAX_BONES as i32;
    let rows = bones
        .iter()
        .enumerate()
        .map(|(i, b)| Row {
            bone_index: i,
            sensor: Some(base + i as i32),
            parent_sensor: b.parent.map(|p| base + p as i32),
            parent_index: Some(b.parent.map(|p| p as i64).unwrap_or(-1)),
            name: b.name.clone(),
            vmc_name: infer_human_bone(&b.name).map(|h| h.name().to_string()),
        })
        .collect();
    let f = File {
        schema_version: 1,
        generated_at: orvit_core::recording::session::iso_now(),
        host: host.to_string(),
        human_id: human,
        base_sensor: base,
        rows,
    };
    orvit_core::config::save_json(&path(dir, host, human), &f).map_err(std::io::Error::other)
}

pub fn load(dir: &Path, host: &str, human: u32) -> Option<Vec<SourceBone>> {
    let text = std::fs::read_to_string(path(dir, host, human)).ok()?;
    let f: File = serde_json::from_str(&text).ok()?;
    let mut bones = vec![SourceBone { name: String::new(), parent: None }; MAX_BONES];
    for r in f.rows {
        if r.bone_index >= MAX_BONES {
            continue;
        }
        let parent = r.parent_index.filter(|p| *p >= 0 && (*p as usize) < MAX_BONES).map(|p| p as usize);
        // Trust a recorded humanoid name over the raw bone name.
        let name = r.vmc_name.filter(|v| orvit_vmc::HumanBone::from_name(v).is_some()).unwrap_or(r.name);
        bones[r.bone_index] = SourceBone { name, parent };
    }
    let named = bones.iter().filter(|b| infer_human_bone(&b.name).is_some()).count();
    (named >= 8).then_some(bones)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("orvit-bm-{}", std::process::id()));
        let names =
            ["Root", "Hips", "Spine", "Chest", "Neck", "Head", "Shoulder.L", "Upper_arm.L", "Lower_arm.L", "Hand.L"];
        let bones: Vec<SourceBone> = names
            .iter()
            .enumerate()
            .map(|(i, n)| SourceBone { name: n.to_string(), parent: i.checked_sub(1) })
            .collect();
        save(&dir, "MCAvatar@1.2.3.4:3884", 2, &bones).unwrap();
        assert!(dir.join("MCAvatar@1.2.3.4_3884_human2.bone_map.json").exists());
        let back = load(&dir, "MCAvatar@1.2.3.4:3884", 2).unwrap();
        assert_eq!(back[7].name, "LeftUpperArm");
        assert_eq!(back[7].parent, Some(6));
        assert_eq!(back[0].parent, None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
