//! The engine thread: routes source frames to actors, applies per-actor processing and
//! sends VMC. It owns the output socket and every buffer, so nothing on the hot path
//! takes a lock or allocates in steady state.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, select, unbounded};
use glam::{Quat, Vec3};
use parking_lot::RwLock;

use orvit_osc::MessageWriter;
use orvit_vmc::arkit::{self, ARKIT_52, ARKIT_COUNT};
use orvit_vmc::{BONE_COUNT, HumanBone, Packer, Side, UdpSender};

use crate::config::{Actor, Scene, Settings};
use crate::fingers::{FingerModel, amplify_sliders, hand_bone};
use crate::frame::{
    Backend, BodyPose, Discovered, DiscoveredKind, FaceFrame, HandInput, HandPose, LinkState, PropSample, PropSourceId,
    SourceEvent, SubjectId,
};
use crate::math::{self, Transform};
use crate::recording::orv::{OrvHeader, TRACK_BODY, TRACK_FACE, TRACK_FINGERS, TRACK_PROPS, TrackInfo};
use crate::recording::session::{SessionResult, WriterMsg, WriterThread, iso_now, unique_take_folder};
use crate::telemetry::{
    ActorTelemetry, GloveTelemetry, PropTelemetry, Rate, RecordingTelemetry, SourceStatus, Telemetry,
};

/// Host name → resolved address, computed by the caller so DNS never blocks the engine.
pub type HostTable = HashMap<String, Option<IpAddr>>;

pub enum Command {
    Configure {
        settings: Arc<Settings>,
        scene: Arc<Scene>,
        hosts: HostTable,
    },
    /// User-facing output switch.
    SetPaused(bool),
    /// Where a playing take sends to (`None` = nothing plays). Actors with an output in
    /// that list stop sending live data so the two don't fight; the rest stay live.
    SetPlayback(Option<Vec<SocketAddr>>),
    StartRecording(RecordRequest),
    StopRecording(Option<Sender<SessionResult>>),
    Shutdown,
    #[cfg(test)]
    Panic,
}

#[derive(Debug, Clone)]
pub struct RecordRequest {
    pub name: String,
    /// Empty = every enabled actor.
    pub actors: Vec<u32>,
    pub fps: f32,
    pub tracks: u8,
    /// Folder to create the take in; `None` = [`EnginePaths::recordings_dir`].
    pub root: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct EnginePaths {
    pub models_dir: PathBuf,
    pub recordings_dir: PathBuf,
}

pub struct EngineHandle {
    events: Sender<SourceEvent>,
    commands: Sender<Command>,
    telemetry: Arc<RwLock<Telemetry>>,
    join: Option<JoinHandle<()>>,
}

impl EngineHandle {
    pub fn spawn(paths: EnginePaths) -> std::io::Result<Self> {
        // Bounded so a stalled engine applies back-pressure instead of growing without
        // limit; sources drop frames when full (see `try_send` in the sources).
        let (events, ev_rx) = bounded::<SourceEvent>(4096);
        let (commands, cmd_rx) = unbounded::<Command>();
        let telemetry = Arc::new(RwLock::new(Telemetry::default()));
        let sender = UdpSender::bind(None)?;
        let tel = telemetry.clone();
        let join = std::thread::Builder::new().name("orvit-engine".into()).spawn(move || {
            let mut e = Engine::new(paths, sender, tel);
            e.run(ev_rx, cmd_rx);
        })?;
        Ok(Self { events, commands, telemetry, join: Some(join) })
    }

    pub fn events(&self) -> Sender<SourceEvent> {
        self.events.clone()
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.commands.send(cmd);
    }

    pub fn telemetry(&self) -> Arc<RwLock<Telemetry>> {
        self.telemetry.clone()
    }

    pub fn shutdown(mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[derive(Default)]
struct HandState {
    pose: Option<HandPose>,
    mask: u16,
    at: Option<Instant>,
    rate: Rate,
}

struct ActorRt {
    cfg: Actor,
    targets: Vec<SocketAddr>,
    model: Option<Arc<FingerModel>>,
    /// Latest values as sent (after mirroring); feeds recording and the UI.
    body: Option<BodyPose>,
    body_at: Option<Instant>,
    body_rate: Rate,
    body_pace: Pace,
    /// Indexed by output side (0 = left, 1 = right).
    hands: [HandState; 2],
    face: Option<FaceFrame>,
    face_at: Option<Instant>,
    face_rate: Rate,
    face_pace: Pace,
    frames_sent: u64,
    last_vrchat: Option<Instant>,
    /// A take is playing to one of `targets`.
    on_playback: bool,
}

impl ActorRt {
    fn new(cfg: Actor) -> Self {
        Self {
            cfg,
            on_playback: false,
            targets: Vec::new(),
            model: None,
            body: None,
            body_at: None,
            body_rate: Rate::default(),
            body_pace: Pace::default(),
            hands: Default::default(),
            face: None,
            face_at: None,
            face_rate: Rate::default(),
            face_pace: Pace::default(),
            frames_sent: 0,
            last_vrchat: None,
        }
    }

    /// Hand data younger than this suppresses finger bones from the body source.
    fn glove_active(&self, side: usize, now: Instant) -> bool {
        self.hands[side].at.is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
    }
}

struct PropRt {
    name: String,
    last: Option<(PropSample, Instant)>,
    rate: Rate,
}

#[derive(Default)]
struct GloveRt {
    name: String,
    battery: Option<f32>,
    staged: bool,
    rate: Rate,
}

enum SlotState {
    Pending { since: Instant },
    Active { bones: Vec<HumanBone>, fingers: Vec<HumanBone>, face: bool, props: bool },
    Skipped,
}

struct RecSlot {
    actor_id: u32,
    state: SlotState,
    /// Last value per humanoid bone, so a bone that drops out repeats its last pose.
    cache: [Transform; BONE_COUNT],
}

struct RecordingRt {
    writer: WriterThread,
    name: String,
    started: Instant,
    next_tick: Instant,
    interval: Duration,
    fps: f32,
    tracks: u8,
    slots: Vec<RecSlot>,
    frames: u64,
    folder: PathBuf,
    error: Option<String>,
    body: Vec<f32>,
    fingers: Vec<f32>,
    face: Vec<f32>,
    props: Vec<f32>,
}

struct Engine {
    paths: EnginePaths,
    settings: Arc<Settings>,
    scene: Arc<Scene>,
    hosts: HostTable,
    sender: UdpSender,
    packer: Packer,
    actors: Vec<ActorRt>,
    body_routes: HashMap<SubjectId, Vec<usize>>,
    face_routes: HashMap<u32, Vec<usize>>,
    glove_routes: HashMap<(u32, Side), Vec<usize>>,
    prop_routes: HashMap<PropSourceId, Vec<usize>>,
    props: Vec<PropRt>,
    prop_targets: Vec<SocketAddr>,
    vrchat_target: Option<SocketAddr>,
    models: HashMap<String, Option<Arc<FingerModel>>>,
    discovered: BTreeMap<crate::telemetry::DiscoveredKindKey, Vec<Discovered>>,
    sources: BTreeMap<&'static str, SourceStatus>,
    gloves: BTreeMap<(u32, u8), GloveRt>,
    subject_rates: HashMap<SubjectId, Rate>,
    face_rates: HashMap<u32, Rate>,
    paused: bool,
    playback: Option<Vec<SocketAddr>>,
    /// The take also sends to a prop output.
    props_on_playback: bool,
    rec: Option<RecordingRt>,
    /// Takes being saved after their recording stopped.
    saving: Vec<JoinHandle<()>>,
    /// Panics caught in [`Engine::run`].
    faults: u64,
    start: Instant,
    telemetry: Arc<RwLock<Telemetry>>,
    last_publish: Instant,
}

const TELEMETRY_INTERVAL: Duration = Duration::from_millis(100);

impl Engine {
    fn new(paths: EnginePaths, sender: UdpSender, telemetry: Arc<RwLock<Telemetry>>) -> Self {
        let settings = Arc::new(Settings::default());
        Self {
            paths,
            packer: Packer::new(settings.output.max_datagram),
            settings,
            scene: Arc::new(Scene::default()),
            hosts: HostTable::new(),
            sender,
            actors: Vec::new(),
            body_routes: HashMap::new(),
            face_routes: HashMap::new(),
            glove_routes: HashMap::new(),
            prop_routes: HashMap::new(),
            props: Vec::new(),
            prop_targets: Vec::new(),
            vrchat_target: None,
            models: HashMap::new(),
            discovered: BTreeMap::new(),
            sources: BTreeMap::new(),
            gloves: BTreeMap::new(),
            subject_rates: HashMap::new(),
            face_rates: HashMap::new(),
            paused: false,
            playback: None,
            props_on_playback: false,
            rec: None,
            saving: Vec::new(),
            faults: 0,
            start: Instant::now(),
            telemetry,
            last_publish: Instant::now(),
        }
    }

    fn run(&mut self, events: Receiver<SourceEvent>, commands: Receiver<Command>) {
        loop {
            // a panic would end the thread and every output with it; drop the one event
            let step = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.step(&events, &commands)));
            match step {
                Ok(true) => {}
                Ok(false) => break,
                Err(p) => {
                    self.faults += 1;
                    if self.faults == 1 || self.faults % 1000 == 0 {
                        let msg = p
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_else(|| "panic".into());
                        tracing::error!("엔진 내부 오류가 났지만 계속 실행해요 ({}번째): {msg}", self.faults);
                    }
                }
            }
        }
        self.stop_recording(None);
        // a take still being compressed would be cut off at process exit
        for h in self.saving.drain(..) {
            let _ = h.join();
        }
    }

    /// One turn of the loop. `false` = stop.
    fn step(&mut self, events: &Receiver<SourceEvent>, commands: &Receiver<Command>) -> bool {
        let now = Instant::now();
        let mut deadline = self.last_publish + TELEMETRY_INTERVAL;
        if let Some(r) = &self.rec {
            deadline = deadline.min(r.next_tick);
        }
        let timeout = deadline.saturating_duration_since(now);
        select! {
            recv(events) -> ev => match ev {
                Ok(ev) => self.on_event(ev),
                Err(_) => return false,
            },
            recv(commands) -> cmd => match cmd {
                Ok(Command::Shutdown) | Err(_) => return false,
                Ok(cmd) => self.on_command(cmd),
            },
            default(timeout) => {}
        }
        let now = Instant::now();
        if self.rec.as_ref().is_some_and(|r| now >= r.next_tick) {
            self.record_tick(now);
        }
        if now >= self.last_publish + TELEMETRY_INTERVAL {
            self.last_publish = now;
            self.publish(now);
        }
        true
    }

    // -----------------------------------------------------------------------------------
    // Configuration
    // -----------------------------------------------------------------------------------

    fn target(&self, host: Option<&str>, port: u16) -> Option<SocketAddr> {
        if port == 0 {
            return None;
        }
        let host = host.filter(|h| !h.trim().is_empty()).unwrap_or(&self.settings.output.target_host);
        if let Ok(ip) = host.trim().parse::<IpAddr>() {
            return Some(SocketAddr::new(ip, port));
        }
        if host.trim().is_empty() || host.trim().eq_ignore_ascii_case("localhost") {
            return Some(SocketAddr::from(([127, 0, 0, 1], port)));
        }
        match self.hosts.get(host.trim()) {
            Some(Some(ip)) => Some(SocketAddr::new(*ip, port)),
            _ => None,
        }
    }

    fn load_model(&mut self, file: &str) -> Option<Arc<FingerModel>> {
        let file = if file.is_empty() { self.settings.fingers.default_model.clone() } else { file.to_string() };
        if file.is_empty() {
            return None;
        }
        if let Some(m) = self.models.get(&file) {
            return m.clone();
        }
        let path = self.paths.models_dir.join(&file);
        let m = match FingerModel::load(&path) {
            Ok(m) => Some(Arc::new(m)),
            Err(e) => {
                tracing::warn!("손가락 모델 {}을(를) 읽지 못했어요: {e}", path.display());
                None
            }
        };
        self.models.insert(file, m.clone());
        m
    }

    fn configure(&mut self, settings: Arc<Settings>, scene: Arc<Scene>, hosts: HostTable) {
        let models_changed = settings.fingers.default_model != self.settings.fingers.default_model;
        self.settings = settings;
        self.scene = scene;
        self.hosts = hosts;
        if models_changed {
            self.models.clear();
        }
        if self.packer.max_datagram() != self.settings.output.max_datagram {
            self.packer = Packer::new(self.settings.output.max_datagram);
        }

        // Keep runtime state of actors that still exist.
        let mut old: HashMap<u32, ActorRt> = self.actors.drain(..).map(|a| (a.cfg.id, a)).collect();
        let scene = self.scene.clone();
        let mut actors = Vec::with_capacity(scene.actors.len());
        for cfg in &scene.actors {
            let mut rt = old.remove(&cfg.id).unwrap_or_else(|| ActorRt::new(cfg.clone()));
            rt.cfg = cfg.clone();
            let mut targets = Vec::new();
            for o in &cfg.outputs {
                match self.target(o.host.as_deref(), o.port) {
                    Some(t) if !targets.contains(&t) => targets.push(t),
                    Some(_) => {}
                    None => {
                        tracing::warn!(actor = cfg.id, host = ?o.host, port = o.port, "출력 대상 주소를 찾지 못했어요")
                    }
                }
            }
            rt.targets = targets;
            rt.model = self.load_model(&cfg.finger_model);
            actors.push(rt);
        }
        self.actors = actors;

        // Props.
        let mut old_props: HashMap<String, PropRt> = self.props.drain(..).map(|p| (p.name.clone(), p)).collect();
        self.prop_routes.clear();
        let props_cfg = self.settings.props.clone();
        for p in props_cfg.props.iter().filter(|p| props_cfg.enabled && p.enabled) {
            let idx = self.props.len();
            self.props.push(old_props.remove(&p.name).unwrap_or(PropRt {
                name: p.name.clone(),
                last: None,
                rate: Rate::default(),
            }));
            if let Some(src) = p.source {
                self.prop_routes.entry(src).or_default().push(idx);
            }
        }
        self.prop_targets = props_cfg.outputs.iter().filter_map(|o| self.target(o.host.as_deref(), o.port)).collect();
        self.prop_targets.dedup();

        let vr = &self.settings.vrchat;
        self.vrchat_target = if vr.enabled { self.target(Some(&vr.host), vr.port) } else { None };

        self.rebuild_routes();
        self.mark_playback();
        if let Some(rec) = &mut self.rec {
            // Actors removed mid-recording stop receiving frames; others keep going.
            rec.slots.retain(|s| scene.actor(s.actor_id).is_some());
        }
    }

    fn mark_playback(&mut self) {
        let busy = self.playback.as_deref().unwrap_or_default();
        let hit = |targets: &[SocketAddr]| targets.iter().any(|t| busy.contains(t));
        for a in &mut self.actors {
            a.on_playback = hit(&a.targets);
        }
        self.props_on_playback = hit(&self.prop_targets);
    }

    fn rebuild_routes(&mut self) {
        self.body_routes.clear();
        self.face_routes.clear();
        self.glove_routes.clear();
        for (i, a) in self.actors.iter().enumerate() {
            let c = &a.cfg;
            if let Some(b) = &c.body {
                let id = self.resolve_subject(b.backend, b.id, &b.name);
                self.body_routes.entry(SubjectId { backend: b.backend, id }).or_default().push(i);
            }
            if let Some(f) = c.face {
                self.face_routes.entry(f).or_default().push(i);
            }
            if let Some(g) = c.glove_left() {
                self.glove_routes.entry((g, Side::Left)).or_default().push(i);
            }
            if let Some(g) = c.glove_right() {
                self.glove_routes.entry((g, Side::Right)).or_default().push(i);
            }
        }
    }

    /// Prefers the subject currently streaming under the saved name.
    fn resolve_subject(&self, backend: Backend, id: u32, name: &str) -> u32 {
        if name.is_empty() {
            return id;
        }
        self.discovered
            .get(&DiscoveredKind::Subjects(backend).into())
            .and_then(|list| list.iter().find(|d| d.name == name))
            .map(|d| d.id)
            .unwrap_or(id)
    }

    fn on_command(&mut self, cmd: Command) {
        match cmd {
            Command::Configure { settings, scene, hosts } => self.configure(settings, scene, hosts),
            Command::SetPaused(p) => self.paused = p,
            Command::SetPlayback(p) => {
                self.playback = p;
                self.mark_playback();
            }
            Command::StartRecording(req) => self.start_recording(req),
            Command::StopRecording(reply) => self.stop_recording(reply),
            Command::Shutdown => {}
            #[cfg(test)]
            Command::Panic => panic!("test panic"),
        }
    }

    // -----------------------------------------------------------------------------------
    // Events
    // -----------------------------------------------------------------------------------

    fn live(&self) -> bool {
        !self.paused
    }

    fn on_event(&mut self, ev: SourceEvent) {
        match ev {
            SourceEvent::Body { subject, pose, at } => self.on_body(subject, &pose, at),
            SourceEvent::Face { device, frame, at } => self.on_face(device, &frame, at),
            SourceEvent::Hand { performer, side, input, at } => self.on_hand(performer, side, input, at),
            SourceEvent::Prop { source, sample, at } => self.on_prop(source, sample, at),
            SourceEvent::Status { source, state, detail } => {
                let changed = self.sources.get(source).is_none_or(|s| s.state != state || s.detail != detail);
                if changed {
                    match &state {
                        LinkState::Error(e) => tracing::warn!(source, "{e} {detail}"),
                        s => {
                            let s = match s {
                                LinkState::Stopped => "멈춤",
                                LinkState::Connecting => "연결 중",
                                LinkState::Connected => "연결됨",
                                LinkState::Retrying => "다시 시도 중",
                                LinkState::Error(_) => "오류",
                            };
                            tracing::info!(source, "{s} {detail}")
                        }
                    }
                    let since = Instant::now();
                    self.sources.insert(source, SourceStatus { state, detail, since });
                }
            }
            SourceEvent::Discovered { kind, items, .. } => {
                let key = kind.into();
                if self.discovered.get(&key) != Some(&items) {
                    self.discovered.insert(key, items);
                    if matches!(kind, DiscoveredKind::Subjects(_)) {
                        self.rebuild_routes();
                    }
                }
            }
            SourceEvent::GloveInfo { performer, side, name, battery, staged } => {
                let g = self.gloves.entry((performer, side as u8)).or_default();
                g.name = name;
                if battery.is_some() {
                    g.battery = battery;
                }
                g.staged = staged;
            }
        }
    }

    fn on_body(&mut self, subject: SubjectId, pose: &BodyPose, at: Instant) {
        self.subject_rates.entry(subject).or_default().tick(at);
        let Some(routes) = self.body_routes.get(&subject) else { return };
        let mirror = self.settings.output.mirror;
        let send_status = self.settings.output.send_status;
        let send_root = self.settings.output.send_root;
        let min_gap = rate_gap(self.settings.output.max_body_rate);
        let live = self.live();
        let elapsed = at.duration_since(self.start).as_secs_f32();
        let routes = routes.clone();

        for i in routes {
            let a = &mut self.actors[i];
            if !a.cfg.enabled {
                continue;
            }
            let mut out = if mirror { mirror_pose(pose) } else { *pose };
            // a NaN reaching Unity or Warudo breaks the avatar
            out.sanitize();
            // Glove fingers win over whatever the body system thinks the fingers do.
            for (side, range) in [(0usize, 24..=38u8), (1, 39..=53)] {
                if a.glove_active(side, at) {
                    for b in range {
                        if let Some(bone) = HumanBone::from_index(b as usize) {
                            out.mask.remove(bone);
                        }
                    }
                }
            }
            a.body_rate.tick(at);
            a.body = Some(out);
            a.body_at = Some(at);

            if !live || a.on_playback || a.targets.is_empty() {
                continue;
            }
            if !a.body_pace.admit(at, min_gap) {
                continue;
            }
            a.frames_sent += 1;

            let targets = &a.targets;
            let sender = &mut self.sender;
            let mut sink = |d: &[u8]| sender.send(d, targets);
            let p = &mut self.packer;
            p.begin();
            if send_status {
                p.ok(true, &mut sink);
                p.time(elapsed, &mut sink);
            }
            if send_root {
                p.root(Vec3::ZERO, Quat::IDENTITY, &mut sink);
            }
            for b in out.mask.topological() {
                let t = out.bones[b.index()];
                p.bone(b.name(), t.pos, t.rot, &mut sink);
            }
            p.flush(&mut sink);
        }
        self.send_vrchat(at);
    }

    fn on_hand(&mut self, performer: u32, side: Side, input: HandInput, at: Instant) {
        self.gloves.entry((performer, side as u8)).or_default().rate.tick(at);
        let Some(routes) = self.glove_routes.get(&(performer, side)).cloned() else { return };
        let mirror = self.settings.output.mirror;
        let live = self.live();
        for i in routes {
            let a = &mut self.actors[i];
            if !a.cfg.enabled {
                continue;
            }
            let (finger_k, thumb_k) = (a.cfg.finger_amplify, a.cfg.thumb_amp());
            let mut pose = HandPose::default();
            let mask = match &input {
                HandInput::Sliders(s) => {
                    let Some(model) = &a.model else { continue };
                    let s = amplify_sliders(s, finger_k, thumb_k);
                    model.evaluate(side, &s, &mut pose)
                }
                HandInput::Pose(p) => {
                    pose = **p;
                    for (slot, t) in pose.bones.iter_mut().enumerate() {
                        let k = if slot < 3 { thumb_k } else { finger_k };
                        t.rot = math::amplify(t.rot, k);
                    }
                    0x7fff
                }
            };
            let out_side = if mirror { opposite(side) } else { side };
            if mirror {
                for t in &mut pose.bones {
                    *t = math::mirror(*t);
                }
            }
            let mask = (0..15).fold(mask, |m, slot| if pose.bones[slot].is_finite() { m } else { m & !(1 << slot) });
            let hs = &mut a.hands[side_index(out_side)];
            hs.pose = Some(pose);
            hs.mask = mask;
            hs.at = Some(at);
            hs.rate.tick(at);

            if !live || a.on_playback || a.targets.is_empty() || mask == 0 {
                continue;
            }
            let targets = &a.targets;
            let sender = &mut self.sender;
            let mut sink = |d: &[u8]| sender.send(d, targets);
            let p = &mut self.packer;
            p.begin();
            for slot in 0..15 {
                if mask & (1 << slot) != 0 {
                    let t = pose.bones[slot];
                    p.bone(hand_bone(out_side, slot).name(), t.pos, t.rot, &mut sink);
                }
            }
            p.flush(&mut sink);
        }
    }

    fn on_face(&mut self, device: u32, frame: &FaceFrame, at: Instant) {
        self.face_rates.entry(device).or_default().tick(at);
        let Some(routes) = self.face_routes.get(&device).cloned() else { return };
        let mirror = self.settings.output.mirror;
        let min_gap = rate_gap(self.settings.output.max_face_rate);
        let live = self.live();
        for i in routes {
            let a = &mut self.actors[i];
            if !a.cfg.enabled {
                continue;
            }
            let amp = a.cfg.face_amplify;
            let mut out = FaceFrame { values: [0.0; ARKIT_COUNT], head: frame.head };
            for s in 0..ARKIT_COUNT {
                let v = frame.values[s] * amp;
                let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
                let dst = if mirror { arkit::mirrored_index(s) } else { s };
                out.values[dst] = v;
            }
            a.face = Some(out);
            a.face_at = Some(at);
            a.face_rate.tick(at);

            if !live || a.on_playback || a.targets.is_empty() {
                continue;
            }
            if !a.face_pace.admit(at, min_gap) {
                continue;
            }
            let targets = &a.targets;
            let sender = &mut self.sender;
            let mut sink = |d: &[u8]| sender.send(d, targets);
            let p = &mut self.packer;
            p.begin();
            for (s, name) in ARKIT_52.iter().enumerate() {
                p.blend(name, out.values[s], &mut sink);
            }
            p.blend_apply(&mut sink);
            p.flush(&mut sink);
        }
    }

    fn on_prop(&mut self, source: PropSourceId, sample: PropSample, at: Instant) {
        let Some(routes) = self.prop_routes.get(&source).cloned() else { return };
        let mirror = self.settings.output.mirror;
        let live = self.live() && !self.props_on_playback;
        for i in routes {
            let mut t = Transform::new(sample.pos, sample.rot);
            if mirror {
                t = math::mirror(t);
            }
            let prop = &mut self.props[i];
            prop.rate.tick(at);
            if !t.is_finite() {
                continue;
            }
            prop.last = Some((PropSample { pos: t.pos, rot: t.rot, tracked: sample.tracked }, at));
            if !live || !sample.tracked || self.prop_targets.is_empty() {
                continue;
            }
            let targets = &self.prop_targets;
            let sender = &mut self.sender;
            let mut sink = |d: &[u8]| sender.send(d, targets);
            self.packer.begin();
            self.packer.tracker(&prop.name, t.pos, t.rot, &mut sink);
            self.packer.flush(&mut sink);
        }
    }

    /// VRChat OSC trackers from one actor's world-space pose.
    fn send_vrchat(&mut self, now: Instant) {
        let Some(target) = self.vrchat_target else { return };
        let Some(actor_id) = self.settings.vrchat.actor else { return };
        if !self.live() {
            return;
        }
        let Some(a) = self.actors.iter_mut().find(|a| a.cfg.id == actor_id && !a.on_playback) else { return };
        if a.last_vrchat.is_some_and(|t| now.duration_since(t) < Duration::from_micros(16_000)) {
            return;
        }
        let Some(pose) = a.body else { return };
        a.last_vrchat = Some(now);
        let world = pose.world();
        let get = |bones: &[HumanBone]| bones.iter().find_map(|b| world[b.index()]);
        use HumanBone::*;
        let slots: [(&str, &[HumanBone]); 9] = [
            ("1", &[Hips]),
            ("2", &[Chest, UpperChest, Spine]),
            ("3", &[LeftFoot]),
            ("4", &[RightFoot]),
            ("5", &[LeftLowerLeg]),
            ("6", &[RightLowerLeg]),
            ("7", &[LeftLowerArm]),
            ("8", &[RightLowerArm]),
            ("head", &[Head]),
        ];
        let targets = [target];
        let sender = &mut self.sender;
        let mut sink = |d: &[u8]| sender.send(d, &targets);
        let p = &mut self.packer;
        p.begin();
        let mut addr = String::with_capacity(40);
        for (slot, bones) in slots {
            let Some(t) = get(bones) else { continue };
            let e = math::unity_euler_deg(t.rot);
            addr.clear();
            addr.push_str("/tracking/trackers/");
            addr.push_str(slot);
            addr.push_str("/position");
            p.raw_message(
                |w| MessageWriter::new(w, &addr, "fff").floats(&[t.pos.x, t.pos.y, t.pos.z]).finish(),
                &mut sink,
            );
            addr.truncate(addr.len() - "position".len());
            addr.push_str("rotation");
            p.raw_message(|w| MessageWriter::new(w, &addr, "fff").floats(&[e.x, e.y, e.z]).finish(), &mut sink);
        }
        p.flush(&mut sink);
    }

    // -----------------------------------------------------------------------------------
    // Recording
    // -----------------------------------------------------------------------------------

    fn start_recording(&mut self, req: RecordRequest) {
        if self.rec.is_some() {
            tracing::warn!("이미 녹화 중이에요");
            return;
        }
        let root = req.root.clone().unwrap_or_else(|| self.paths.recordings_dir.clone());
        let name = if req.name.trim().is_empty() {
            format!("{}_{}", self.scene.name, crate::recording::session::stamp_now())
        } else {
            req.name.clone()
        };
        let folder = unique_take_folder(&root, &name);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            tracing::error!("녹화 폴더 {}을(를) 만들지 못했어요: {e}", folder.display());
            return;
        }
        let ids: Vec<u32> = if req.actors.is_empty() {
            self.actors.iter().filter(|a| a.cfg.enabled).map(|a| a.cfg.id).collect()
        } else {
            req.actors.clone()
        };
        let now = Instant::now();
        let fps = if req.fps > 0.0 { req.fps.clamp(1.0, 240.0) } else { 60.0 };
        let interval = Duration::from_secs_f64(1.0 / fps as f64);
        let writer = WriterThread::spawn(folder.clone(), self.scene.name.clone());
        tracing::info!("녹화를 시작했어요: '{}' -> {} (액터 {}명, {fps} fps)", name, folder.display(), ids.len());
        self.rec = Some(RecordingRt {
            writer,
            name,
            started: now,
            next_tick: now,
            interval,
            fps,
            tracks: if req.tracks == 0 { 0x0f } else { req.tracks },
            slots: ids
                .into_iter()
                .map(|actor_id| RecSlot {
                    actor_id,
                    state: SlotState::Pending { since: now },
                    cache: [Transform::IDENTITY; BONE_COUNT],
                })
                .collect(),
            frames: 0,
            folder,
            error: None,
            body: Vec::new(),
            fingers: Vec::new(),
            face: Vec::new(),
            props: Vec::new(),
        });
    }

    /// Ends the recording. Writing the index and compressing the take can take many
    /// seconds for a long one, so that happens on its own thread while output goes on;
    /// `reply` gets the result when the files are done. Nothing is sent to `reply` when
    /// no recording is running.
    fn stop_recording(&mut self, reply: Option<Sender<SessionResult>>) {
        let Some(rec) = self.rec.take() else { return };
        let duration = rec.started.elapsed().as_secs_f64() * 1000.0;
        let (writer, name) = (rec.writer, rec.name);
        tracing::info!("녹화 '{name}'을(를) 멈췄어요. 파일을 저장하는 중이에요");
        let save = move || {
            let _ = writer.tx.send(WriterMsg::Finish { duration_ms: duration });
            let res = writer.join();
            tracing::info!("녹화 '{name}'을(를) 저장했어요: 파일 {}개, {}", res.files.len(), res.folder.display());
            if let Some(tx) = reply {
                let _ = tx.send(res);
            }
        };
        self.saving.retain(|h| !h.is_finished());
        match std::thread::Builder::new().name("orvit-rec-save".into()).spawn(save) {
            Ok(h) => self.saving.push(h),
            // The writer still finishes the files by itself once its channel closes.
            Err(e) => tracing::error!("녹화 저장 스레드를 시작하지 못했어요: {e}"),
        }
    }

    fn record_tick(&mut self, now: Instant) {
        let Some(mut rec) = self.rec.take() else { return };
        // Fixed cadence; if the engine fell behind, skip the missed slots.
        rec.next_tick += rec.interval;
        if rec.next_tick < now {
            rec.next_tick = now + rec.interval;
        }
        let t_ms = now.duration_since(rec.started).as_secs_f64() * 1000.0;
        let fresh = Duration::from_secs(1);

        for (slot_idx, slot) in rec.slots.iter_mut().enumerate() {
            let Some(a) = self.actors.iter().find(|a| a.cfg.id == slot.actor_id) else { continue };
            let has_body = a.body.is_some();
            let has_hands = a.hands.iter().any(|h| h.pose.is_some());
            let has_face = a.face.is_some();

            if let SlotState::Pending { since } = slot.state {
                let wants_body = rec.tracks & TRACK_BODY != 0 && a.cfg.body.is_some();
                let wants_face = rec.tracks & TRACK_FACE != 0 && a.cfg.face.is_some();
                let wants_hands =
                    rec.tracks & TRACK_FINGERS != 0 && (a.cfg.glove_left().is_some() || a.cfg.glove_right().is_some());
                let ready = (!wants_body || has_body) && (!wants_face || has_face) && (!wants_hands || has_hands);
                if !ready && now.duration_since(since) < fresh {
                    continue;
                }
                let bones: Vec<HumanBone> = if rec.tracks & TRACK_BODY != 0 {
                    a.body.map(|b| b.mask.topological().collect()).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let fingers: Vec<HumanBone> = if rec.tracks & TRACK_FINGERS != 0 && has_hands {
                    [Side::Left, Side::Right]
                        .into_iter()
                        .flat_map(|s| (0..15).map(move |i| hand_bone(s, i)))
                        .filter(|b| !bones.contains(b))
                        .collect()
                } else {
                    Vec::new()
                };
                let face = rec.tracks & TRACK_FACE != 0 && has_face;
                // Props belong to the stage, not an actor: record them once, in the first
                // actor's take, so multitrack playback doesn't send them once per track.
                let props = rec.tracks & TRACK_PROPS != 0 && !self.props.is_empty() && slot_idx == 0;
                if bones.is_empty() && fingers.is_empty() && !face && !props {
                    slot.state = SlotState::Skipped;
                    tracing::warn!(actor = a.cfg.id, "이 액터는 녹화할 데이터가 없어요");
                    continue;
                }
                let header = OrvHeader {
                    version: 1,
                    fps: rec.fps as f64,
                    tracks: TrackInfo {
                        bone_names: bones.iter().map(|b| b.name().to_string()).collect(),
                        blendshape_names: if face { ARKIT_52.iter().map(|s| s.to_string()).collect() } else { vec![] },
                        finger_bone_names: fingers.iter().map(|b| b.name().to_string()).collect(),
                        prop_names: if props { self.props.iter().map(|p| p.name.clone()).collect() } else { vec![] },
                    },
                    total_frames: 0,
                    duration_ms: 0.0,
                    performer_id: a.cfg.id as i64,
                    performer_name: Some(a.cfg.name.clone()),
                    recorded_at: iso_now(),
                    meta: None,
                    frame_index_offset: None,
                    data_end_offset: None,
                };
                let file = format!("{}_{}.orv", crate::config::sanitize_file_stem(&a.cfg.name), a.cfg.id);
                let _ = rec.writer.tx.send(WriterMsg::Open {
                    slot: slot_idx,
                    path: rec.folder.join(file),
                    header: Box::new(header),
                    port: a.cfg.main_port(),
                });
                slot.state = SlotState::Active { bones, fingers, face, props };
            }

            let SlotState::Active { bones, fingers, face, props } = &slot.state else { continue };
            let mut mask = 0u8;
            rec.body.clear();
            rec.fingers.clear();
            rec.face.clear();
            rec.props.clear();

            if !bones.is_empty()
                && let Some(pose) = &a.body
            {
                for b in pose.mask.iter() {
                    slot.cache[b.index()] = pose.bones[b.index()];
                }
            }
            for (side, h) in a.hands.iter().enumerate() {
                if let Some(p) = &h.pose {
                    let s = if side == 0 { Side::Left } else { Side::Right };
                    for i in 0..15 {
                        if h.mask & (1 << i) != 0 {
                            slot.cache[hand_bone(s, i).index()] = p.bones[i];
                        }
                    }
                }
            }
            if !bones.is_empty() && a.body.is_some() {
                mask |= TRACK_BODY;
                for b in bones {
                    push7(&mut rec.body, slot.cache[b.index()]);
                }
            }
            if !fingers.is_empty() && has_hands {
                mask |= TRACK_FINGERS;
                for b in fingers {
                    push7(&mut rec.fingers, slot.cache[b.index()]);
                }
            }
            if *face && let Some(f) = &a.face {
                mask |= TRACK_FACE;
                rec.face.extend_from_slice(&f.values);
            }
            if *props {
                mask |= TRACK_PROPS;
                for p in &self.props {
                    let t = p.last.map(|(s, _)| Transform::new(s.pos, s.rot)).unwrap_or_default();
                    push7(&mut rec.props, t);
                }
            }
            if mask == 0 {
                continue;
            }
            let msg = WriterMsg::Frame {
                slot: slot_idx,
                t_ms,
                mask,
                body: rec.body.clone(),
                face: rec.face.clone(),
                fingers: rec.fingers.clone(),
                props: rec.props.clone(),
            };
            if rec.writer.tx.try_send(msg).is_err() && rec.error.is_none() {
                rec.error = Some("디스크가 느려서 프레임을 버렸어요".into());
                tracing::warn!("녹화 저장 대기열이 가득 차서 프레임을 버렸어요");
            }
            rec.frames += 1;
        }
        self.rec = Some(rec);
    }

    // -----------------------------------------------------------------------------------
    // Telemetry
    // -----------------------------------------------------------------------------------

    fn publish(&mut self, now: Instant) {
        let age = |t: Option<Instant>| t.map(|t| now.duration_since(t).as_millis() as u64);
        let actors = self
            .actors
            .iter()
            .map(|a| ActorTelemetry {
                id: a.cfg.id,
                name: a.cfg.name.clone(),
                enabled: a.cfg.enabled,
                body_hz: a.body_rate.hz(now),
                face_hz: a.face_rate.hz(now),
                hand_hz: [a.hands[0].rate.hz(now), a.hands[1].rate.hz(now)],
                body_age_ms: age(a.body_at),
                face_age_ms: age(a.face_at),
                hand_age_ms: [age(a.hands[0].at), age(a.hands[1].at)],
                pose: a.body.map(|mut b| {
                    // Show glove fingers in the viewer too.
                    for (side, h) in a.hands.iter().enumerate() {
                        if let Some(p) = &h.pose {
                            let s = if side == 0 { Side::Left } else { Side::Right };
                            for i in 0..15 {
                                if h.mask & (1 << i) != 0 {
                                    b.set(hand_bone(s, i), p.bones[i]);
                                }
                            }
                        }
                    }
                    b
                }),
                face: a.face,
                targets: a.targets.iter().map(|t| t.to_string()).collect(),
                frames_sent: a.frames_sent,
                on_playback: a.on_playback,
            })
            .collect();
        let gloves = self
            .gloves
            .iter()
            .map(|(&(performer, side), g)| GloveTelemetry {
                performer,
                side: if side == Side::Right as u8 { Side::Right } else { Side::Left },
                name: g.name.clone(),
                battery: g.battery,
                staged: g.staged,
                hz: g.rate.hz(now),
            })
            .collect();
        let props = self
            .props
            .iter()
            .map(|p| PropTelemetry {
                name: p.name.clone(),
                tracked: p.last.is_some_and(|(s, t)| s.tracked && now.duration_since(t) < Duration::from_secs(1)),
                pos: p.last.map(|(s, _)| s.pos).unwrap_or(Vec3::ZERO),
                hz: p.rate.hz(now),
            })
            .collect();
        let recording = match &self.rec {
            Some(r) => RecordingTelemetry {
                active: true,
                take: r.name.clone(),
                elapsed_s: now.duration_since(r.started).as_secs_f32(),
                frames: r.frames,
                actors: r.slots.iter().map(|s| s.actor_id).collect(),
                last_error: r.error.clone().or_else(|| r.writer.error.lock().clone()),
            },
            None => RecordingTelemetry::default(),
        };
        let stats = self.sender.stats();
        let t = Telemetry {
            sources: self.sources.clone(),
            discovered: self.discovered.clone(),
            actors,
            gloves,
            props,
            datagrams: stats.datagrams,
            bytes: stats.bytes,
            send_errors: stats.errors,
            last_send_error: stats.last_error.clone(),
            output_paused: self.paused,
            playback_active: self.playback.is_some(),
            recording,
            face_hz: self.face_rates.iter().map(|(k, r)| (*k, r.hz(now))).collect(),
            subject_hz: self.subject_rates.iter().map(|(k, r)| ((k.backend, k.id), r.hz(now))).collect(),
            engine_faults: self.faults,
        };
        *self.telemetry.write() = t;
    }
}

fn push7(v: &mut Vec<f32>, t: Transform) {
    v.extend_from_slice(&[t.pos.x, t.pos.y, t.pos.z, t.rot.x, t.rot.y, t.rot.z, t.rot.w]);
}

/// Output rate cap. A frame may come up to one interval early as long as the average
/// stays under the cap: network jitter makes a 60 Hz phone deliver frames 12 ms and
/// 21 ms apart, and refusing the early ones cut a 60 Hz face down to about 45.
#[derive(Debug, Clone, Copy, Default)]
struct Pace {
    /// When the next frame is due if the stream ran exactly at the cap.
    due: Option<Instant>,
}

impl Pace {
    /// `gap`: interval at the cap, `None` = no cap.
    fn admit(&mut self, at: Instant, gap: Option<Duration>) -> bool {
        let Some(gap) = gap else { return true };
        let due = self.due.unwrap_or(at);
        if at + gap < due {
            return false;
        }
        self.due = Some(due.max(at) + gap);
        true
    }
}

fn rate_gap(hz: f32) -> Option<Duration> {
    // Allow 10 % slack so a source at exactly the cap isn't decimated by jitter.
    // from_secs_f32 panics on an interval too long to represent; treat that as no limit
    if hz > 0.0 { Duration::try_from_secs_f32(0.9 / hz).ok() } else { None }
}

fn opposite(s: Side) -> Side {
    match s {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
        Side::Center => Side::Center,
    }
}

fn side_index(s: Side) -> usize {
    if s == Side::Right { 1 } else { 0 }
}

/// Swaps left/right bones and reflects every local transform across the YZ plane.
pub fn mirror_pose(p: &BodyPose) -> BodyPose {
    let mut out = BodyPose::default();
    for b in p.mask.iter() {
        out.set(b.mirrored(), math::mirror(p.bones[b.index()]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BodySource, OutputTarget};
    use orvit_osc::for_each_message;
    use std::net::UdpSocket;

    fn listener() -> (UdpSocket, u16) {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let port = s.local_addr().unwrap().port();
        (s, port)
    }

    fn recv_addresses(s: &UdpSocket, until: &str) -> Vec<(String, Option<String>)> {
        let mut buf = [0u8; 2048];
        let mut out = Vec::new();
        while let Ok(n) = s.recv(&mut buf) {
            assert!(n <= 1400);
            let mut done = false;
            for_each_message(&buf[..n], |m| {
                let first = m.args().next().and_then(|a| a.ok()).and_then(|a| a.as_str().map(String::from));
                if m.address == until {
                    done = true;
                }
                out.push((m.address.to_string(), first));
            })
            .unwrap();
            if done {
                break;
            }
        }
        out
    }

    fn engine_with(scene: Scene, settings: Settings) -> (EngineHandle, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let e = EngineHandle::spawn(EnginePaths {
            models_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"),
            recordings_dir: dir.path().to_path_buf(),
        })
        .unwrap();
        e.send(Command::Configure { settings: Arc::new(settings), scene: Arc::new(scene), hosts: HostTable::new() });
        (e, dir)
    }

    fn test_pose() -> BodyPose {
        let mut p = BodyPose::default();
        p.set(HumanBone::Hips, Transform::new(Vec3::new(0.1, 1.0, 0.0), Quat::IDENTITY));
        p.set(HumanBone::Spine, Transform::new(Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY));
        p.set(HumanBone::LeftUpperArm, Transform::new(Vec3::new(0.1, 0.0, 0.0), Quat::from_rotation_z(0.3)));
        p
    }

    #[test]
    fn body_frames_reach_every_output_port() {
        let (a, pa) = listener();
        let (b, pb) = listener();
        let mut scene = Scene::default();
        scene.actors.push(Actor {
            id: 7,
            body: Some(BodySource { backend: Backend::ChingMu, id: 2, name: String::new() }),
            outputs: vec![OutputTarget::port(pa), OutputTarget::port(pb)],
            ..Default::default()
        });
        let (e, _dir) = engine_with(scene, Settings::default());
        let ev = e.events();
        ev.send(SourceEvent::Body {
            subject: SubjectId { backend: Backend::ChingMu, id: 2 },
            pose: Box::new(test_pose()),
            at: Instant::now(),
        })
        .unwrap();
        for s in [&a, &b] {
            let msgs = recv_addresses(s, "/VMC/Ext/Bone/Pos");
            assert_eq!(msgs[0].0, "/VMC/Ext/OK");
            assert_eq!(msgs[1].0, "/VMC/Ext/T");
            assert_eq!(msgs[2], ("/VMC/Ext/Bone/Pos".into(), Some("Hips".into())));
        }
        e.shutdown();
    }

    #[test]
    fn mirror_swaps_sides() {
        let (a, pa) = listener();
        let mut scene = Scene::default();
        scene.actors.push(Actor {
            id: 0,
            body: Some(BodySource { backend: Backend::OptiTrack, id: 1, name: String::new() }),
            outputs: vec![OutputTarget::port(pa)],
            ..Default::default()
        });
        let mut settings = Settings::default();
        settings.output.mirror = true;
        settings.output.send_status = false;
        let (e, _dir) = engine_with(scene, settings);
        e.events()
            .send(SourceEvent::Body {
                subject: SubjectId { backend: Backend::OptiTrack, id: 1 },
                pose: Box::new(test_pose()),
                at: Instant::now(),
            })
            .unwrap();
        let mut buf = [0u8; 2048];
        let n = a.recv(&mut buf).unwrap();
        let mut names = Vec::new();
        for_each_message(&buf[..n], |m| {
            let mut args = m.args();
            let name = args.next().unwrap().unwrap().as_str().unwrap().to_string();
            let px = args.next().unwrap().unwrap().as_f32().unwrap();
            names.push((name, px));
        })
        .unwrap();
        assert!(names.iter().any(|(n, _)| n == "RightUpperArm"));
        assert!(!names.iter().any(|(n, _)| n == "LeftUpperArm"));
        assert!((names[0].1 + 0.1).abs() < 1e-6, "hips x mirrored");
        e.shutdown();
    }

    #[test]
    fn face_frames_end_with_apply_and_respect_amplify() {
        let (a, pa) = listener();
        let mut scene = Scene::default();
        scene.actors.push(Actor {
            id: 1,
            face: Some(3),
            face_amplify: 2.0,
            outputs: vec![OutputTarget::port(pa)],
            ..Default::default()
        });
        let (e, _dir) = engine_with(scene, Settings::default());
        let mut f = FaceFrame::default();
        f.values[arkit::index_of("jawOpen").unwrap()] = 0.3;
        e.events().send(SourceEvent::Face { device: 3, frame: f, at: Instant::now() }).unwrap();
        let mut buf = [0u8; 2048];
        let mut vals = HashMap::new();
        let mut applied = false;
        while !applied {
            let n = a.recv(&mut buf).unwrap();
            for_each_message(&buf[..n], |m| {
                if m.address == "/VMC/Ext/Blend/Apply" {
                    applied = true;
                } else {
                    let mut it = m.args();
                    let k = it.next().unwrap().unwrap().as_str().unwrap().to_string();
                    let v = it.next().unwrap().unwrap().as_f32().unwrap();
                    vals.insert(k, v);
                }
            })
            .unwrap();
        }
        assert_eq!(vals.len(), 52);
        assert!((vals["jawOpen"] - 0.6).abs() < 1e-6);
        e.shutdown();
    }

    #[test]
    fn paused_output_sends_nothing() {
        let (a, pa) = listener();
        a.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let mut scene = Scene::default();
        scene.actors.push(Actor {
            id: 0,
            body: Some(BodySource { backend: Backend::Vicon, id: 0, name: String::new() }),
            outputs: vec![OutputTarget::port(pa)],
            ..Default::default()
        });
        let (e, _dir) = engine_with(scene, Settings::default());
        e.send(Command::SetPaused(true));
        e.events()
            .send(SourceEvent::Body {
                subject: SubjectId { backend: Backend::Vicon, id: 0 },
                pose: Box::new(test_pose()),
                at: Instant::now(),
            })
            .unwrap();
        let mut buf = [0u8; 64];
        assert!(a.recv(&mut buf).is_err());
        e.shutdown();
    }

    /// A take playing to one actor's port must not freeze the other actors.
    #[test]
    fn playback_holds_only_the_actor_it_plays_to() {
        let (a, pa) = listener();
        let (b, pb) = listener();
        a.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut scene = Scene::default();
        for (id, port) in [(0, pa), (1, pb)] {
            scene.actors.push(Actor {
                id,
                body: Some(BodySource { backend: Backend::Vicon, id, name: String::new() }),
                outputs: vec![OutputTarget::port(port)],
                ..Default::default()
            });
        }
        let (e, _dir) = engine_with(scene, Settings::default());
        // Commands and source events arrive on separate channels and `select!` takes
        // whichever is ready, so wait for the engine to report the change before sending.
        let tel = e.telemetry();
        let wait_playback = |active: bool| {
            let until = Instant::now() + Duration::from_secs(2);
            while tel.read().playback_active != active {
                assert!(Instant::now() < until, "playback_active never became {active}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        e.send(Command::SetPlayback(Some(vec![SocketAddr::from(([127, 0, 0, 1], pa))])));
        wait_playback(true);
        let ev = e.events();
        let send = |id| {
            ev.send(SourceEvent::Body {
                subject: SubjectId { backend: Backend::Vicon, id },
                pose: Box::new(test_pose()),
                at: Instant::now(),
            })
            .unwrap()
        };
        send(0);
        send(1);
        assert!(!recv_addresses(&b, "/VMC/Ext/Bone/Pos").is_empty(), "actor 1 stays live");
        let mut buf = [0u8; 64];
        assert!(a.recv(&mut buf).is_err(), "actor 0 is held for the take");

        e.send(Command::SetPlayback(None));
        wait_playback(false);
        send(0);
        assert!(!recv_addresses(&a, "/VMC/Ext/Bone/Pos").is_empty(), "actor 0 is live again");
        e.shutdown();
    }

    #[test]
    fn subject_names_win_over_ids() {
        let (a, pa) = listener();
        let mut scene = Scene::default();
        scene.actors.push(Actor {
            id: 0,
            body: Some(BodySource { backend: Backend::OptiTrack, id: 1, name: "Bob".into() }),
            outputs: vec![OutputTarget::port(pa)],
            ..Default::default()
        });
        let (e, _dir) = engine_with(scene, Settings::default());
        let ev = e.events();
        ev.send(SourceEvent::Discovered {
            source: "optitrack",
            kind: DiscoveredKind::Subjects(Backend::OptiTrack),
            items: vec![Discovered { id: 5, name: "Bob".into(), detail: String::new() }],
        })
        .unwrap();
        ev.send(SourceEvent::Body {
            subject: SubjectId { backend: Backend::OptiTrack, id: 5 },
            pose: Box::new(test_pose()),
            at: Instant::now(),
        })
        .unwrap();
        let msgs = recv_addresses(&a, "/VMC/Ext/Bone/Pos");
        assert!(!msgs.is_empty());
        e.shutdown();
    }

    #[test]
    fn recording_writes_a_take() {
        let (_a, pa) = listener();
        let mut scene = Scene { name: "Test".into(), ..Default::default() };
        scene.actors.push(Actor {
            id: 4,
            name: "Kim".into(),
            body: Some(BodySource { backend: Backend::ChingMu, id: 0, name: String::new() }),
            outputs: vec![OutputTarget::port(pa)],
            ..Default::default()
        });
        let (e, dir) = engine_with(scene, Settings::default());
        e.send(Command::StartRecording(RecordRequest {
            name: "take1".into(),
            actors: vec![],
            fps: 100.0,
            tracks: 0,
            root: None,
        }));
        let ev = e.events();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(300) {
            ev.send(SourceEvent::Body {
                subject: SubjectId { backend: Backend::ChingMu, id: 0 },
                pose: Box::new(test_pose()),
                at: Instant::now(),
            })
            .unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        let (tx, rx) = bounded(1);
        e.send(Command::StopRecording(Some(tx)));
        let res = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        assert_eq!(res.files.len(), 1);
        let take = crate::recording::OrvTake::load(&res.files[0]).unwrap();
        assert!(take.len() > 10, "{} frames", take.len());
        assert_eq!(take.header.tracks.bone_names, vec!["Hips", "Spine", "LeftUpperArm"]);
        assert_eq!(take.header.performer_name.as_deref(), Some("Kim"));
        assert!(res.manifest.unwrap().starts_with(dir.path()));
        e.shutdown();
    }
    fn body_actor(id: u32, port: u16) -> Actor {
        Actor {
            id,
            body: Some(BodySource { backend: Backend::Vicon, id, name: String::new() }),
            outputs: vec![OutputTarget::port(port)],
            ..Default::default()
        }
    }

    fn send_body(e: &EngineHandle, id: u32, pose: BodyPose) {
        e.events()
            .send(SourceEvent::Body {
                subject: SubjectId { backend: Backend::Vicon, id },
                pose: Box::new(pose),
                at: Instant::now(),
            })
            .unwrap();
    }

    /// Every float of every message in what arrives within the socket's read timeout.
    fn recv_floats(s: &UdpSocket) -> Vec<f32> {
        let mut buf = [0u8; 2048];
        let mut out = Vec::new();
        while let Ok(n) = s.recv(&mut buf) {
            for_each_message(&buf[..n], |m| out.extend(m.args().filter_map(|a| a.ok()).filter_map(|a| a.as_f32())))
                .unwrap();
        }
        out
    }

    /// Saving a long take takes seconds (the whole file is compressed). Live output must
    /// keep going meanwhile.
    #[test]
    fn stopping_a_recording_does_not_hold_live_output() {
        let (a, pa) = listener();
        a.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut scene = Scene::default();
        scene.actors.push(body_actor(0, pa));
        let (e, _dir) = engine_with(scene, Settings::default());
        e.send(Command::StartRecording(RecordRequest {
            name: "slow".into(),
            actors: vec![],
            fps: 100.0,
            tracks: 0,
            root: None,
        }));
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(200) {
            send_body(&e, 0, test_pose());
            std::thread::sleep(Duration::from_millis(5));
        }
        while a.recv(&mut [0u8; 2048]).is_ok() {}

        crate::recording::session::FINALIZE_DELAY_MS.store(1500, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = bounded(1);
        e.send(Command::StopRecording(Some(tx)));
        std::thread::sleep(Duration::from_millis(100));
        send_body(&e, 0, test_pose());
        let live = a.recv(&mut [0u8; 2048]).is_ok();
        let saved_already = rx.try_recv().is_ok();
        let res = rx.recv_timeout(Duration::from_secs(10));
        crate::recording::session::FINALIZE_DELAY_MS.store(0, std::sync::atomic::Ordering::Relaxed);
        assert!(!saved_already, "the writer was still busy when the frame went in");
        assert!(live, "a frame sent while the take was being saved did not come out");
        let res = res.expect("the take is reported once it is saved");
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        assert_eq!(res.files.len(), 1);
        e.shutdown();
    }

    /// Closing while a take is still being saved must wait for the file.
    #[test]
    fn shutdown_waits_for_a_take_being_saved() {
        let (_a, pa) = listener();
        let mut scene = Scene::default();
        scene.actors.push(body_actor(0, pa));
        let (e, dir) = engine_with(scene, Settings::default());
        e.send(Command::StartRecording(RecordRequest {
            name: "closing".into(),
            actors: vec![],
            fps: 100.0,
            tracks: 0,
            root: None,
        }));
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(200) {
            send_body(&e, 0, test_pose());
            std::thread::sleep(Duration::from_millis(5));
        }
        e.send(Command::StopRecording(None));
        e.shutdown();
        let take = dir.path().join("closing").join("Actor_0.orv");
        assert!(take.exists(), "the take file is complete when shutdown returns");
        assert!(crate::recording::OrvTake::load(&take).unwrap().len() > 5);
    }

    /// Whatever a source sends, nothing that isn't a finite number leaves the engine.
    #[test]
    fn non_finite_values_are_not_sent() {
        let (a, pa) = listener();
        a.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut scene = Scene::default();
        scene.actors.push(Actor { face: Some(3), ..body_actor(0, pa) });
        let (e, _dir) = engine_with(scene, Settings::default());
        let mut pose = test_pose();
        pose.set(HumanBone::Spine, Transform::new(Vec3::NAN, Quat::IDENTITY));
        pose.set(HumanBone::Chest, Transform::new(Vec3::ZERO, Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0)));
        pose.set(HumanBone::Head, Transform::new(Vec3::new(f32::INFINITY, 0.0, 0.0), Quat::IDENTITY));
        send_body(&e, 0, pose);
        let mut f = FaceFrame::default();
        f.values[0] = f32::NAN;
        f.values[1] = f32::INFINITY;
        f.values[2] = 0.5;
        e.events().send(SourceEvent::Face { device: 3, frame: f, at: Instant::now() }).unwrap();
        let floats = recv_floats(&a);
        assert!(floats.len() > 52, "{} floats", floats.len());
        let bad = floats.iter().filter(|v| !v.is_finite()).count();
        assert_eq!(bad, 0, "{bad} of {} values sent are not finite", floats.len());
        e.shutdown();
    }

    /// A rate limit so small that its interval can't be represented.
    #[test]
    fn absurd_rate_limit_does_not_kill_the_engine() {
        let (a, pa) = listener();
        a.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut scene = Scene::default();
        scene.actors.push(body_actor(0, pa));
        let mut settings = Settings::default();
        settings.output.max_body_rate = 1e-39;
        settings.output.max_face_rate = 1e-39;
        let (e, _dir) = engine_with(scene, settings);
        send_body(&e, 0, test_pose());
        assert!(!recv_floats(&a).is_empty(), "first frame");
        std::thread::sleep(Duration::from_millis(50));
        send_body(&e, 0, test_pose());
        assert!(!recv_floats(&a).is_empty(), "the engine is still running");
        e.shutdown();
    }

    /// Faces sent at `hz` for two seconds, each arriving up to `jitter_ms` early or late
    /// (a phone on Wi-Fi). Returns how many face frames came out.
    fn faces_out(hz: f64, jitter_ms: f64, cap: f32) -> usize {
        let (a, pa) = listener();
        a.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut scene = Scene::default();
        scene.actors.push(Actor { id: 0, face: Some(3), outputs: vec![OutputTarget::port(pa)], ..Default::default() });
        let mut settings = Settings::default();
        settings.output.max_face_rate = cap;
        let (e, _dir) = engine_with(scene, settings);
        let t0 = Instant::now() + Duration::from_millis(50);
        let n = (hz * 2.0) as u64;
        for i in 0..n {
            // deterministic jitter, the same every run
            let j = ((i * 7919) % 100) as f64 / 100.0 * 2.0;
            let at = t0 + Duration::from_secs_f64(i as f64 / hz + j * jitter_ms / 1000.0);
            e.events().send(SourceEvent::Face { device: 3, frame: FaceFrame::default(), at }).unwrap();
        }
        let mut buf = [0u8; 2048];
        let mut frames = 0;
        while let Ok(k) = a.recv(&mut buf) {
            for_each_message(&buf[..k], |m| frames += (m.address == "/VMC/Ext/Blend/Apply") as usize).unwrap();
        }
        e.shutdown();
        frames
    }

    /// The face cap defaults to 60 and phones send 60. Frames that arrive a few ms early
    /// must not be thrown away for it, or the face stutters; a faster stream is still cut.
    #[test]
    fn rate_cap_keeps_a_jittery_stream_at_its_own_rate() {
        let out = faces_out(60.0, 5.0, 60.0);
        assert!(out >= 114, "60 Hz in with 5 ms jitter: {out} of 120 frames out");
        let out = faces_out(120.0, 0.0, 60.0);
        assert!((115..=140).contains(&out), "120 Hz in, capped to 60: {out} frames in 2 s");
    }

    /// A panic while handling one event must not end the engine: the next frame still
    /// goes out.
    #[test]
    fn engine_survives_a_panic() {
        let (a, pa) = listener();
        a.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let mut scene = Scene::default();
        scene.actors.push(body_actor(0, pa));
        let (e, _dir) = engine_with(scene, Settings::default());
        send_body(&e, 0, test_pose());
        assert!(!recv_floats(&a).is_empty());
        e.send(Command::Panic);
        std::thread::sleep(Duration::from_millis(50));
        send_body(&e, 0, test_pose());
        assert!(!recv_floats(&a).is_empty(), "output continues after the panic");
        assert!(e.telemetry().read().engine_faults >= 1);
        e.shutdown();
    }
}
