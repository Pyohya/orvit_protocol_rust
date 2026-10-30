//! Import of the previous app's configuration files.
//!
//! Reads `globalSettings.json`, `bodyDevices.json`, `faceDevices.json`,
//! `fingersConfig.json`, `propsConfig.json`, `vrchatConfig.json`, `mappingConfig.json` and
//! `scenes/*.json` from a data folder (the old app's working directory, or
//! `%APPDATA%\handprotokol` for installed builds). Everything is read leniently: missing
//! or malformed fields keep the new defaults.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::*;
use crate::frame::{Backend, PropSourceId};

const CHINGMU_OFFSET: i64 = 1000;
const OPTITRACK_OFFSET: i64 = 2000;
const VICON_OFFSET: i64 = 3000;
const MANUS_OFFSET: i64 = 4000;

#[derive(Debug, Default)]
pub struct Imported {
    pub settings: Settings,
    pub scenes: Vec<Scene>,
    pub notes: Vec<String>,
}

fn read(dir: &Path, name: &str) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join(name)).ok()?;
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).ok()
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

fn n(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(|x| x.as_f64()).filter(|x| x.is_finite())
}

fn port(v: &Value, k: &str) -> Option<u16> {
    n(v, k).filter(|p| *p >= 1.0 && *p <= 65535.0).map(|p| p as u16)
}

fn b(v: &Value, k: &str) -> Option<bool> {
    v.get(k).and_then(|x| x.as_bool())
}

/// Decodes the old encoded body id: `-(offset + subject)`.
pub fn decode_body_id(id: i64) -> Option<(Backend, u32)> {
    if id >= 0 {
        return None;
    }
    let v = -id;
    for (off, backend) in [
        (MANUS_OFFSET, None),
        (VICON_OFFSET, Some(Backend::Vicon)),
        (OPTITRACK_OFFSET, Some(Backend::OptiTrack)),
        (CHINGMU_OFFSET, Some(Backend::ChingMu)),
    ] {
        if v >= off && v < off + 1000 {
            return backend.map(|b| (b, (v - off) as u32));
        }
    }
    None
}

pub fn import(dir: &Path) -> Imported {
    let mut out = Imported::default();
    let st = &mut out.settings;

    if let Some(g) = read(dir, "globalSettings.json") {
        if let Some(ip) = s(&g, "vmcTargetIp") {
            st.output.target_host = ip;
        }
        if let Some(m) = b(&g, "mirrorEnabled") {
            st.output.mirror = m;
        }
    }

    let mut models: Vec<(String, String)> = Vec::new();
    if let Some(body) = read(dir, "bodyDevices.json") {
        let master = b(&body, "enabled").unwrap_or(true);
        let backends = body.get("backends").cloned().unwrap_or(Value::Null);
        let legacy_type = s(&body, "backendType");
        let on = |name: &str| {
            master && backends.get(name).and_then(|x| b(x, "enabled")).unwrap_or(legacy_type.as_deref() == Some(name))
        };
        let fingers = |name: &str| backends.get(name).and_then(|x| b(x, "fingers"));

        if let Some(c) = body.get("chingmu") {
            let cm = &mut st.chingmu;
            cm.enabled = on("chingmu");
            if s(c, "serverType").as_deref() == Some("cmtracker") {
                cm.server = ChingMuServer::CmTracker;
            }
            if let Some(ip) = s(c, "serverIp") {
                cm.server_ip = ip;
            }
            if let Some(p) = port(c, "serverPort") {
                cm.port = p;
            }
            if let Some(p) = port(c, "skeletonPort") {
                cm.skeleton_port = p;
            }
            if let Some(f) = n(c, "fps").filter(|f| *f > 0.0) {
                cm.fps = f as f32;
            }
            if let Some(p) = s(c, "dllPath") {
                cm.dll_path = p;
            }
            cm.local_scale = n(c, "retargetLocalScale").filter(|x| *x > 0.0).map(|x| x as f32);
            if let Some(f) = fingers("chingmu") {
                cm.fingers = f;
            }
            if let Some(ip) = s(c, "vmcTargetIp")
                && st.output.target_host == "127.0.0.1"
            {
                st.output.target_host = ip;
            }
            let gl = &mut cm.goldilocks;
            gl.enabled = b(c, "goldilocksEnabled").unwrap_or(false);
            if let Some(g) = c.get("goldilocksConfig") {
                if let Some(e) = b(g, "enabled") {
                    gl.enabled = gl.enabled || e;
                }
                if s(g, "mode").as_deref() == Some("manual") {
                    gl.mode = GoldilocksMode::Manual;
                }
                if let Some(x) = n(g, "nearCm") {
                    gl.near_cm = x as f32;
                }
                if let Some(x) = n(g, "farCm") {
                    gl.far_cm = x as f32;
                }
                if let Some(x) = n(g, "smoothSpeed") {
                    gl.smooth_speed = x as f32;
                }
                if let Some(x) = n(g, "hystMarginCm") {
                    gl.hysteresis_cm = x as f32;
                }
                if let Some(l) = g.get("autoLimbs") {
                    gl.auto_left_arm = b(l, "larm").unwrap_or(true);
                    gl.auto_right_arm = b(l, "rarm").unwrap_or(true);
                }
                if let Some(w) = g.get("manualWeights") {
                    gl.manual_left = n(w, "larm").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
                    gl.manual_right = n(w, "rarm").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
                }
            }
        }
        if let Some(o) = body.get("optitrack") {
            let ot = &mut st.optitrack;
            ot.enabled = on("optitrack");
            if let Some(ip) = s(o, "serverIp") {
                ot.server_ip = ip;
            }
            if let Some(ip) = s(o, "localIp") {
                ot.local_ip = ip;
            }
            if let Some(p) = port(o, "commandPort") {
                ot.command_port = p;
            }
            if let Some(p) = port(o, "dataPort") {
                ot.data_port = p;
            }
            ot.multicast = s(o, "connectionType").as_deref() != Some("Unicast");
            if let Some(g) = s(o, "multicastAddress") {
                ot.multicast_group = g;
            }
            if let Some(f) = fingers("optitrack") {
                ot.fingers = f;
            }
        }
        if let Some(v) = body.get("vicon") {
            let vc = &mut st.vicon;
            vc.enabled = on("vicon");
            if let Some(ip) = s(v, "serverIp") {
                vc.server_ip = ip;
            }
            if let Some(p) = port(v, "serverPort") {
                vc.port = p;
            }
            if let Some(d) = s(v, "dllDir") {
                vc.dll_dir = d;
            }
            if s(v, "streamMode").as_deref() == Some("ServerPush") {
                vc.stream_mode = ViconStreamMode::ServerPush;
            }
            if let Some(f) = s(v, "subjectFilter") {
                vc.subject_filter = f;
            }
            if let Some(f) = fingers("vicon") {
                vc.fingers = f;
            }
        }
        if backends.get("manus").and_then(|x| b(x, "enabled")) == Some(true) {
            out.notes.push("Manus gloves were enabled; Manus is not supported yet (it never produced output in the old app either).".into());
        }
    }

    if let Some(f) = read(dir, "faceDevices.json") {
        let fs = &mut st.face;
        fs.enabled = b(&f, "enabled").unwrap_or(true);
        if let Some(r) = f.get("receive")
            && let Some(p) = port(r, "listenPort")
        {
            fs.listen_port = p;
        }
        if let Some(list) = f.get("devices").and_then(|d| d.as_array()) {
            fs.devices = list
                .iter()
                .filter_map(|d| {
                    let id = n(d, "id")? as u32;
                    Some(FaceDevice {
                        id,
                        ip: s(d, "ip").unwrap_or_default(),
                        alias: s(d, "alias").unwrap_or_else(|| format!("iPhone {id}")),
                        app: FaceApp::FaceMotion3D,
                        control_port: port(d, "controlPort").unwrap_or(49993),
                        enabled: b(d, "enabled").unwrap_or(true),
                    })
                })
                .collect();
        }
        if let Some(o) = f.get("options") {
            let p = &mut fs.processing;
            if let Some(x) = b(o, "clamp01") {
                p.clamp01 = x;
            }
            if let Some(x) = b(o, "faceSmoothingEnabled") {
                p.smoothing = x;
            }
            if let Some(x) = n(o, "faceSmoothingFactor") {
                p.smoothing_factor = x as f32;
            }
            if let Some(x) = b(o, "faceSpikeClampEnabled") {
                p.spike_clamp = x;
            }
            if let Some(x) = n(o, "faceMaxDeltaPerFrame") {
                p.max_delta_per_frame = x as f32;
            }
            if let Some(x) = n(o, "faceDeadzone") {
                p.deadzone = x as f32;
            }
            if let Some(x) = n(o, "faceMouthDeadzone") {
                p.mouth_deadzone = x as f32;
            }
            if let Some(x) = n(o, "faceBrowDeadzone") {
                p.brow_deadzone = x as f32;
            }
            if let Some(x) = n(o, "faceEyeDeadzone") {
                p.eye_deadzone = x as f32;
            }
            if let Some(x) = b(o, "faceSendAllArkit52") {
                p.send_all = x;
            }
            if let Some(fps) = n(o, "faceFps").filter(|f| *f > 0.0) {
                st.output.max_face_rate = fps as f32;
            }
        }
    }

    if let Some(f) = read(dir, "fingersConfig.json") {
        st.fingers.enabled = b(&f, "enabled").unwrap_or(true);
        if let Some(p) = port(&f, "inputPort") {
            st.fingers.listen_port = p;
        }
    }

    if let Some(p) = read(dir, "propsConfig.json") {
        let ps = &mut st.props;
        ps.enabled = b(&p, "enabled").unwrap_or(true);
        if let Some(port) = port(&p, "vmcPort") {
            ps.outputs = vec![OutputTarget::port(port)];
        }
        if let Some(list) = p.get("props").and_then(|x| x.as_array()) {
            ps.props = list
                .iter()
                .filter_map(|x| {
                    let id = n(x, "id")? as u32;
                    Some(PropConfig {
                        id,
                        name: s(x, "name").unwrap_or_else(|| format!("Prop{id}")),
                        source: n(x, "sourceId")
                            .filter(|v| *v >= 0.0)
                            .map(|v| PropSourceId { backend: Backend::ChingMu, id: v as u32 }),
                        enabled: b(x, "enabled").unwrap_or(true),
                    })
                })
                .collect();
        }
    }

    if let Some(v) = read(dir, "vrchatConfig.json") {
        st.vrchat.enabled = b(&v, "enabled").unwrap_or(false);
        if let Some(ip) = s(&v, "targetIp") {
            st.vrchat.host = ip;
        }
        if let Some(p) = port(&v, "port") {
            st.vrchat.port = p;
        }
    }

    // scenes/*.json
    let mut scene_files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir.join("scenes")) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                scene_files.push(p);
            }
        }
    }
    scene_files.sort();
    let mapping = dir.join("mappingConfig.json");
    if mapping.exists() {
        scene_files.push(mapping);
    }
    for path in scene_files {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(&text)) else {
            out.notes.push(format!("{}: unreadable, skipped", path.display()));
            continue;
        };
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let name = if name == "mappingConfig" { "Imported".to_string() } else { name };
        let scene = import_scene(&name, &v, &mut models, &mut out.notes);
        if !scene.actors.is_empty() {
            out.scenes.push(scene);
        }
    }

    // A global default model, if the old app had one.
    if let Some((_, file)) = models.first() {
        out.settings.fingers.default_model = file.clone();
    }
    out
}

fn model_file(path: &str) -> String {
    Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
}

fn import_scene(name: &str, v: &Value, models: &mut Vec<(String, String)>, notes: &mut Vec<String>) -> Scene {
    let mut scene = Scene { name: name.to_string(), ..Default::default() };
    let perf_models: Vec<(String, String)> = v
        .get("performerModels")
        .and_then(|m| m.as_object())
        .map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), model_file(x.as_str()?)))).collect())
        .unwrap_or_default();
    models.extend(perf_models.iter().cloned());

    let Some(perfs) = v.get("performers").and_then(|p| p.as_object()) else { return scene };
    let mut ids: Vec<(u32, &Value)> = perfs.iter().filter_map(|(k, x)| Some((k.parse().ok()?, x))).collect();
    ids.sort_by_key(|(id, _)| *id);
    for (id, p) in ids {
        let opt_id = |k: &str| p.get(k).and_then(|x| x.as_i64());
        let mut a = Actor { id, name: s(p, "name").unwrap_or_else(|| format!("Actor {id}")), ..Default::default() };
        a.enabled = b(p, "vmcEnabled").unwrap_or(true);
        if let Some(body) = opt_id("body") {
            match decode_body_id(body) {
                Some((backend, subject)) => a.body = Some(BodySource { backend, id: subject, name: String::new() }),
                None => notes.push(format!("{name}/actor {id}: body source {body} is not supported, skipped")),
            }
        }
        a.face = opt_id("face").filter(|x| *x >= 0).map(|x| x as u32);
        if p.get("fingers").is_some() {
            a.fingers = opt_id("fingers").filter(|x| *x >= 0).map(|x| x as u32);
        } else {
            a.fingers_left = opt_id("fingersLeft").filter(|x| *x >= 0).map(|x| x as u32);
            a.fingers_right = opt_id("fingersRight").filter(|x| *x >= 0).map(|x| x as u32);
        }
        let pct = |k: &str| n(p, k).map(|x| (x / 100.0).clamp(0.0, 2.0) as f32);
        a.finger_amplify = pct("fingerAmplify").unwrap_or(1.0);
        let sync = b(p, "fingerAmplifySync").unwrap_or(true);
        a.thumb_amplify = if sync { None } else { pct("thumbAmplify") };
        a.face_amplify = pct("faceAmplify").unwrap_or(1.0);

        let mut outputs = Vec::new();
        if let Some(main) = port(p, "vmcPort") {
            outputs.push(OutputTarget::port(main));
        } else {
            outputs.push(OutputTarget::port(39539u16.saturating_add(id.min(5) as u16)));
        }
        if let Some(extra) = p.get("vmcPortsExtra").and_then(|x| x.as_array()) {
            for e in extra {
                if let Some(pp) = e.as_f64().filter(|x| *x >= 1.0 && *x <= 65535.0) {
                    let t = OutputTarget::port(pp as u16);
                    if !outputs.contains(&t) && outputs.len() < 5 {
                        outputs.push(t);
                    }
                }
            }
        }
        a.outputs = outputs;

        // Model lookup order in the old app: glove id, then actor id.
        let glove_key = a.fingers.or(a.fingers_left).or(a.fingers_right).map(|g| g.to_string());
        if let Some(m) = glove_key
            .and_then(|k| perf_models.iter().find(|(pk, _)| *pk == k))
            .or_else(|| perf_models.iter().find(|(pk, _)| *pk == id.to_string()))
        {
            a.finger_model = m.1.clone();
        }
        scene.actors.push(a);
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_ids() {
        assert_eq!(decode_body_id(-1000), Some((Backend::ChingMu, 0)));
        assert_eq!(decode_body_id(-1003), Some((Backend::ChingMu, 3)));
        assert_eq!(decode_body_id(-2008), Some((Backend::OptiTrack, 8)));
        assert_eq!(decode_body_id(-3001), Some((Backend::Vicon, 1)));
        assert_eq!(decode_body_id(-4000), None);
        assert_eq!(decode_body_id(5), None);
    }

    #[test]
    fn imports_a_legacy_folder() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        std::fs::write(p.join("globalSettings.json"), r#"{"vmcTargetIp":"192.168.0.20","mirrorEnabled":true}"#)
            .unwrap();
        std::fs::write(
            p.join("bodyDevices.json"),
            r#"{"enabled":true,"backends":{"chingmu":{"enabled":true}},
                "chingmu":{"serverIp":"10.0.0.2","serverPort":3884,"goldilocksEnabled":true,
                           "goldilocksConfig":{"nearCm":12,"autoLimbs":{"larm":false}}},
                "optitrack":{"serverIp":"10.0.0.3","connectionType":"Unicast"}}"#,
        )
        .unwrap();
        std::fs::write(
            p.join("faceDevices.json"),
            r#"{"receive":{"listenPort":50000},"devices":[{"id":1,"ip":"10.0.0.9","alias":"Phone"}],"options":{"faceFps":30}}"#,
        )
        .unwrap();
        std::fs::write(
            p.join("propsConfig.json"),
            r#"{"vmcPort":39600,"props":[{"id":1,"name":"Sword","sourceId":3}]}"#,
        )
        .unwrap();
        std::fs::create_dir(p.join("scenes")).unwrap();
        std::fs::write(
            p.join("scenes").join("Live.json"),
            r#"{"version":1,"performers":{"0":{"name":"Kim","body":-1001,"face":1,"fingers":2,"fingerAmplify":150,
                "vmcPort":39539,"vmcPortsExtra":[39600,39539]}},"performerModels":{"2":"retargetModels/chan-Studio.json"}}"#,
        )
        .unwrap();

        let imp = import(p);
        let s = &imp.settings;
        assert_eq!(s.output.target_host, "192.168.0.20");
        assert!(s.output.mirror);
        assert!(s.chingmu.enabled);
        assert_eq!(s.chingmu.server_ip, "10.0.0.2");
        assert!(s.chingmu.goldilocks.enabled);
        assert_eq!(s.chingmu.goldilocks.near_cm, 12.0);
        assert!(!s.chingmu.goldilocks.auto_left_arm);
        assert!(!s.optitrack.enabled);
        assert!(!s.optitrack.multicast);
        assert_eq!(s.face.listen_port, 50000);
        assert_eq!(s.face.devices[0].alias, "Phone");
        assert_eq!(s.output.max_face_rate, 30.0);
        assert_eq!(s.props.outputs[0].port, 39600);
        assert_eq!(s.props.props[0].source.unwrap().id, 3);

        assert_eq!(imp.scenes.len(), 1);
        let a = &imp.scenes[0].actors[0];
        assert_eq!(a.name, "Kim");
        assert_eq!(a.body.as_ref().unwrap().id, 1);
        assert_eq!(a.face, Some(1));
        assert_eq!(a.fingers, Some(2));
        assert_eq!(a.finger_amplify, 1.5);
        assert_eq!(a.outputs.len(), 2);
        assert_eq!(a.finger_model, "chan-Studio.json");
    }
}
