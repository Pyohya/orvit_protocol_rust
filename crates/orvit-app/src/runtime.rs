//! Runtime: owns the engine, the sources and the player, and keeps them in line with the
//! current settings and scene. Both the GUI and headless mode drive this.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use orvit_core::config::{self, Scene, Settings};
use orvit_core::engine::{Command, EngineHandle, EnginePaths, HostTable, RecordRequest};
use orvit_core::frame::Backend;
use orvit_core::recording::player::{PlayTrack, Player, PlayerCmd, PlayerOptions, tracks_from_manifest};
use orvit_core::recording::session::SessionResult;
use orvit_core::telemetry::Telemetry;
use orvit_sources::SourceHandle;
use orvit_sources::chingmu::ChingMuParams;
use parking_lot::RwLock;

use crate::paths::{AppPaths, AppState};

#[derive(Default)]
struct Sources {
    chingmu: Option<(config::ChingMuSettings, ChingMuParams, SourceHandle)>,
    optitrack: Option<(config::OptiTrackSettings, SourceHandle)>,
    vicon: Option<(config::ViconSettings, SourceHandle)>,
    face: Option<(config::FaceSettings, SourceHandle)>,
    fingers: Option<(config::FingerSettings, SourceHandle)>,
    vmc_in: Option<(config::VmcInSettings, Vec<SourceHandle>)>,
}

pub struct Runtime {
    pub paths: AppPaths,
    engine: EngineHandle,
    telemetry: Arc<RwLock<Telemetry>>,
    settings: Settings,
    scene: Scene,
    scene_name: Option<String>,
    sources: Sources,
    player: Option<Player>,
    /// Targets and mute state per play track, as last sent to the player.
    play_tracks: Vec<(Vec<SocketAddr>, bool)>,
    dirty_settings: Option<Instant>,
    dirty_scene: Option<Instant>,
    pub last_recording: Option<SessionResult>,
}

impl Runtime {
    /// Starts with the scene opened last (or the first one), for headless mode.
    pub fn new(paths: AppPaths) -> anyhow::Result<Self> {
        let state: AppState = config::load_json(&paths.state).unwrap_or_default();
        let scene =
            state.last_scene.filter(|n| paths.scene_file(n).exists()).or_else(|| paths.list_scenes().first().cloned());
        let mut rt = Self::start(paths)?;
        if let Some(name) = scene
            && let Err(e) = rt.open_scene(&name)
        {
            tracing::error!("{e}");
        }
        rt.apply();
        Ok(rt)
    }

    /// Starts with `scene` open, for the GUI after the hub.
    pub fn open(paths: AppPaths, scene: &str) -> anyhow::Result<Self> {
        let mut rt = Self::start(paths)?;
        rt.open_scene(scene)?;
        rt.apply();
        Ok(rt)
    }

    fn start(paths: AppPaths) -> anyhow::Result<Self> {
        let settings: Settings = match config::load_json(&paths.settings) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("{e}. 기본 설정으로 시작해요 (깨진 파일은 .bak으로 남겨 뒀어요)");
                let _ = std::fs::copy(&paths.settings, paths.settings.with_extension("json.bak"));
                Settings::default()
            }
        };
        let engine = EngineHandle::spawn(EnginePaths {
            models_dir: paths.models.clone(),
            recordings_dir: paths.recordings_dir(&settings.recording.dir),
        })?;
        let telemetry = engine.telemetry();
        Ok(Self {
            paths,
            engine,
            telemetry,
            settings,
            scene: Scene::default(),
            scene_name: None,
            sources: Sources::default(),
            player: None,
            play_tracks: Vec::new(),
            dirty_settings: None,
            dirty_scene: None,
            last_recording: None,
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn scene_name(&self) -> Option<&str> {
        self.scene_name.as_deref()
    }

    pub fn telemetry(&self) -> Arc<RwLock<Telemetry>> {
        self.telemetry.clone()
    }

    /// Replaces settings; saved shortly after the last change.
    pub fn update_settings(&mut self, s: Settings) {
        if s != self.settings {
            self.settings = s;
            self.dirty_settings = Some(Instant::now());
            self.apply();
        }
    }

    pub fn update_scene(&mut self, s: Scene) {
        if s != self.scene {
            self.scene = s;
            self.dirty_scene = Some(Instant::now());
            self.apply();
        }
    }

    /// Persists pending edits after a short debounce. Call regularly.
    pub fn tick(&mut self) {
        let due = |t: Option<Instant>| t.is_some_and(|t| t.elapsed() > Duration::from_millis(400));
        if due(self.dirty_settings) {
            self.save_settings();
        }
        if due(self.dirty_scene) {
            self.save_scene();
        }
        // Restart sources that died (e.g. the port was busy and is now free) at most
        // every few seconds: handled by the user re-applying, not automatically, so a
        // misconfiguration doesn't spin.
        if let Some(p) = &self.player
            && !p.is_running()
        {
            self.stop_playback();
        }
    }

    pub fn save_settings(&mut self) {
        self.dirty_settings = None;
        if let Err(e) = config::save_json(&self.paths.settings, &self.settings) {
            tracing::error!("설정을 저장하지 못했어요: {e}");
        }
    }

    pub fn save_scene(&mut self) {
        self.dirty_scene = None;
        let name = self.scene_name.clone().unwrap_or_else(|| self.scene.name.clone());
        if name.trim().is_empty() {
            return;
        }
        if let Err(e) = config::save_json(&self.paths.scene_file(&name), &self.scene) {
            tracing::error!("씬을 저장하지 못했어요: {e}");
        }
        self.scene_name = Some(name);
        self.save_state();
    }

    fn save_state(&self) {
        let st = AppState { last_scene: self.scene_name.clone() };
        let _ = config::save_json(&self.paths.state, &st);
    }

    pub fn flush(&mut self) {
        if self.dirty_settings.is_some() {
            self.save_settings();
        }
        if self.dirty_scene.is_some() {
            self.save_scene();
        }
    }

    /// Switches to the scene `name`. On an error the scene that was open stays open: a
    /// name that doesn't exist or a file that can't be read must not turn into an empty
    /// scene that sends nothing.
    pub fn open_scene(&mut self, name: &str) -> anyhow::Result<()> {
        self.flush();
        let path = self.paths.scene_file(name);
        if !path.is_file() {
            anyhow::bail!("'{name}' 씬이 없어요.");
        }
        let mut s: Scene =
            config::load_json(&path).map_err(|e| anyhow::anyhow!("'{name}' 씬 파일을 읽지 못했어요: {e}"))?;
        if s.name.trim().is_empty() {
            s.name = name.to_string();
        }
        self.scene = s;
        self.scene_name = Some(name.to_string());
        self.save_state();
        tracing::info!("씬 '{name}'을(를) 열었어요");
        self.apply();
        Ok(())
    }

    pub fn import_legacy(&mut self, dir: &Path) -> Vec<String> {
        let imp = orvit_core::legacy::import(dir);
        let mut notes = imp.notes;
        self.settings = imp.settings;
        self.save_settings();
        let mut first = None;
        for s in imp.scenes {
            let path = self.paths.scene_file(&s.name);
            let name = if path.exists() { format!("{} (imported)", s.name) } else { s.name.clone() };
            if let Err(e) = config::save_json(&self.paths.scene_file(&name), &Scene { name: name.clone(), ..s }) {
                notes.push(e.to_string());
            }
            first.get_or_insert(name);
        }
        // Old retarget models live next to the old app.
        for d in [dir.join("retargetModels"), dir.join("resources").join("retargetModels")] {
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let dst = self.paths.models.join(e.file_name());
                    if !dst.exists() {
                        let _ = std::fs::copy(e.path(), dst);
                    }
                }
            }
        }
        if let Some(n) = first
            && let Err(e) = self.open_scene(&n)
        {
            notes.push(e.to_string());
        }
        self.apply();
        notes
    }

    // -----------------------------------------------------------------------------------
    // Applying configuration
    // -----------------------------------------------------------------------------------

    fn hosts(&self) -> HostTable {
        let mut hosts: HashSet<String> = HashSet::new();
        let s = &self.settings;
        hosts.insert(s.output.target_host.clone());
        hosts.insert(s.vrchat.host.clone());
        for o in &s.props.outputs {
            if let Some(h) = &o.host {
                hosts.insert(h.clone());
            }
        }
        for a in &self.scene.actors {
            for o in &a.outputs {
                if let Some(h) = &o.host {
                    hosts.insert(h.clone());
                }
            }
        }
        hosts
            .into_iter()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty() && h.parse::<IpAddr>().is_err() && !h.eq_ignore_ascii_case("localhost"))
            .map(|h| {
                let ip = (h.as_str(), 0u16)
                    .to_socket_addrs()
                    .ok()
                    .and_then(|mut a| a.find(SocketAddr::is_ipv4))
                    .map(|a| a.ip());
                if ip.is_none() {
                    tracing::warn!("호스트 '{h}'의 주소를 찾지 못했어요");
                }
                (h, ip)
            })
            .collect()
    }

    pub fn apply(&mut self) {
        self.engine.send(Command::Configure {
            settings: Arc::new(self.settings.clone()),
            scene: Arc::new(self.scene.clone()),
            hosts: self.hosts(),
        });
        self.sync_sources();
    }

    fn sync_sources(&mut self) {
        let tx = self.engine.events();
        let s = self.settings.clone();
        let src = &mut self.sources;

        // ChingMu also needs the tracker ids its props use.
        let params = ChingMuParams {
            prop_ids: s
                .props
                .props
                .iter()
                .filter(|p| s.props.enabled && p.enabled)
                .filter_map(|p| p.source.filter(|x| x.backend == Backend::ChingMu).map(|x| x.id))
                .collect(),
            data_dir: self.paths.data.clone(),
        };
        let want = s.chingmu.enabled.then(|| (s.chingmu.clone(), params));
        let have = src.chingmu.as_ref().map(|(c, p, _)| (c.clone(), p.clone()));
        if want != have {
            src.chingmu = None; // drop = stop
            if let Some((c, p)) = want {
                let h = orvit_sources::chingmu::spawn(c.clone(), p.clone(), tx.clone());
                src.chingmu = Some((c, p, h));
            }
        }

        restart(&mut src.optitrack, s.optitrack.enabled.then(|| s.optitrack.clone()), |c| {
            orvit_sources::natnet::spawn(c, tx.clone())
        });
        restart(&mut src.vicon, s.vicon.enabled.then(|| s.vicon.clone()), |c| {
            orvit_sources::vicon::spawn(c, self.paths.data.clone(), tx.clone())
        });
        restart(&mut src.face, s.face.enabled.then(|| s.face.clone()), |c| orvit_sources::face::spawn(c, tx.clone()));
        restart(&mut src.fingers, s.fingers.enabled.then(|| s.fingers.clone()), |c| {
            orvit_sources::fingers::spawn(c, tx.clone())
        });

        let want_vmc = (s.vmc_in.enabled && !s.vmc_in.listeners.is_empty()).then(|| s.vmc_in.clone());
        if want_vmc.as_ref() != src.vmc_in.as_ref().map(|(c, _)| c) {
            src.vmc_in = None;
            if let Some(c) = want_vmc {
                let hs = orvit_sources::vmc_in::spawn(c.listeners.clone(), tx.clone());
                src.vmc_in = Some((c, hs));
            }
        }
    }

    /// Restarts a source even if its settings didn't change (e.g. after unplugging).
    pub fn reconnect(&mut self, which: &str) {
        match which {
            "chingmu" => self.sources.chingmu = None,
            "optitrack" => self.sources.optitrack = None,
            "vicon" => self.sources.vicon = None,
            "face" => self.sources.face = None,
            "fingers" => self.sources.fingers = None,
            "vmc_in" => self.sources.vmc_in = None,
            _ => {}
        }
        self.sync_sources();
    }

    // -----------------------------------------------------------------------------------
    // Output, recording, playback
    // -----------------------------------------------------------------------------------

    pub fn set_paused(&self, paused: bool) {
        self.engine.send(Command::SetPaused(paused));
    }

    pub fn start_recording(&mut self, name: String, actors: Vec<u32>, fps: f32) -> anyhow::Result<()> {
        if self.player.is_some() {
            anyhow::bail!("재생 중에는 녹화할 수 없어요. 재생을 먼저 멈춰 주세요.");
        }
        let root = Some(self.recordings_root());
        self.engine.send(Command::StartRecording(RecordRequest { name, actors, fps, tracks: 0, root }));
        Ok(())
    }

    /// Stops recording and waits until the take is on disk. Holds the runtime the whole
    /// time, so callers that can let go of it use [`Runtime::begin_stop_recording`].
    pub fn stop_recording(&mut self) -> Option<SessionResult> {
        let res = wait_saved(&self.begin_stop_recording());
        self.last_recording = res.clone();
        res
    }

    /// Stops recording now; the result arrives once the take is written and compressed,
    /// which takes a while for a long take. The channel closes with nothing in it when
    /// no recording was running.
    pub fn begin_stop_recording(&self) -> crossbeam_channel::Receiver<SessionResult> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.engine.send(Command::StopRecording(Some(tx)));
        rx
    }

    /// Output addresses for a recorded performer: the scene's actor with that id, else
    /// the port stored in the manifest.
    pub fn targets_for(&self, performer: i64, port: Option<u16>) -> Vec<SocketAddr> {
        let host = &self.settings.output.target_host;
        let ip = |h: Option<&str>| -> Option<IpAddr> {
            let h = h.filter(|h| !h.trim().is_empty()).unwrap_or(host).trim();
            if h.is_empty() || h.eq_ignore_ascii_case("localhost") {
                return Some(IpAddr::from([127, 0, 0, 1]));
            }
            h.parse().ok().or_else(|| (h, 0u16).to_socket_addrs().ok()?.find(SocketAddr::is_ipv4).map(|a| a.ip()))
        };
        if let Some(a) = self.scene.actors.iter().find(|a| a.id as i64 == performer) {
            return a.outputs.iter().filter_map(|o| Some(SocketAddr::new(ip(o.host.as_deref())?, o.port))).collect();
        }
        port.and_then(|p| Some(SocketAddr::new(ip(None)?, p))).into_iter().collect()
    }

    pub fn play(&mut self, path: &Path) -> anyhow::Result<()> {
        if self.telemetry.read().recording.active {
            anyhow::bail!("녹화 중에는 재생할 수 없어요.");
        }
        self.stop_playback();
        let tracks = if path.extension().is_some_and(|e| e == "orvs") {
            tracks_from_manifest(path, |pid, port| self.targets_for(pid, port))?
        } else {
            let take = orvit_core::recording::OrvTake::load(path)?;
            let pid = take.header.performer_id;
            let mut targets = self.targets_for(pid, None);
            if targets.is_empty() {
                targets = self.scene.actors.first().map(|a| self.targets_for(a.id as i64, None)).unwrap_or_default();
            }
            vec![PlayTrack {
                name: take.header.performer_name.clone().unwrap_or_default(),
                performer_id: pid,
                file: path.to_path_buf(),
                targets,
            }]
        };
        let opts = PlayerOptions {
            max_datagram: self.settings.output.max_datagram,
            send_status: self.settings.output.send_status,
            looping: false,
            speed: 1.0,
            fx: Default::default(),
        };
        self.play_tracks = tracks.iter().map(|t| (t.targets.clone(), false)).collect();
        let player = Player::start(tracks, opts)?;
        self.player = Some(player);
        self.sync_playback();
        Ok(())
    }

    /// Hands the engine every address the take sends to; actors elsewhere stay live.
    /// A muted track sends nothing, so its actor goes back to live input.
    fn sync_playback(&self) {
        let targets = self.player.as_ref().map(|_| {
            self.play_tracks.iter().filter(|(_, muted)| !muted).flat_map(|(t, _)| t.iter().copied()).collect()
        });
        self.engine.send(Command::SetPlayback(targets));
    }

    pub fn player(&self) -> Option<&Player> {
        self.player.as_ref()
    }

    pub fn player_cmd(&mut self, cmd: PlayerCmd) {
        let Some(p) = &self.player else { return };
        let changed = match &cmd {
            PlayerCmd::Mute { track, muted } => self.play_tracks.get_mut(*track).map(|t| t.1 = *muted).is_some(),
            PlayerCmd::Targets { track, targets } => {
                self.play_tracks.get_mut(*track).map(|t| t.0 = targets.clone()).is_some()
            }
            _ => false,
        };
        p.send(cmd);
        if changed {
            self.sync_playback();
        }
    }

    pub fn stop_playback(&mut self) {
        self.play_tracks.clear();
        if self.player.take().is_some() {
            self.engine.send(Command::SetPlayback(None));
        }
    }

    pub fn recordings_root(&self) -> PathBuf {
        self.paths.recordings_dir(&self.settings.recording.dir)
    }

    /// Saves, stops recording and playback, and stops the engine and every source so
    /// their ports are free again. Returns what an unfinished recording saved.
    pub fn close(mut self) -> Option<SessionResult> {
        self.flush();
        self.stop_playback();
        let saved = if self.telemetry.read().recording.active { self.stop_recording() } else { None };
        self.sources = Sources::default();
        self.engine.shutdown();
        saved
    }

    /// [`Runtime::close`] plus the ChingMu DLL's own thread, which can't be restarted.
    /// Call once, at process exit.
    pub fn shutdown(self) {
        self.close();
        orvit_sources::chingmu::shutdown_dll();
    }
}

/// Waits for a take to be saved. The files are finished either way; a timeout only
/// loses the report.
pub fn wait_saved(rx: &crossbeam_channel::Receiver<SessionResult>) -> Option<SessionResult> {
    rx.recv_timeout(Duration::from_secs(600)).ok()
}

fn restart<C: Clone + PartialEq>(
    slot: &mut Option<(C, SourceHandle)>,
    want: Option<C>,
    spawn: impl FnOnce(C) -> SourceHandle,
) {
    let have = slot.as_ref().map(|(c, _)| c);
    if want.as_ref() == have {
        return;
    }
    *slot = None;
    if let Some(c) = want {
        let h = spawn(c.clone());
        *slot = Some((c, h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Leaving a scene for the hub and opening another must work any number of times:
    /// the engine stops cleanly and a new one starts.
    #[test]
    fn open_close_open_again() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("orvit-runtime-{n}"));
        let paths = AppPaths::resolve(Some(dir.clone()));
        crate::scenes::create(&paths, "A").unwrap();
        crate::scenes::create(&paths, "B").unwrap();
        for name in ["A", "B", "A"] {
            let rt = Runtime::open(paths.clone(), name).unwrap();
            assert_eq!(rt.scene_name(), Some(name));
            assert!(rt.close().is_none());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A scene that isn't there, or whose file is damaged, is an error, not an empty scene.
    #[test]
    fn a_missing_or_broken_scene_does_not_open_empty() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("orvit-runtime-bad-{n}"));
        let paths = AppPaths::resolve(Some(dir.clone()));
        crate::scenes::create(&paths, "공연").unwrap();
        std::fs::write(paths.scene_file("깨짐"), "{ \"name\": \"깨짐\", \"actors\": [ {").unwrap();

        assert!(Runtime::open(paths.clone(), "없는씬").is_err());
        assert!(!paths.scene_file("없는씬").exists(), "no file appears for a name that was never created");
        let e = Runtime::open(paths.clone(), "깨짐").err().expect("a damaged file is an error").to_string();
        assert!(e.contains("깨짐"), "{e}");

        // switching to a bad scene keeps the one that is open
        let mut rt = Runtime::open(paths.clone(), "공연").unwrap();
        assert!(rt.open_scene("깨짐").is_err());
        assert!(rt.open_scene("없는씬").is_err());
        assert_eq!(rt.scene_name(), Some("공연"));
        rt.close();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The GUI calls these directly, so the rule the local API enforces lives here too.
    #[test]
    fn recording_and_playback_exclude_each_other() {
        use orvit_core::recording::orv::{OrvHeader, OrvWriter, TRACK_BODY, TrackInfo};

        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("orvit-runtime-rec-{n}"));
        let paths = AppPaths::resolve(Some(dir.clone()));
        crate::scenes::create(&paths, "A").unwrap();
        let take = dir.join("t.orv");
        let header = OrvHeader {
            version: 1,
            fps: 60.0,
            tracks: TrackInfo { bone_names: vec!["Hips".into()], ..Default::default() },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 0,
            performer_name: None,
            recorded_at: String::new(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        };
        let mut w = OrvWriter::create(&take, header).unwrap();
        for i in 0..60 {
            w.push(i as f64 * 1000.0 / 60.0, TRACK_BODY, &[0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0], &[], &[], &[]).unwrap();
        }
        w.finalize().unwrap();

        let mut rt = Runtime::open(paths, "A").unwrap();
        rt.play(&take).unwrap();
        assert!(rt.start_recording(String::new(), vec![], 60.0).is_err());
        rt.stop_playback();

        rt.start_recording("r".into(), vec![], 60.0).unwrap();
        let t0 = Instant::now();
        while !rt.telemetry().read().recording.active && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(rt.telemetry().read().recording.active);
        assert!(rt.play(&take).is_err());
        assert!(rt.player().is_none());
        rt.close();
        let _ = std::fs::remove_dir_all(dir);
    }
}
