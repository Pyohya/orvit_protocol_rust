//! Take playback to VMC receivers.
//!
//! One thread drives any number of tracks from a single media clock, so a multi-actor
//! take stays in sync. Each tick sends only the newest due frame per track: after a stall
//! the player catches up instead of bursting every missed frame.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use glam::{Quat, Vec3};
use parking_lot::Mutex;

use orvit_vmc::{Packer, UdpSender};

use super::fx::{BodyDenoiser, FxSettings, smooth_at, step_index};
use super::orv::{OrvTake, TakeManifest};

#[derive(Debug, Clone)]
pub struct PlayTrack {
    pub name: String,
    pub performer_id: i64,
    pub file: PathBuf,
    pub targets: Vec<SocketAddr>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopRange {
    pub start_ms: f64,
    pub end_ms: f64,
}

#[derive(Debug, Clone)]
pub enum PlayerCmd {
    Play,
    Pause,
    Stop,
    Seek(f64),
    Speed(f32),
    Loop(bool),
    LoopRange(Option<LoopRange>),
    Fx(FxSettings),
    Targets { track: usize, targets: Vec<SocketAddr> },
    Mute { track: usize, muted: bool },
}

#[derive(Debug, Clone, Default)]
pub struct TrackStatus {
    pub name: String,
    pub performer_id: i64,
    pub frames: usize,
    pub targets: Vec<SocketAddr>,
    pub muted: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerStatus {
    pub playing: bool,
    pub finished: bool,
    pub position_ms: f64,
    pub start_ms: f64,
    pub end_ms: f64,
    pub speed: f32,
    pub looping: bool,
    pub loop_range: Option<(f64, f64)>,
    pub tracks: Vec<TrackStatus>,
}

#[derive(Debug, Clone)]
pub struct PlayerOptions {
    pub max_datagram: usize,
    pub send_status: bool,
    pub looping: bool,
    pub speed: f32,
    pub fx: FxSettings,
}

pub struct Player {
    tx: Sender<PlayerCmd>,
    status: Arc<Mutex<PlayerStatus>>,
    join: Option<JoinHandle<()>>,
}

impl Player {
    /// Loads every track up front so errors surface before playback starts.
    pub fn start(tracks: Vec<PlayTrack>, opts: PlayerOptions) -> anyhow::Result<Self> {
        let mut loaded = Vec::new();
        for t in &tracks {
            let take = OrvTake::load(&t.file).map_err(|e| anyhow::anyhow!("{}: {e}", t.file.display()))?;
            loaded.push(Arc::new(take));
        }
        let status = Arc::new(Mutex::new(PlayerStatus::default()));
        let (tx, rx) = unbounded();
        let st = status.clone();
        let join =
            std::thread::Builder::new().name("orvit-player".into()).spawn(move || run(tracks, loaded, opts, rx, st))?;
        Ok(Self { tx, status, join: Some(join) })
    }

    pub fn send(&self, cmd: PlayerCmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn status(&self) -> PlayerStatus {
        self.status.lock().clone()
    }

    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|j| !j.is_finished())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(PlayerCmd::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Builds play tracks from a manifest. `resolve` maps (performer id, manifest port) to
/// targets, normally the current scene's outputs for that actor.
pub fn tracks_from_manifest(
    manifest_path: &Path,
    resolve: impl Fn(i64, Option<u16>) -> Vec<SocketAddr>,
) -> anyhow::Result<Vec<PlayTrack>> {
    let m: TakeManifest = crate::config::load_json(manifest_path)?;
    let dir = manifest_path.parent().unwrap_or(Path::new("."));
    Ok(m.tracks
        .iter()
        .map(|t| PlayTrack {
            name: t.name.clone(),
            performer_id: t.performer_id,
            file: dir.join(&t.file),
            targets: resolve(t.performer_id, t.vmc_port),
        })
        .collect())
}

struct TrackRt {
    take: Arc<OrvTake>,
    targets: Vec<SocketAddr>,
    muted: bool,
    last_sent: Option<usize>,
    bones: Vec<String>,
    fingers: Vec<String>,
    blends: Vec<String>,
    props: Vec<String>,
    denoise: Option<BodyDenoiser>,
    scratch: Vec<f32>,
}

fn run(
    tracks: Vec<PlayTrack>,
    loaded: Vec<Arc<OrvTake>>,
    mut opts: PlayerOptions,
    rx: Receiver<PlayerCmd>,
    status: Arc<Mutex<PlayerStatus>>,
) {
    let mut sender = match UdpSender::bind(None) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("재생용 소켓을 열지 못했어요: {e}");
            return;
        }
    };
    let mut packer = Packer::new(opts.max_datagram);
    let mut rts: Vec<TrackRt> = tracks
        .into_iter()
        .zip(loaded)
        .map(|(t, take)| {
            let h = &take.header.tracks;
            TrackRt {
                bones: h.bone_names.clone(),
                fingers: h.finger_bone_names.clone(),
                blends: h.blendshape_names.clone(),
                props: h.prop_names.clone(),
                denoise: None,
                scratch: Vec::new(),
                targets: t.targets,
                muted: false,
                last_sent: None,
                take,
            }
        })
        .collect();

    let start_ms = rts.iter().filter(|t| !t.take.is_empty()).map(|t| t.take.first_ms()).fold(f64::INFINITY, f64::min);
    let end_ms = rts.iter().map(|t| t.take.last_ms()).fold(0.0, f64::max);
    let start_ms = if start_ms.is_finite() { start_ms } else { 0.0 };
    // clamp panics on an empty range (timestamps out of order)
    let end_ms = end_ms.max(start_ms);

    let mut playing = true;
    let mut finished = false;
    let mut media = start_ms;
    let mut range: Option<LoopRange> = None;
    let mut wall = Instant::now();
    let mut last_media = media;
    let t0 = Instant::now();

    loop {
        // Commands.
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                PlayerCmd::Play => {
                    if finished {
                        media = range.map(|r| r.start_ms).unwrap_or(start_ms);
                        finished = false;
                    }
                    playing = true;
                    wall = Instant::now();
                }
                PlayerCmd::Pause => playing = false,
                PlayerCmd::Stop => {
                    publish(&status, &rts, false, true, media, start_ms, end_ms, &opts, range);
                    return;
                }
                PlayerCmd::Seek(ms) => {
                    media = ms.clamp(start_ms, end_ms);
                    finished = false;
                    for t in &mut rts {
                        t.last_sent = None;
                        if let Some(d) = t.denoise.as_mut() {
                            d.reset();
                        }
                    }
                    wall = Instant::now();
                }
                PlayerCmd::Speed(s) => {
                    opts.speed = s.clamp(0.1, 4.0);
                    wall = Instant::now();
                }
                PlayerCmd::Loop(l) => opts.looping = l,
                PlayerCmd::LoopRange(r) => {
                    range = r.filter(|r| r.end_ms > r.start_ms);
                }
                PlayerCmd::Fx(fx) => {
                    opts.fx = fx;
                    for t in &mut rts {
                        t.denoise = None;
                    }
                }
                PlayerCmd::Targets { track, targets } => {
                    if let Some(t) = rts.get_mut(track) {
                        t.targets = targets;
                    }
                }
                PlayerCmd::Mute { track, muted } => {
                    if let Some(t) = rts.get_mut(track) {
                        t.muted = muted;
                    }
                }
            }
        }

        // Clock.
        if playing && !finished {
            let now = Instant::now();
            media += now.duration_since(wall).as_secs_f64() * 1000.0 * opts.speed as f64;
            wall = now;
            let (lo, hi) = match range {
                Some(r) => (r.start_ms, r.end_ms),
                None => (start_ms, end_ms),
            };
            if media > hi {
                if opts.looping || range.is_some() {
                    let span = (hi - lo).max(1.0);
                    media = lo + (media - hi) % span;
                    for t in &mut rts {
                        t.last_sent = None;
                    }
                } else {
                    media = hi;
                    finished = true;
                    playing = false;
                }
            }
        }

        // Send due frames.
        let dt_media = ((media - last_media) / 1000.0).abs() as f32;
        last_media = media;
        let elapsed = t0.elapsed().as_secs_f32();
        for t in &mut rts {
            if t.muted || t.targets.is_empty() || t.take.is_empty() {
                continue;
            }
            let Some(mut idx) = t.take.index_at(media) else { continue };
            idx = step_index(opts.fx.step, idx);
            if t.last_sent == Some(idx) {
                continue;
            }
            t.last_sent = Some(idx);
            send_frame(t, idx, &opts, dt_media, elapsed, &mut packer, &mut sender);
        }

        publish(&status, &rts, playing, finished, media, start_ms, end_ms, &opts, range);
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[allow(clippy::too_many_arguments)]
fn publish(
    status: &Mutex<PlayerStatus>,
    rts: &[TrackRt],
    playing: bool,
    finished: bool,
    media: f64,
    start_ms: f64,
    end_ms: f64,
    opts: &PlayerOptions,
    range: Option<LoopRange>,
) {
    let mut s = status.lock();
    s.playing = playing;
    s.finished = finished;
    s.position_ms = media;
    s.start_ms = start_ms;
    s.end_ms = end_ms;
    s.speed = opts.speed;
    s.looping = opts.looping;
    s.loop_range = range.map(|r| (r.start_ms, r.end_ms));
    if s.tracks.len() != rts.len() {
        s.tracks = rts.iter().map(|_| TrackStatus::default()).collect();
    }
    for (ts, t) in s.tracks.iter_mut().zip(rts) {
        ts.name = t.take.header.performer_name.clone().unwrap_or_default();
        ts.performer_id = t.take.header.performer_id;
        ts.frames = t.take.len();
        ts.muted = t.muted;
        if ts.targets != t.targets {
            ts.targets = t.targets.clone();
        }
    }
}

/// `None` when the position isn't a finite number: a take recorded from a glitching
/// source can hold NaN, and the receiving app must not get it.
fn read7(v: &[f32], i: usize) -> Option<(Vec3, Quat)> {
    let c = &v[i * 7..i * 7 + 7];
    let pos = Vec3::new(c[0], c[1], c[2]);
    pos.is_finite().then(|| (pos, crate::math::sane_quat(c[3] as f64, c[4] as f64, c[5] as f64, c[6] as f64)))
}

fn send_frame(
    t: &mut TrackRt,
    idx: usize,
    opts: &PlayerOptions,
    dt: f32,
    elapsed: f32,
    packer: &mut Packer,
    sender: &mut UdpSender,
) {
    let take = t.take.clone();
    let f = take.frame(idx);
    let targets = t.targets.clone();
    let mut sink = |d: &[u8]| sender.send(d, &targets);
    packer.begin();

    if !f.body.is_empty() {
        let fx = &opts.fx;
        let body: &[f32] = if fx.smooth || fx.denoise {
            t.scratch.clear();
            t.scratch.extend_from_slice(f.body);
            let apply_smooth = |scratch: &mut Vec<f32>| {
                if fx.smooth {
                    let src = scratch.clone();
                    smooth_at(
                        idx,
                        take.len(),
                        fx.smooth_window,
                        fx.smooth_strength,
                        |j| if j == idx { &src[..] } else { take.frame(j).body },
                        scratch,
                    );
                }
            };
            if !fx.denoise_first {
                apply_smooth(&mut t.scratch);
            }
            if fx.denoise {
                let n = t.bones.len();
                let d = t.denoise.get_or_insert_with(|| BodyDenoiser::new(n, fx.denoise_min_cutoff, fx.denoise_beta));
                d.apply(&mut t.scratch, dt.max(1e-4));
            }
            if fx.denoise_first {
                apply_smooth(&mut t.scratch);
            }
            &t.scratch
        } else {
            f.body
        };
        if opts.send_status {
            packer.ok(true, &mut sink);
            packer.time(elapsed, &mut sink);
        }
        for (i, name) in t.bones.iter().enumerate() {
            if let Some((p, q)) = read7(body, i) {
                packer.bone(name, p, q, &mut sink);
            }
        }
    }
    for (i, name) in t.fingers.iter().enumerate() {
        if f.fingers.len() >= i * 7 + 7
            && let Some((p, q)) = read7(f.fingers, i)
        {
            packer.bone(name, p, q, &mut sink);
        }
    }
    for (i, name) in t.props.iter().enumerate() {
        if f.props.len() >= i * 7 + 7
            && let Some((p, q)) = read7(f.props, i)
        {
            packer.tracker(name, p, q, &mut sink);
        }
    }
    if !f.face.is_empty() {
        for (i, name) in t.blends.iter().enumerate() {
            if let Some(v) = f.face.get(i).filter(|v| v.is_finite()) {
                packer.blend(name, *v, &mut sink);
            }
        }
        packer.blend_apply(&mut sink);
    }
    packer.flush(&mut sink);
}
