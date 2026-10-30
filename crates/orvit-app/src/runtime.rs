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
        if let Some(name) = scene {
            rt.open_scene(&name);
        }
        rt.apply();
        Ok(rt)
    }

    /// Starts with `scene` open, for the GUI after the hub.
    pub fn open(paths: AppPaths, scene: &str) -> anyhow::Result<Self> {
        let mut rt = Self::start(paths)?;
        rt.open_scene(scene);
        rt.apply();
        Ok(rt)
    }

    fn start(paths: AppPaths) -> anyhow::Result<Self> {
        let settings: Settings = match config::load_json(&paths.settings) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!("{e}; starting with default settings (the broken file is kept as .bak)");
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
            self.player = None;
            self.engine.send(Command::SetPlaybackActive(false));
        }
    }

    pub fn save_settings(&mut self) {
        self.dirty_settings = None;
        if let Err(e) = config::save_json(&self.paths.settings, &self.settings) {
            tracing::error!("saving settings: {e}");
        }
    }

    pub fn save_scene(&mut self) {
        self.dirty_scene = None;
        let name = self.scene_name.clone().unwrap_or_else(|| self.scene.name.clone());
        if name.trim().is_empty() {
            return;
        }
        if let Err(e) = config::save_json(&self.paths.scene_file(&name), &self.scene) {
            tracing::error!("saving scene: {e}");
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

    pub fn open_scene(&mut self, name: &str) {
        self.flush();
        let path = self.paths.scene_file(name);
        match config::load_json::<Scene>(&path) {
            Ok(mut s) => {
                if s.name.trim().is_empty() {
                    s.name = name.to_string();
                }
                self.scene = s;
                self.scene_name = Some(name.to_string());
                self.save_state();
                tracing::info!("scene '{name}' opened");
                self.apply();
            }
            Err(e) => tracing::error!("{e}"),
        }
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
        if let Some(n) = first {
            self.open_scene(&n);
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
                    tracing::warn!("cannot resolve host '{h}'");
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

    pub fn start_recording(&mut self, name: String, actors: Vec<u32>, fps: f32) {
        let root = Some(self.recordings_root());
        self.engine.send(Command::StartRecording(RecordRequest { name, actors, fps, tracks: 0, root }));
    }

    pub fn stop_recording(&mut self) -> Option<SessionResult> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.engine.send(Command::StopRecording(Some(tx)));
        let res = rx.recv_timeout(Duration::from_secs(30)).ok();
        self.last_recording = res.clone();
        res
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
        let player = Player::start(tracks, opts)?;
        self.engine.send(Command::SetPlaybackActive(true));
        self.player = Some(player);
        Ok(())
    }

    pub fn player(&self) -> Option<&Player> {
        self.player.as_ref()
    }

    pub fn player_cmd(&self, cmd: PlayerCmd) {
        if let Some(p) = &self.player {
            p.send(cmd);
        }
    }

    pub fn stop_playback(&mut self) {
        if self.player.take().is_some() {
            self.engine.send(Command::SetPlaybackActive(false));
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
}
