//! Persistent configuration.
//!
//! Two documents replace the old half-dozen JSON files:
//! - [`Settings`]: devices, network and processing options (`settings.json`).
//! - [`Scene`]: actors and their source → output routing (`scenes/<name>.json`).
//!
//! Every field has a serde default, so files written by older versions or edited by hand
//! still load. Saves are atomic (temp file + rename).

use std::fs;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::frame::{Backend, PropSourceId, SubjectId};

pub const SETTINGS_VERSION: u32 = 1;
pub const SCENE_VERSION: u32 = 1;

// ---------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub output: OutputSettings,
    pub chingmu: ChingMuSettings,
    pub optitrack: OptiTrackSettings,
    pub vicon: ViconSettings,
    pub vmc_in: VmcInSettings,
    pub face: FaceSettings,
    pub fingers: FingerSettings,
    pub props: PropSettings,
    pub vrchat: VrChatSettings,
    pub recording: RecordingSettings,
    pub api: ApiSettings,
    pub update: UpdateSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            output: OutputSettings::default(),
            chingmu: ChingMuSettings::default(),
            optitrack: OptiTrackSettings::default(),
            vicon: ViconSettings::default(),
            vmc_in: VmcInSettings::default(),
            face: FaceSettings::default(),
            fingers: FingerSettings::default(),
            props: PropSettings::default(),
            vrchat: VrChatSettings::default(),
            recording: RecordingSettings::default(),
            api: ApiSettings::default(),
            update: UpdateSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    /// Default destination host for every actor output that doesn't name its own.
    pub target_host: String,
    /// Upper bound for one UDP datagram. 1400 keeps bundles under the Ethernet MTU as the
    /// VMC spec recommends; raise it only for loopback-only setups.
    pub max_datagram: usize,
    /// Prepend `/VMC/Ext/OK 1` and `/VMC/Ext/T` to every body frame.
    pub send_status: bool,
    /// Send `/VMC/Ext/Root/Pos` (identity). Off by default: EVMC4U and others snap the
    /// model root to the origin when they receive it.
    pub send_root: bool,
    /// Mirror every actor left/right.
    pub mirror: bool,
    /// Upper limit on body frames per second per actor (0 = unlimited, send on arrival).
    pub max_body_rate: f32,
    /// Upper limit on face frames per second per actor (0 = unlimited).
    pub max_face_rate: f32,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            target_host: "127.0.0.1".into(),
            max_datagram: orvit_vmc::DEFAULT_MAX_DATAGRAM,
            send_status: true,
            send_root: false,
            mirror: false,
            max_body_rate: 0.0,
            max_face_rate: 60.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChingMuServer {
    /// CMAvatar: retargeted humanoid output.
    #[default]
    CmAvatar,
    /// CMTracker: raw tracker server.
    CmTracker,
}

impl ChingMuServer {
    pub fn prefix(self) -> &'static str {
        match self {
            ChingMuServer::CmAvatar => "MCAvatar",
            ChingMuServer::CmTracker => "MCServer",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChingMuSettings {
    pub enabled: bool,
    pub server: ChingMuServer,
    pub server_ip: String,
    /// Retarget stream (CMAvatar default 3884).
    pub port: u16,
    /// Raw skeleton stream used by Goldilocks (default 3883).
    pub skeleton_port: u16,
    /// Poll rate.
    pub fps: f32,
    /// Path to CMVrpn.dll. Empty = search next to the executable and in `sdk/chingmu`.
    pub dll_path: String,
    /// Multiplier for child bone offsets. `None` = auto-detect from limb lengths.
    pub local_scale: Option<f32>,
    /// Highest human id probed during discovery.
    pub discover_max_human: u32,
    /// Map finger bones from the retarget stream.
    pub fingers: bool,
    /// Ask the DLL to write `trace_log.txt`.
    pub dll_log: bool,
    pub goldilocks: GoldilocksSettings,
}

impl Default for ChingMuSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            server: ChingMuServer::CmAvatar,
            server_ip: "127.0.0.1".into(),
            port: 3884,
            skeleton_port: 3883,
            fps: 60.0,
            dll_path: String::new(),
            local_scale: None,
            discover_max_human: 10,
            fingers: false,
            dll_log: false,
            goldilocks: GoldilocksSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GoldilocksMode {
    #[default]
    Auto,
    Manual,
}

/// Arm blending between ChingMu's retarget and raw skeleton (see `docs/goldilocks.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GoldilocksSettings {
    pub enabled: bool,
    pub mode: GoldilocksMode,
    pub auto_left_arm: bool,
    pub auto_right_arm: bool,
    /// Contact distance (cm) at which the arm is fully retargeted.
    pub near_cm: f32,
    /// Distance (cm) beyond which the arm is fully raw.
    pub far_cm: f32,
    pub hysteresis_cm: f32,
    /// Exponential smoothing speed (1/s).
    pub smooth_speed: f32,
    /// Raw share per arm in manual mode, 0..1.
    pub manual_left: f32,
    pub manual_right: f32,
    /// Include contacts between different performers.
    pub cross_human: bool,
    /// 스냅 레이어 (실험 기능): 몸에 닿은 손을 원본 손 위치 쪽으로 옮긴다.
    pub snap_enabled: bool,
    /// 이 거리(cm) 미만이면 스냅
    pub snap_enter_cm: f32,
    /// 이 거리(cm)를 넘으면 해제
    pub snap_exit_cm: f32,
    /// 옮기는 비율 0..1, 팔의 리타겟 비율을 곱해서 쓴다.
    pub snap_strength: f32,
}

impl Default for GoldilocksSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: GoldilocksMode::Auto,
            auto_left_arm: true,
            auto_right_arm: true,
            near_cm: 15.0,
            far_cm: 40.0,
            hysteresis_cm: 3.0,
            smooth_speed: 8.0,
            manual_left: 0.0,
            manual_right: 0.0,
            cross_human: true,
            snap_enabled: false,
            snap_enter_cm: 5.0,
            snap_exit_cm: 10.0,
            snap_strength: 0.8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OptiTrackSettings {
    pub enabled: bool,
    pub server_ip: String,
    /// Local interface to bind; empty = all interfaces.
    pub local_ip: String,
    pub command_port: u16,
    pub data_port: u16,
    pub multicast: bool,
    pub multicast_group: String,
    pub fingers: bool,
}

impl Default for OptiTrackSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            server_ip: "127.0.0.1".into(),
            local_ip: String::new(),
            command_port: 1510,
            data_port: 1511,
            multicast: true,
            multicast_group: "239.255.42.99".into(),
            fingers: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ViconStreamMode {
    ClientPull,
    #[default]
    ClientPullPreFetch,
    ServerPush,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViconSettings {
    pub enabled: bool,
    pub server_ip: String,
    pub port: u16,
    /// Folder holding ViconDataStreamSDK_C.dll. Empty = search defaults.
    pub dll_dir: String,
    pub stream_mode: ViconStreamMode,
    /// Only stream subjects whose name contains this (empty = all).
    pub subject_filter: String,
    pub fingers: bool,
}

impl Default for ViconSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            server_ip: "127.0.0.1".into(),
            port: 801,
            dll_dir: String::new(),
            stream_mode: ViconStreamMode::ClientPullPreFetch,
            subject_filter: String::new(),
            fingers: true,
        }
    }
}

/// Receive VMC from another performer and route it like any other body/face source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct VmcInSettings {
    pub enabled: bool,
    pub listeners: Vec<VmcInListener>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VmcInListener {
    pub id: u32,
    pub name: String,
    pub port: u16,
}

impl Default for VmcInListener {
    fn default() -> Self {
        Self { id: 0, name: "VMC In".into(), port: orvit_vmc::DEFAULT_PERFORMER_PORT }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceSettings {
    pub enabled: bool,
    pub listen_port: u16,
    pub devices: Vec<FaceDevice>,
    pub processing: FaceProcessing,
}

impl Default for FaceSettings {
    fn default() -> Self {
        Self { enabled: false, listen_port: 49983, devices: Vec::new(), processing: FaceProcessing::default() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FaceApp {
    /// Request packet `FACEMOTION3D_OtherStreaming` to the phone's control port (49993).
    #[default]
    #[serde(rename = "facemotion3d")]
    FaceMotion3D,
    /// Request packet to the phone's port 49983.
    #[serde(rename = "ifacialmocap")]
    IFacialMocap,
    /// Don't send a request; the phone app is set to stream to this PC.
    Passive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceDevice {
    pub id: u32,
    /// Sender IP. Empty = bind to the first unknown sender automatically.
    pub ip: String,
    pub alias: String,
    pub app: FaceApp,
    /// Port the phone listens on for the streaming request (FaceMotion3D 49993).
    pub control_port: u16,
    pub enabled: bool,
}

impl Default for FaceDevice {
    fn default() -> Self {
        Self {
            id: 1,
            ip: String::new(),
            alias: "iPhone".into(),
            app: FaceApp::FaceMotion3D,
            control_port: 49993,
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceProcessing {
    pub clamp01: bool,
    pub smoothing: bool,
    /// 0 (light) .. 1 (heavy). Maps onto One Euro min cutoff and beta.
    pub smoothing_factor: f32,
    pub spike_clamp: bool,
    pub max_delta_per_frame: f32,
    pub deadzone: f32,
    pub mouth_deadzone: f32,
    pub brow_deadzone: f32,
    pub eye_deadzone: f32,
    /// Always send all 52 shapes (missing ones decay to 0). Off = only what arrived.
    pub send_all: bool,
}

impl Default for FaceProcessing {
    fn default() -> Self {
        Self {
            clamp01: true,
            smoothing: true,
            smoothing_factor: 0.4,
            spike_clamp: true,
            max_delta_per_frame: 0.2,
            deadzone: 0.02,
            mouth_deadzone: 0.03,
            brow_deadzone: 0.04,
            eye_deadzone: 0.02,
            send_all: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FingerSettings {
    pub enabled: bool,
    /// StretchSense Hand Engine OSC port.
    pub listen_port: u16,
    /// Retarget model used when an actor doesn't pick one (file name in `models/`).
    pub default_model: String,
}

impl Default for FingerSettings {
    fn default() -> Self {
        Self { enabled: false, listen_port: 9400, default_model: "RAYNOS-chan-1.0.4-Studio.json".into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropSettings {
    pub enabled: bool,
    /// Outputs that receive `/VMC/Ext/Tra/Pos` for every prop.
    pub outputs: Vec<OutputTarget>,
    pub props: Vec<PropConfig>,
}

impl Default for PropSettings {
    fn default() -> Self {
        Self { enabled: false, outputs: vec![OutputTarget::port(39550)], props: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropConfig {
    pub id: u32,
    /// Sent as the tracker serial.
    pub name: String,
    pub source: Option<PropSourceId>,
    pub enabled: bool,
}

impl Default for PropConfig {
    fn default() -> Self {
        Self { id: 1, name: "Prop1".into(), source: None, enabled: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VrChatSettings {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    /// Which actor drives the VRChat trackers.
    pub actor: Option<u32>,
}

impl Default for VrChatSettings {
    fn default() -> Self {
        Self { enabled: false, host: "127.0.0.1".into(), port: 9000, actor: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingSettings {
    /// Empty = `<data dir>/recordings`.
    pub dir: String,
    pub fps: f32,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self { dir: String::new(), fps: 60.0 }
    }
}

/// 로컬 HTTP API (`docs/api.md`). 127.0.0.1에만 연다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiSettings {
    pub enabled: bool,
    /// 0이면 OS가 고른 빈 포트 (테스트용)
    pub port: u16,
}

impl Default for ApiSettings {
    fn default() -> Self {
        Self { enabled: true, port: 9989 }
    }
}

/// 1.0.2까지 기본값이던 GitHub 릴리스 API. 저장소가 비공개라 404만 돌아와서 읽을 때 빈 값으로 바꾼다
const OLD_UPDATE_FEED: &str = "https://api.github.com/repos/Pyohya/orvit_protocol_rust/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    pub auto_check: bool,
    /// 릴리스 확인 주소. 비워 두면 홈페이지의 /latest.json.
    /// GitHub 릴리스 API 응답이나 {version, url, download_url} JSON을 읽는다
    #[serde(deserialize_with = "feed_url")]
    pub feed_url: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { auto_check: true, feed_url: String::new() }
    }
}

fn feed_url<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    Ok(if s.trim() == OLD_UPDATE_FEED { String::new() } else { s })
}

// ---------------------------------------------------------------------------------------
// Scene
// ---------------------------------------------------------------------------------------

/// Where an actor's VMC goes. `host: None` uses [`OutputSettings::target_host`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OutputTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub port: u16,
}

impl OutputTarget {
    pub fn port(port: u16) -> Self {
        Self { host: None, port }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub version: u32,
    pub name: String,
    pub actors: Vec<Actor>,
}

impl Default for Scene {
    fn default() -> Self {
        Self { version: SCENE_VERSION, name: "Untitled".into(), actors: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Actor {
    pub id: u32,
    pub name: String,
    /// Off = keep the mapping but send nothing.
    pub enabled: bool,
    pub body: Option<BodySource>,
    /// Face device id from [`FaceSettings::devices`].
    pub face: Option<u32>,
    /// Glove performer id; drives both hands unless `fingers_left/right` override.
    pub fingers: Option<u32>,
    pub fingers_left: Option<u32>,
    pub fingers_right: Option<u32>,
    /// Finger retarget model file; empty = [`FingerSettings::default_model`].
    pub finger_model: String,
    /// 1.0 = unchanged.
    pub finger_amplify: f32,
    /// `None` = follow `finger_amplify`.
    pub thumb_amplify: Option<f32>,
    pub face_amplify: f32,
    /// First entry is the main output (used for recording/playback).
    pub outputs: Vec<OutputTarget>,
}

impl Default for Actor {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Actor".into(),
            enabled: true,
            body: None,
            face: None,
            fingers: None,
            fingers_left: None,
            fingers_right: None,
            finger_model: String::new(),
            finger_amplify: 1.0,
            thumb_amplify: None,
            face_amplify: 1.0,
            outputs: vec![OutputTarget::port(orvit_vmc::DEFAULT_MARIONETTE_PORT)],
        }
    }
}

impl Actor {
    pub fn glove_left(&self) -> Option<u32> {
        self.fingers_left.or(self.fingers)
    }

    pub fn glove_right(&self) -> Option<u32> {
        self.fingers_right.or(self.fingers)
    }

    pub fn thumb_amp(&self) -> f32 {
        self.thumb_amplify.unwrap_or(self.finger_amplify)
    }

    pub fn main_port(&self) -> Option<u16> {
        self.outputs.first().map(|o| o.port)
    }
}

/// Reference to a body subject. `name` lets a scene survive id changes between sessions
/// (OptiTrack and Vicon assign ids at runtime); `id` is used when no name matches.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BodySource {
    pub backend: Backend,
    pub id: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl BodySource {
    pub fn subject(&self) -> SubjectId {
        SubjectId { backend: self.backend, id: self.id }
    }
}

// ---------------------------------------------------------------------------------------
// Validation and resolution
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigIssue {
    pub actor: Option<u32>,
    pub message: String,
}

impl Scene {
    pub fn actor(&self, id: u32) -> Option<&Actor> {
        self.actors.iter().find(|a| a.id == id)
    }

    pub fn actor_mut(&mut self, id: u32) -> Option<&mut Actor> {
        self.actors.iter_mut().find(|a| a.id == id)
    }

    pub fn next_actor_id(&self) -> u32 {
        self.actors.iter().map(|a| a.id + 1).max().unwrap_or(0)
    }

    /// Port suggestion for a new actor: one past the highest port in use.
    pub fn next_port(&self) -> u16 {
        self.actors
            .iter()
            .flat_map(|a| a.outputs.iter().map(|o| o.port))
            .max()
            .map(|p| p.saturating_add(1))
            .unwrap_or(orvit_vmc::DEFAULT_MARIONETTE_PORT)
    }

    /// Problems worth showing the user. None of them stop the engine.
    pub fn issues(&self) -> Vec<ConfigIssue> {
        let mut out = Vec::new();
        let mut ids = std::collections::HashSet::new();
        let mut bodies = std::collections::HashMap::new();
        let mut ports = std::collections::HashMap::new();
        for a in &self.actors {
            if !ids.insert(a.id) {
                out.push(ConfigIssue { actor: Some(a.id), message: format!("액터 id {}이(가) 겹쳐요", a.id) });
            }
            if a.outputs.is_empty() {
                out.push(ConfigIssue { actor: Some(a.id), message: "출력 포트가 없어요".into() });
            }
            for o in &a.outputs {
                if o.port == 0 {
                    out.push(ConfigIssue { actor: Some(a.id), message: "출력 포트가 0이에요".into() });
                }
                if let Some(prev) = ports.insert((o.host.clone(), o.port), a.id)
                    && prev != a.id
                {
                    out.push(ConfigIssue {
                        actor: Some(a.id),
                        message: format!("포트 {}을(를) {prev}번 액터도 쓰고 있어요", o.port),
                    });
                }
            }
            if let Some(b) = &a.body
                && let Some(prev) = bodies.insert(b.subject(), a.id)
            {
                out.push(ConfigIssue {
                    actor: Some(a.id),
                    message: format!("{} #{}이(가) {prev}번 액터에도 연결돼 있어요", b.backend.label(), b.id),
                });
            }
        }
        out
    }
}

/// Resolves a host string to an IPv4/IPv6 socket address once, at configuration time. The
/// old app passed hostnames to every `send`, which hit DNS per packet.
pub fn resolve_target(host: &str, port: u16) -> Option<SocketAddr> {
    let host = host.trim();
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, port));
    }
    (host, port).to_socket_addrs().ok()?.find(|a| a.is_ipv4())
}

// ---------------------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Parse { path: PathBuf, source: serde_json::Error },
}

pub fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T, ConfigError> {
    match fs::read_to_string(path) {
        Ok(text) => {
            // Tolerate a UTF-8 BOM from Windows editors.
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            serde_json::from_str(text).map_err(|source| ConfigError::Parse { path: path.into(), source })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(source) => Err(ConfigError::Io { path: path.into(), source }),
    }
}

/// Writes JSON atomically: temp file, fsync, rename. Retries the rename briefly because
/// antivirus scanners on Windows hold new files open for a moment.
pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), ConfigError> {
    let io = |source| ConfigError::Io { path: path.into(), source };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(io)?;
    }
    let text = serde_json::to_string_pretty(value).expect("config serializes");
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(io)?;
        f.write_all(text.as_bytes()).map_err(io)?;
        f.sync_all().map_err(io)?;
    }
    let mut last = None;
    for _ in 0..5 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(io(last.unwrap()))
}

/// Scene file names are user-supplied; keep them to safe characters.
pub fn sanitize_file_stem(name: &str) -> String {
    let s: String =
        name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.') { c } else { '_' }).collect();
    let s = s.trim().trim_matches('.').to_string();
    if s.is_empty() { "scene".into() } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_roundtrip() {
        let s = Settings::default();
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn partial_files_fill_defaults() {
        let s: Settings = serde_json::from_str(r#"{"output":{"mirror":true}}"#).unwrap();
        assert!(s.output.mirror);
        assert_eq!(s.output.target_host, "127.0.0.1");
        assert_eq!(s.face.listen_port, 49983);
        let a: Actor = serde_json::from_str(r#"{"id":3,"body":{"backend":"chingmu","id":1}}"#).unwrap();
        assert_eq!(a.outputs[0].port, 39539);
        assert_eq!(a.body.unwrap().backend, Backend::ChingMu);
    }

    #[test]
    fn old_update_feed_becomes_default() {
        let s: Settings = serde_json::from_str(&format!(r#"{{"update":{{"auto_check":false,"feed_url":"{OLD_UPDATE_FEED}"}}}}"#)).unwrap();
        assert_eq!(s.update, UpdateSettings { auto_check: false, feed_url: String::new() });
        let s: Settings = serde_json::from_str(r#"{"update":{"feed_url":"https://example.com/feed.json"}}"#).unwrap();
        assert_eq!(s.update.feed_url, "https://example.com/feed.json");
    }

    #[test]
    fn issues_flag_conflicts() {
        let mut s = Scene::default();
        let body = Some(BodySource { backend: Backend::ChingMu, id: 0, name: String::new() });
        s.actors.push(Actor { id: 0, body: body.clone(), ..Default::default() });
        s.actors.push(Actor { id: 1, body, ..Default::default() });
        let issues = s.issues();
        assert!(issues.iter().any(|i| i.message.contains("포트 39539")));
        assert!(issues.iter().any(|i| i.message.contains("ChingMu #0")));
    }

    #[test]
    fn atomic_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.json");
        let mut s = Settings::default();
        s.output.target_host = "192.168.0.10".into();
        save_json(&path, &s).unwrap();
        let back: Settings = load_json(&path).unwrap();
        assert_eq!(back.output.target_host, "192.168.0.10");
        let missing: Settings = load_json(&dir.path().join("none.json")).unwrap();
        assert_eq!(missing, Settings::default());
    }

    #[test]
    fn resolves_targets() {
        assert_eq!(resolve_target("", 1).unwrap().to_string(), "127.0.0.1:1");
        assert_eq!(resolve_target("localhost", 2).unwrap().to_string(), "127.0.0.1:2");
        assert_eq!(resolve_target("10.0.0.5", 3).unwrap().to_string(), "10.0.0.5:3");
    }

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(sanitize_file_stem("../../etc"), "_.._etc");
        assert_eq!(sanitize_file_stem("공연 1"), "공연 1");
        assert_eq!(sanitize_file_stem(""), "scene");
    }
}
