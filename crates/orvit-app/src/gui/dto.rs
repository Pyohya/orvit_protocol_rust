//! What the UI receives. Engine types hold `Instant`s, sockets and enums shaped for Rust;
//! these are plain, serializable snapshots of them.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use orvit_core::frame::{Backend, Discovered, DiscoveredKind, LinkState};
use orvit_core::recording::PlayerStatus;
use orvit_core::telemetry::Telemetry;
use orvit_vmc::HumanBone;
use serde::Serialize;

use crate::monitor::MonitorStats;

pub fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Clone, Serialize)]
pub struct SourceDto {
    /// stopped | connecting | connected | retrying | error
    pub state: &'static str,
    pub error: Option<String>,
    pub detail: String,
}

#[derive(Clone, Serialize)]
pub struct DiscoveredDto {
    /// subjects | props | face | gloves
    pub kind: &'static str,
    pub backend: Option<Backend>,
    pub items: Vec<Discovered>,
}

#[derive(Clone, Serialize)]
pub struct Segment {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub finger: bool,
    /// `to` 쪽 본의 HumanBodyBones 번호. 3D 뷰가 부위별 굵기를 정할 때 쓴다
    pub bone: u8,
}

#[derive(Clone, Serialize)]
pub struct SkeletonDto {
    pub segments: Vec<Segment>,
    pub joints: Vec<[f32; 3]>,
    pub head: Option<[f32; 3]>,
    pub hips: Option<[f32; 3]>,
}

#[derive(Clone, Serialize)]
pub struct ActorDto {
    pub id: u32,
    pub name: String,
    pub enabled: bool,
    pub body_hz: f32,
    pub face_hz: f32,
    pub hand_hz: [f32; 2],
    pub body_age_ms: Option<u64>,
    pub frames_sent: u64,
    pub targets: Vec<String>,
    /// A playing take sends to this actor's outputs instead of live input.
    pub on_playback: bool,
    /// Only while the body is fresh (under 3 s old).
    pub skeleton: Option<SkeletonDto>,
}

#[derive(Clone, Serialize)]
pub struct GloveDto {
    pub performer: u32,
    pub left: bool,
    pub name: String,
    pub battery: Option<f32>,
    pub hz: f32,
}

#[derive(Clone, Serialize)]
pub struct PropDto {
    pub name: String,
    pub tracked: bool,
    pub pos: [f32; 3],
    pub hz: f32,
}

#[derive(Clone, Serialize)]
pub struct RateDto {
    pub backend: Backend,
    pub id: u32,
    pub hz: f32,
}

#[derive(Clone, Serialize)]
pub struct RecordingDto {
    pub active: bool,
    pub take: String,
    pub elapsed_s: f32,
    pub frames: u64,
    pub actors: Vec<u32>,
    pub last_error: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct TrackDto {
    pub name: String,
    pub performer_id: i64,
    pub frames: usize,
    pub targets: Vec<String>,
    pub muted: bool,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct PlayerDto {
    pub take: String,
    pub path: String,
    pub playing: bool,
    pub finished: bool,
    pub position_ms: f64,
    pub start_ms: f64,
    pub end_ms: f64,
    pub speed: f32,
    pub looping: bool,
    pub loop_range: Option<(f64, f64)>,
    pub tracks: Vec<TrackDto>,
}

impl PlayerDto {
    pub fn new(s: PlayerStatus, path: &Path) -> Self {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Self {
            take: name.trim_end_matches(".orvs").trim_end_matches(".orv").to_string(),
            path: path.display().to_string(),
            playing: s.playing,
            finished: s.finished,
            position_ms: s.position_ms,
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            speed: s.speed,
            looping: s.looping,
            loop_range: s.loop_range,
            tracks: s
                .tracks
                .into_iter()
                .map(|t| TrackDto {
                    name: t.name,
                    performer_id: t.performer_id,
                    frames: t.frames,
                    targets: t.targets.iter().map(|a| a.to_string()).collect(),
                    muted: t.muted,
                    error: t.error,
                })
                .collect(),
        }
    }
}

/// Everything live, sent to the UI about 20 times a second while a scene is open.
#[derive(Clone, Serialize)]
pub struct TelemetryDto {
    pub sources: BTreeMap<&'static str, SourceDto>,
    pub discovered: Vec<DiscoveredDto>,
    pub actors: Vec<ActorDto>,
    pub gloves: Vec<GloveDto>,
    pub props: Vec<PropDto>,
    pub datagrams: u64,
    pub pps: f32,
    pub send_errors: u64,
    pub last_send_error: Option<String>,
    pub output_paused: bool,
    pub playback_active: bool,
    pub recording: RecordingDto,
    pub face_hz: BTreeMap<u32, f32>,
    pub subject_hz: Vec<RateDto>,
    pub player: Option<PlayerDto>,
}

fn link(state: &LinkState) -> (&'static str, Option<String>) {
    match state {
        LinkState::Stopped => ("stopped", None),
        LinkState::Connecting => ("connecting", None),
        LinkState::Connected => ("connected", None),
        LinkState::Retrying => ("retrying", None),
        LinkState::Error(e) => ("error", Some(e.clone())),
    }
}

fn skeleton(pose: &orvit_core::frame::BodyPose) -> SkeletonDto {
    let world = pose.world();
    let mut segments = Vec::new();
    let mut joints = Vec::new();
    for b in pose.mask.iter() {
        let Some(t) = world[b.index()] else { continue };
        if !b.is_finger() {
            joints.push(t.pos.to_array());
        }
        if let Some(pt) = pose.mask.resolved_parent(b).and_then(|p| world[p.index()]) {
            segments.push(Segment { from: pt.pos.to_array(), to: t.pos.to_array(), finger: b.is_finger(), bone: b.index() as u8 });
        }
    }
    let at = |b: HumanBone| world[b.index()].map(|t| t.pos.to_array());
    SkeletonDto { segments, joints, head: at(HumanBone::Head), hips: at(HumanBone::Hips) }
}

impl TelemetryDto {
    pub fn new(t: &Telemetry, pps: f32, player: Option<PlayerDto>) -> Self {
        let mut discovered = Vec::new();
        for b in Backend::ALL {
            discovered.push(DiscoveredDto {
                kind: "subjects",
                backend: Some(b),
                items: t.discovered(DiscoveredKind::Subjects(b)).to_vec(),
            });
            discovered.push(DiscoveredDto {
                kind: "props",
                backend: Some(b),
                items: t.discovered(DiscoveredKind::Props(b)).to_vec(),
            });
        }
        discovered.push(DiscoveredDto {
            kind: "face",
            backend: None,
            items: t.discovered(DiscoveredKind::FaceDevices).to_vec(),
        });
        discovered.push(DiscoveredDto {
            kind: "gloves",
            backend: None,
            items: t.discovered(DiscoveredKind::Gloves).to_vec(),
        });
        Self {
            sources: t
                .sources
                .iter()
                .map(|(k, s)| {
                    let (state, error) = link(&s.state);
                    (*k, SourceDto { state, error, detail: s.detail.clone() })
                })
                .collect(),
            discovered,
            actors: t
                .actors
                .iter()
                .map(|a| ActorDto {
                    id: a.id,
                    name: a.name.clone(),
                    enabled: a.enabled,
                    body_hz: a.body_hz,
                    face_hz: a.face_hz,
                    hand_hz: a.hand_hz,
                    body_age_ms: a.body_age_ms,
                    frames_sent: a.frames_sent,
                    targets: a.targets.clone(),
                    on_playback: a.on_playback,
                    skeleton: a.pose.as_ref().filter(|_| a.body_age_ms.is_some_and(|ms| ms < 3000)).map(skeleton),
                })
                .collect(),
            gloves: t
                .gloves
                .iter()
                .map(|g| GloveDto {
                    performer: g.performer,
                    left: g.side == orvit_vmc::Side::Left,
                    name: g.name.clone(),
                    battery: g.battery,
                    hz: g.hz,
                })
                .collect(),
            props: t
                .props
                .iter()
                .map(|p| PropDto { name: p.name.clone(), tracked: p.tracked, pos: p.pos.to_array(), hz: p.hz })
                .collect(),
            datagrams: t.datagrams,
            pps,
            send_errors: t.send_errors,
            last_send_error: t.last_send_error.clone(),
            output_paused: t.output_paused,
            playback_active: t.playback_active,
            recording: RecordingDto {
                active: t.recording.active,
                take: t.recording.take.clone(),
                elapsed_s: t.recording.elapsed_s,
                frames: t.recording.frames,
                actors: t.recording.actors.clone(),
                last_error: t.recording.last_error.clone(),
            },
            face_hz: t.face_hz.clone(),
            subject_hz: t.subject_hz.iter().map(|((b, id), hz)| RateDto { backend: *b, id: *id, hz: *hz }).collect(),
            player,
        }
    }
}

#[derive(Clone, Serialize)]
pub struct PacketDto {
    pub t: f32,
    pub from: String,
    pub size: usize,
    pub messages: usize,
    pub first: String,
}

#[derive(Clone, Serialize)]
pub struct MonitorDto {
    pub port: u16,
    pub error: Option<String>,
    pub datagrams: u64,
    pub bytes: u64,
    pub max_datagram: usize,
    pub malformed: u64,
    pub pps: f32,
    pub frame_gap_ms: f32,
    pub frame_gap_max_ms: f32,
    pub stutters: u64,
    pub bones: BTreeMap<String, (u64, [f32; 7])>,
    pub blends: BTreeMap<String, f32>,
    pub trackers: BTreeMap<String, [f32; 3]>,
    pub addresses: BTreeMap<String, u64>,
    pub last_packet_ms: Option<u64>,
    pub packets: Vec<PacketDto>,
}

impl MonitorDto {
    pub fn new(s: MonitorStats, started: Instant) -> Self {
        Self {
            port: s.port,
            error: s.error,
            datagrams: s.datagrams,
            bytes: s.bytes,
            max_datagram: s.max_datagram,
            malformed: s.malformed,
            pps: s.pps,
            frame_gap_ms: s.frame_gap_ms,
            frame_gap_max_ms: s.frame_gap_max_ms,
            stutters: s.stutters,
            bones: s.bones,
            blends: s.blends,
            trackers: s.trackers,
            addresses: s.addresses,
            last_packet_ms: s.last_packet.map(|t| t.elapsed().as_millis() as u64),
            packets: s
                .packets
                .iter()
                .rev()
                .take(300)
                .rev()
                .map(|p| PacketDto {
                    t: p.at.saturating_duration_since(started).as_secs_f32(),
                    from: p.from.to_string(),
                    size: p.size,
                    messages: p.messages,
                    first: p.first.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Clone, Serialize)]
pub struct LogDto {
    pub seq: u64,
    pub at: u64,
    pub level: &'static str,
    pub target: String,
    pub message: String,
}

#[derive(Clone, Serialize)]
pub struct SceneDto {
    pub name: String,
    pub actors: Vec<String>,
    pub ports: Vec<u16>,
    pub modified: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct IssueDto {
    pub actor: Option<u32>,
    pub message: String,
}

#[derive(Clone, Serialize)]
pub struct TakeDto {
    pub path: String,
    pub name: String,
    /// multi | single | recovered
    pub kind: &'static str,
    pub modified: Option<u64>,
    pub tracks: Vec<String>,
    pub duration_ms: f64,
}

#[derive(Clone, Serialize)]
pub struct SavedDto {
    pub folder: String,
    pub files: usize,
    pub errors: Vec<String>,
}
