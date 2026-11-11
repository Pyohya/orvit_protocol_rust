//! OptiTrack Motive over NatNet, straight on UDP (no NatNetLib.dll).
//!
//! Layouts follow NaturalPoint's `PacketClient.cpp` / `NatNetClient.py` (SDK 3.1 to 4.2),
//! including the 4.1+ byte-size fields. Bone names are matched after stripping the
//! skeleton's own name (`Bob_Hip`), and both Local and Global streaming modes work.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use glam::Vec3;
use orvit_core::config::OptiTrackSettings;
use orvit_core::frame::{
    Backend, BodyPose, Discovered, DiscoveredKind, LinkState, PropSample, PropSourceId, SourceEvent, SubjectId,
};
use orvit_core::math::{Transform, natnet};
use orvit_core::skeleton::{MapOptions, SkeletonMap, SourceBone, base_name, infer_human_bone};
use parking_lot::Mutex;
use socket2::{Domain, Protocol, Socket, Type};

use crate::udp::{Recv, recv};
use crate::{Ctx, Exit, SourceHandle};

pub const NAME: &str = "optitrack";

pub const NAT_CONNECT: u16 = 0;
pub const NAT_SERVERINFO: u16 = 1;
pub const NAT_REQUEST_MODELDEF: u16 = 4;
pub const NAT_MODELDEF: u16 = 5;
pub const NAT_FRAMEOFDATA: u16 = 7;
pub const NAT_KEEPALIVE: u16 = 10;

// Wire parsing

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
}

impl Version {
    /// 4.1 added a byte count after every section count and description type.
    pub fn has_sizes(self) -> bool {
        self.major > 4 || (self.major == 4 && self.minor >= 1)
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ParseError {
    #[error("데이터가 잘렸어요")]
    Truncated,
    #[error("개수가 이상해요 ({0})")]
    Count(i32),
    #[error("알 수 없는 정의 타입 {0}")]
    UnknownType(i32),
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8], pos: usize) -> Self {
        Self { b, pos }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ParseError> {
        let end = self.pos.checked_add(n).ok_or(ParseError::Truncated)?;
        let s = self.b.get(self.pos..end).ok_or(ParseError::Truncated)?;
        self.pos = end;
        Ok(s)
    }

    fn i32(&mut self) -> Result<i32, ParseError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn i16(&mut self) -> Result<i16, ParseError> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn f32(&mut self) -> Result<f32, ParseError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn count(&mut self, max: i32) -> Result<usize, ParseError> {
        let n = self.i32()?;
        if !(0..=max).contains(&n) {
            return Err(ParseError::Count(n));
        }
        Ok(n as usize)
    }

    fn cstr(&mut self) -> Result<String, ParseError> {
        let rest = self.b.get(self.pos..).ok_or(ParseError::Truncated)?;
        let n = rest.iter().position(|&c| c == 0).ok_or(ParseError::Truncated)?;
        let s = String::from_utf8_lossy(&rest[..n]).into_owned();
        self.pos += n + 1;
        Ok(s)
    }

    fn skip(&mut self, n: usize) -> Result<(), ParseError> {
        self.take(n).map(|_| ())
    }
}

/// One rigid body (or skeleton bone) sample, NatNet space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RbSample {
    pub id: i32,
    pub pos: [f32; 3],
    pub rot: [f32; 4],
    pub tracked: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Frame {
    pub number: i32,
    pub rigid_bodies: Vec<RbSample>,
    /// (skeleton id, bones)
    pub skeletons: Vec<(i32, Vec<RbSample>)>,
}

fn read_rb(r: &mut Reader, v: Version) -> Result<RbSample, ParseError> {
    let id = r.i32()?;
    let pos = [r.f32()?, r.f32()?, r.f32()?];
    let rot = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
    if v.major < 3 && v.major != 0 {
        let n = r.count(10_000)?;
        r.skip(n * 12)?;
        if v.major >= 2 {
            r.skip(n * 8)?; // ids + sizes
        }
    }
    if v.major >= 2 || v.major == 0 {
        r.f32()?; // mean error
    }
    let mut tracked = true;
    if (v.major == 2 && v.minor >= 6) || v.major > 2 || v.major == 0 {
        tracked = r.i16()? & 0x01 != 0;
    }
    Ok(RbSample { id, pos, rot, tracked })
}

/// Parses the part of NAT_FRAMEOFDATA we use (rigid bodies and skeletons). `payload`
/// starts after the 4-byte packet header.
pub fn parse_frame(payload: &[u8], v: Version) -> Result<Frame, ParseError> {
    let sized = v.has_sizes();
    let mut r = Reader::new(payload, 0);
    let mut f = Frame { number: r.i32()?, ..Default::default() };

    // Marker sets.
    let n = r.count(100_000)?;
    if sized {
        let bytes = r.count(i32::MAX)?;
        r.skip(bytes)?;
    } else {
        for _ in 0..n {
            r.cstr()?;
            let m = r.count(1_000_000)?;
            r.skip(m * 12)?;
        }
    }
    // Legacy "other" markers.
    let n = r.count(1_000_000)?;
    if sized {
        let bytes = r.count(i32::MAX)?;
        r.skip(bytes)?;
    } else {
        r.skip(n * 12)?;
    }
    // Rigid bodies.
    let n = r.count(100_000)?;
    if sized {
        r.count(i32::MAX)?;
    }
    for _ in 0..n {
        f.rigid_bodies.push(read_rb(&mut r, v)?);
    }
    // Skeletons (NatNet 2.1+).
    if v.major > 2 || (v.major == 2 && v.minor >= 1) || v.major == 0 {
        let n = r.count(10_000)?;
        if sized {
            r.count(i32::MAX)?;
        }
        for _ in 0..n {
            let id = r.i32()?;
            let nb = r.count(10_000)?;
            let mut bones = Vec::with_capacity(nb);
            for _ in 0..nb {
                bones.push(read_rb(&mut r, v)?);
            }
            f.skeletons.push((id, bones));
        }
    }
    Ok(f)
}

/// One bone of a skeleton description.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneDesc {
    pub id: i32,
    pub parent: i32,
    pub name: String,
    pub offset: [f32; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkeletonDesc {
    pub id: i32,
    pub name: String,
    pub bones: Vec<BoneDesc>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModelDef {
    pub skeletons: Vec<SkeletonDesc>,
    /// (id, name) of standalone rigid bodies.
    pub rigid_bodies: Vec<(i32, String)>,
}

fn read_rb_desc(r: &mut Reader, v: Version) -> Result<BoneDesc, ParseError> {
    let name = if v.major >= 2 || v.major == 0 { r.cstr()? } else { String::new() };
    let id = r.i32()?;
    let parent = r.i32()?;
    let offset = [r.f32()?, r.f32()?, r.f32()?];
    if v.major > 4 || (v.major == 4 && v.minor >= 2) {
        r.skip(16)?; // offset quaternion
    }
    if v.major >= 3 || v.major == 0 {
        let m = r.count(100_000)?;
        r.skip(m * 12)?; // marker positions
        r.skip(m * 4)?; // required active labels
        if v.major >= 4 || v.major == 0 {
            for _ in 0..m {
                r.cstr()?;
            }
        }
    }
    Ok(BoneDesc { id, parent, name, offset })
}

/// Parses NAT_MODELDEF. Unknown description types are skipped on 4.1+ (sized) and abort
/// the parse on older versions, keeping what was read so far.
pub fn parse_modeldef(payload: &[u8], v: Version) -> Result<ModelDef, ParseError> {
    let sized = v.has_sizes();
    let mut r = Reader::new(payload, 0);
    let mut out = ModelDef::default();
    let n = r.count(100_000)?;
    for _ in 0..n {
        let ty = r.i32()?;
        let size = if sized { Some(r.count(i32::MAX)?) } else { None };
        let body_start = r.pos;
        let res: Result<(), ParseError> = (|| {
            match ty {
                0 => {
                    r.cstr()?;
                    let m = r.count(1_000_000)?;
                    for _ in 0..m {
                        r.cstr()?;
                    }
                }
                1 => {
                    let d = read_rb_desc(&mut r, v)?;
                    out.rigid_bodies.push((d.id, d.name));
                }
                2 => {
                    let name = r.cstr()?;
                    let id = r.i32()?;
                    let nb = r.count(10_000)?;
                    let mut bones = Vec::with_capacity(nb);
                    for _ in 0..nb {
                        bones.push(read_rb_desc(&mut r, v)?);
                    }
                    out.skeletons.push(SkeletonDesc { id, name, bones });
                }
                3 => {
                    r.i32()?;
                    r.cstr()?;
                    r.skip(4 * (2 + 3 + 144 + 12))?;
                    r.skip(8)?; // plate type, channel data type
                    let ch = r.count(10_000)?;
                    for _ in 0..ch {
                        r.cstr()?;
                    }
                }
                4 => {
                    r.i32()?;
                    r.cstr()?;
                    r.cstr()?;
                    r.skip(8)?;
                    let ch = r.count(10_000)?;
                    for _ in 0..ch {
                        r.cstr()?;
                    }
                }
                5 => {
                    r.cstr()?;
                    r.skip(28)?;
                }
                6 => {
                    r.cstr()?;
                    r.skip(8)?; // asset type, id
                    let nrb = r.count(10_000)?;
                    for _ in 0..nrb {
                        read_rb_desc(&mut r, v)?;
                    }
                    let nm = r.count(100_000)?;
                    for _ in 0..nm {
                        r.cstr()?;
                        r.skip(4 + 12 + 4 + 2)?;
                    }
                }
                other if size.is_none() => return Err(ParseError::UnknownType(other)),
                _ => {}
            }
            Ok(())
        })();
        match (size, res) {
            // With a size we can always resynchronise, even after a parse error.
            (Some(sz), _) => r.pos = body_start + sz,
            (None, Ok(())) => {}
            (None, Err(e)) => {
                if out.skeletons.is_empty() && out.rigid_bodies.is_empty() {
                    return Err(e);
                }
                tracing::debug!("natnet: 모델 정의를 끝까지 읽지 못했어요: {e}");
                break;
            }
        }
    }
    Ok(out)
}

/// NAT_CONNECT payload: zeroed sSender (264 B), subscribedDataOnly, bitstream 0.0.0.0
/// (= "send your newest version"), as in NaturalPoint's PacketClient.
pub fn connect_packet() -> Vec<u8> {
    let body = 264 + 1 + 4 + 4;
    let mut p = Vec::with_capacity(4 + body);
    p.extend_from_slice(&NAT_CONNECT.to_le_bytes());
    p.extend_from_slice(&(body as u16).to_le_bytes());
    p.extend_from_slice(b"Ping");
    p.resize(4 + body, 0);
    p
}

pub fn command(id: u16) -> [u8; 4] {
    let mut p = [0u8; 4];
    p[..2].copy_from_slice(&id.to_le_bytes());
    p
}

// Skeleton conversion

struct SkelRt {
    name: String,
    map: SkeletonMap,
    /// Frame bone member id -> index in `map`.
    index_of: HashMap<i32, usize>,
    offsets: Vec<Vec3>,
    parents: Vec<Option<usize>>,
    locals: Vec<Transform>,
    world: Vec<Transform>,
    valid: Vec<bool>,
    global_mode: Option<bool>,
}

impl SkelRt {
    fn new(desc: &SkeletonDesc, fingers: bool) -> Self {
        let index_of: HashMap<i32, usize> = desc.bones.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
        let bones: Vec<SourceBone> = desc
            .bones
            .iter()
            .map(|b| SourceBone {
                name: base_name(&b.name, Some(&desc.name)).to_string(),
                parent: if b.parent > 0 || (b.parent == 0 && index_of.contains_key(&0)) {
                    index_of.get(&b.parent).copied().filter(|&p| desc.bones[p].id != b.id)
                } else {
                    None
                },
            })
            .collect();
        let map = SkeletonMap::build(&bones, MapOptions { hips_is_world: false, fingers }, |_, n| infer_human_bone(n));
        let n = bones.len();
        Self {
            name: desc.name.clone(),
            map,
            index_of,
            offsets: desc.bones.iter().map(|b| Vec3::from_array(b.offset)).collect(),
            parents: bones.iter().map(|b| b.parent).collect(),
            locals: vec![Transform::IDENTITY; n],
            world: Vec::with_capacity(n),
            valid: vec![false; n],
            global_mode: None,
        }
    }

    /// Motive streams either parent-local or global bone transforms with no flag in the
    /// packet. In local mode a child's position equals its description offset.
    fn detect_mode(&mut self, bones: &[RbSample]) -> bool {
        let mut local_votes = 0;
        let mut global_votes = 0;
        for b in bones {
            let Some(&i) = self.index_of.get(&(b.id & 0xffff)) else { continue };
            if self.parents[i].is_none() {
                continue;
            }
            let d = (Vec3::from_array(b.pos) - self.offsets[i]).length();
            if d < 0.01 {
                local_votes += 1;
            } else {
                global_votes += 1;
            }
        }
        let global = global_votes > local_votes;
        if self.global_mode != Some(global) {
            tracing::info!(
                "optitrack: 스켈레톤 '{}'은(는) 본 데이터를 {} 좌표로 보내요",
                self.name,
                if global { "글로벌" } else { "로컬" }
            );
            self.global_mode = Some(global);
        }
        global
    }

    fn pose(&mut self, bones: &[RbSample], out: &mut BodyPose) {
        let global = self.detect_mode(bones);
        self.valid.iter_mut().for_each(|v| *v = false);
        for b in bones {
            let Some(&i) = self.index_of.get(&(b.id & 0xffff)) else { continue };
            let t = Transform::new(
                natnet::pos(b.pos[0], b.pos[1], b.pos[2]),
                natnet::rot(b.rot[0], b.rot[1], b.rot[2], b.rot[3]),
            );
            self.locals[i] = t;
            self.valid[i] = b.tracked || !global;
        }
        if global {
            // Convert world transforms to parent-relative, parents first.
            let world: Vec<Transform> = self.locals.clone();
            for i in 0..self.locals.len() {
                if let Some(p) = self.parents[i] {
                    self.locals[i] = world[p].inverse().mul(&world[i]);
                }
            }
        }
        let valid = &self.valid;
        self.map.apply(&self.locals, |i| valid[i], &mut self.world, out);
    }
}

// Client

pub fn spawn(cfg: OptiTrackSettings, tx: Sender<SourceEvent>) -> SourceHandle {
    SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, cfg.clone()))
}

/// Lets each frame number through once and in order. UDP can deliver a frame late
/// (behind a newer one), and unicast delivers it on both sockets.
#[derive(Debug, Default)]
struct FrameOrder {
    /// Newest number passed on, and when.
    newest: Option<(i32, Instant)>,
    late: u64,
}

impl FrameOrder {
    /// A jump back further than this is Motive starting over (restart, take loop, seek),
    /// not a late packet: 1 s at 240 Hz.
    const RESTART: i64 = 240;

    fn accept(&mut self, number: i32, now: Instant) -> bool {
        if let Some((newest, at)) = self.newest {
            let back = newest as i64 - number as i64;
            let fresh = now.duration_since(at) < Duration::from_secs(1);
            if back == 0 || (back > 0 && back <= Self::RESTART && fresh) {
                if back > 0 {
                    self.late += 1;
                    if self.late == 1 || self.late % 1000 == 0 {
                        tracing::debug!("optitrack: 늦게 도착한 프레임 {}개를 버렸어요", self.late);
                    }
                }
                return false;
            }
        }
        self.newest = Some((number, now));
        true
    }
}

#[derive(Default)]
struct Shared {
    version: Option<Version>,
    model: ModelDef,
    model_at: Option<Instant>,
    skeletons: HashMap<i32, SkelRt>,
    unknown_skeleton: bool,
    last_frame: Option<Instant>,
    frames: u64,
    parse_errors: u64,
    order: FrameOrder,
}

fn data_socket(cfg: &OptiTrackSettings, local: Option<Ipv4Addr>) -> std::io::Result<UdpSocket> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Several NatNet clients on one PC can share the multicast port.
    sock.set_reuse_address(true)?;
    let _ = sock.set_recv_buffer_size(4 << 20);
    sock.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), cfg.data_port).into())?;
    if cfg.multicast {
        let group: Ipv4Addr = cfg
            .multicast_group
            .trim()
            .parse()
            .map_err(|_| std::io::Error::other("멀티캐스트 그룹 주소가 잘못됐어요"))?;
        sock.join_multicast_v4(&group, &local.unwrap_or(Ipv4Addr::UNSPECIFIED))?;
    }
    let s: UdpSocket = sock.into();
    s.set_read_timeout(Some(Duration::from_millis(100)))?;
    Ok(s)
}

/// Tells the data thread its run is over, also when the run ends in a panic. Without it
/// a restarted source would get every frame twice, from the old thread and the new one.
struct Running(Arc<AtomicBool>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

fn run(ctx: Ctx, cfg: OptiTrackSettings) -> Exit {
    let server: IpAddr = match cfg.server_ip.trim().parse() {
        Ok(ip) => ip,
        Err(_) => {
            ctx.status(LinkState::Error(format!("Motive IP '{}'가 올바르지 않아요", cfg.server_ip)), "");
            return Exit::Done;
        }
    };
    let local: Option<Ipv4Addr> = cfg.local_ip.trim().parse().ok();
    let server_cmd = SocketAddr::new(server, cfg.command_port);
    ctx.status(LinkState::Connecting, format!("{server_cmd}"));

    let cmd = match crate::udp::bind_listener(local.map(IpAddr::V4), 0) {
        Ok(s) => s,
        Err(e) => {
            ctx.status(LinkState::Error(format!("명령 소켓을 열지 못했어요: {e}")), "");
            return Exit::Done;
        }
    };
    let data = match data_socket(&cfg, local) {
        Ok(s) => Some(s),
        Err(e) if !cfg.multicast => {
            // Unicast frames also arrive on the command socket, so this is not fatal.
            tracing::warn!("optitrack: 데이터 포트 {}을(를) 쓸 수 없어서 명령 소켓으로 받아요 ({e})", cfg.data_port);
            None
        }
        Err(e) => {
            ctx.status(LinkState::Error(crate::udp::bind_hint(&e, cfg.data_port)), "multicast");
            return Exit::Done;
        }
    };

    let shared = Arc::new(Mutex::new(Shared::default()));
    let running = Running(Arc::new(AtomicBool::new(true)));
    let data_thread = data.and_then(|sock| {
        let ctx = ctx.clone();
        let shared = shared.clone();
        let fingers = cfg.fingers;
        let running = running.0.clone();
        std::thread::Builder::new()
            .name("orvit-natnet-data".into())
            .spawn(move || {
                let mut buf = vec![0u8; 65_536];
                while !ctx.stopped() && running.load(Ordering::Relaxed) {
                    match recv(&sock, &mut buf) {
                        Recv::Data(n, _) => handle_packet(&ctx, &buf[..n], &shared, fingers),
                        Recv::Idle => {}
                        // don't spin on a socket that keeps failing
                        Recv::Fatal(_) => std::thread::sleep(Duration::from_millis(50)),
                    }
                }
            })
            .ok()
    });

    let connect = connect_packet();
    let mut buf = vec![0u8; 65_536];
    let mut last_connect = Instant::now() - Duration::from_secs(10);
    let mut last_modeldef = Instant::now() - Duration::from_secs(10);
    let mut last_keepalive = Instant::now();
    let mut last_discovery = Instant::now();
    let mut connected = false;
    let started = Instant::now();

    while !ctx.stopped() {
        let now = Instant::now();
        let (has_version, has_model, unknown, last_frame) = {
            let s = shared.lock();
            (s.version.is_some(), s.model_at.is_some(), s.unknown_skeleton, s.last_frame)
        };
        if !has_version && now.duration_since(last_connect) >= Duration::from_secs(1) {
            last_connect = now;
            let _ = cmd.send_to(&connect, server_cmd);
        }
        let model_every = if has_model && !unknown { Duration::from_secs(30) } else { Duration::from_secs(2) };
        if has_version && now.duration_since(last_modeldef) >= model_every {
            last_modeldef = now;
            let _ = cmd.send_to(&command(NAT_REQUEST_MODELDEF), server_cmd);
        }
        if !cfg.multicast && now.duration_since(last_keepalive) >= Duration::from_secs(1) {
            last_keepalive = now;
            let _ = cmd.send_to(&command(NAT_KEEPALIVE), server_cmd);
        }

        let alive = last_frame.is_some_and(|t| now.duration_since(t) < Duration::from_secs(2));
        if alive != connected {
            connected = alive;
            if alive {
                ctx.status(
                    LinkState::Connected,
                    format!("{server} ({})", if cfg.multicast { "multicast" } else { "unicast" }),
                );
            } else {
                ctx.status(LinkState::Retrying, format!("{server}: 프레임 없음"));
                // Ask again for version/model; Motive may have restarted.
                shared.lock().version = None;
            }
        } else if !alive && now.duration_since(started) > Duration::from_secs(5) && last_frame.is_none() {
            let hint = if has_version {
                "연결됐지만 프레임이 없어요. Motive 스트리밍 설정을 확인해 주세요"
            } else {
                "Motive가 응답하지 않아요. IP와 방화벽을 확인해 주세요"
            };
            ctx.status(LinkState::Retrying, hint);
        }

        if now.duration_since(last_discovery) >= Duration::from_secs(1) {
            last_discovery = now;
            let s = shared.lock();
            let subjects = s
                .model
                .skeletons
                .iter()
                .map(|d| Discovered {
                    id: d.id as u32,
                    name: d.name.clone(),
                    detail: s
                        .skeletons
                        .get(&d.id)
                        .map(|k| format!("본 {}개", k.map.structure().len()))
                        .unwrap_or_default(),
                })
                .collect();
            let props = s
                .model
                .rigid_bodies
                .iter()
                .map(|(id, name)| Discovered { id: *id as u32, name: name.clone(), detail: String::new() })
                .collect();
            drop(s);
            ctx.emit(SourceEvent::Discovered {
                source: NAME,
                kind: DiscoveredKind::Subjects(Backend::OptiTrack),
                items: subjects,
            });
            ctx.emit(SourceEvent::Discovered {
                source: NAME,
                kind: DiscoveredKind::Props(Backend::OptiTrack),
                items: props,
            });
        }

        match recv(&cmd, &mut buf) {
            Recv::Data(n, from) if from.ip() == server => handle_packet(&ctx, &buf[..n], &shared, cfg.fingers),
            Recv::Data(..) | Recv::Idle => {}
            Recv::Fatal(_) => std::thread::sleep(Duration::from_millis(50)),
        }
        // The data thread only ends early by panicking on a packet; in multicast mode no
        // frame would arrive any more. Start over.
        if data_thread.as_ref().is_some_and(|t| t.is_finished()) && !ctx.stopped() {
            tracing::error!("optitrack: 데이터 수신 스레드가 비정상 종료했어요");
            ctx.status(LinkState::Error("데이터 수신이 멈췄어요".into()), "");
            return Exit::Retry;
        }
    }
    drop(running);
    if let Some(t) = data_thread {
        let _ = t.join();
    }
    Exit::Done
}

fn handle_packet(ctx: &Ctx, pkt: &[u8], shared: &Mutex<Shared>, fingers: bool) {
    if pkt.len() < 4 {
        return;
    }
    let id = u16::from_le_bytes([pkt[0], pkt[1]]);
    let payload = &pkt[4..];
    match id {
        NAT_SERVERINFO => {
            if payload.len() >= 264 {
                let v = Version { major: payload[260], minor: payload[261] };
                let name_end = payload[..256].iter().position(|&c| c == 0).unwrap_or(256);
                let app = String::from_utf8_lossy(&payload[..name_end]).into_owned();
                let mut s = shared.lock();
                if s.version != Some(v) {
                    tracing::info!(
                        "optitrack: {app} {}.{}.{}.{}, NatNet {}.{}",
                        payload[256],
                        payload[257],
                        payload[258],
                        payload[259],
                        v.major,
                        v.minor
                    );
                }
                s.version = Some(v);
            }
        }
        NAT_MODELDEF => {
            let mut s = shared.lock();
            let Some(v) = s.version else { return };
            match parse_modeldef(payload, v) {
                Ok(m) => {
                    if m != s.model {
                        tracing::info!(
                            "optitrack: 스켈레톤 {}개 {:?}, 리지드 바디 {}개",
                            m.skeletons.len(),
                            m.skeletons.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(),
                            m.rigid_bodies.len()
                        );
                        s.skeletons = m.skeletons.iter().map(|d| (d.id, SkelRt::new(d, fingers))).collect();
                        s.model = m;
                    }
                    s.model_at = Some(Instant::now());
                    s.unknown_skeleton = false;
                }
                Err(e) => tracing::warn!("optitrack: 데이터 정의를 읽지 못했어요: {e}"),
            }
        }
        NAT_FRAMEOFDATA => {
            let mut s = shared.lock();
            let Some(v) = s.version else { return };
            let frame = match parse_frame(payload, v) {
                Ok(f) => f,
                Err(e) => {
                    s.parse_errors += 1;
                    if s.parse_errors == 1 || s.parse_errors % 1000 == 0 {
                        tracing::warn!("optitrack: 읽지 못한 프레임 {}개: {e}", s.parse_errors);
                    }
                    return;
                }
            };
            let now = Instant::now();
            if !s.order.accept(frame.number, now) {
                return;
            }
            s.last_frame = Some(now);
            s.frames += 1;
            for rb in &frame.rigid_bodies {
                ctx.emit(SourceEvent::Prop {
                    source: PropSourceId { backend: Backend::OptiTrack, id: rb.id as u32 },
                    sample: PropSample {
                        pos: natnet::pos(rb.pos[0], rb.pos[1], rb.pos[2]),
                        rot: natnet::rot(rb.rot[0], rb.rot[1], rb.rot[2], rb.rot[3]),
                        tracked: rb.tracked,
                    },
                    at: now,
                });
            }
            let mut pose = BodyPose::default();
            for (sid, bones) in &frame.skeletons {
                match s.skeletons.get_mut(sid) {
                    Some(k) => {
                        k.pose(bones, &mut pose);
                        if !pose.mask.is_empty() {
                            ctx.emit(SourceEvent::Body {
                                subject: SubjectId { backend: Backend::OptiTrack, id: *sid as u32 },
                                pose: Box::new(pose),
                                at: now,
                            });
                        }
                    }
                    None => s.unknown_skeleton = true,
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    fn rb(out: &mut Vec<u8>, id: i32, pos: [f32; 3], rot: [f32; 4]) {
        out.extend_from_slice(&id.to_le_bytes());
        for v in pos.iter().chain(rot.iter()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&0.001f32.to_le_bytes());
        out.extend_from_slice(&1i16.to_le_bytes());
    }

    /// Builds a frame: one marker set, one rigid body, one skeleton with 3 bones.
    fn frame(v: Version) -> Vec<u8> {
        let sized = v.has_sizes();
        let mut p = Vec::new();
        p.extend_from_slice(&42i32.to_le_bytes());
        // marker sets
        let mut ms = Vec::new();
        ms.extend_from_slice(b"all\0");
        ms.extend_from_slice(&2i32.to_le_bytes());
        ms.extend_from_slice(&[0u8; 24]);
        p.extend_from_slice(&1i32.to_le_bytes());
        if sized {
            p.extend_from_slice(&(ms.len() as i32).to_le_bytes());
        }
        p.extend_from_slice(&ms);
        // legacy markers
        p.extend_from_slice(&1i32.to_le_bytes());
        if sized {
            p.extend_from_slice(&12i32.to_le_bytes());
        }
        p.extend_from_slice(&[0u8; 12]);
        // rigid bodies
        let mut rbs = Vec::new();
        rb(&mut rbs, 7, [1.0, 2.0, 3.0], [0.0, 0.0, 0.0, 1.0]);
        p.extend_from_slice(&1i32.to_le_bytes());
        if sized {
            p.extend_from_slice(&(rbs.len() as i32).to_le_bytes());
        }
        p.extend_from_slice(&rbs);
        // skeletons
        let mut sk = Vec::new();
        sk.extend_from_slice(&3i32.to_le_bytes());
        sk.extend_from_slice(&3i32.to_le_bytes());
        rb(&mut sk, (3 << 16) | 1, [0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
        rb(&mut sk, (3 << 16) | 2, [0.0, 0.1, 0.0], [0.0, 0.0, 0.0, 1.0]);
        rb(&mut sk, (3 << 16) | 3, [0.0, 0.2, 0.0], [0.0, 0.0, 0.0, 1.0]);
        p.extend_from_slice(&1i32.to_le_bytes());
        if sized {
            p.extend_from_slice(&(sk.len() as i32).to_le_bytes());
        }
        p.extend_from_slice(&sk);
        // trailing data we don't parse
        p.extend_from_slice(&[0u8; 40]);
        p
    }

    #[test]
    fn frame_3x_4_0_and_4_1() {
        for v in [
            Version { major: 3, minor: 1 },
            Version { major: 4, minor: 0 },
            Version { major: 4, minor: 1 },
            Version { major: 4, minor: 2 },
        ] {
            let f = parse_frame(&frame(v), v).unwrap_or_else(|e| panic!("{v:?}: {e}"));
            assert_eq!(f.number, 42);
            assert_eq!(f.rigid_bodies.len(), 1);
            assert_eq!(f.rigid_bodies[0].pos, [1.0, 2.0, 3.0]);
            assert!(f.rigid_bodies[0].tracked);
            assert_eq!(f.skeletons.len(), 1);
            assert_eq!(f.skeletons[0].1.len(), 3);
            assert_eq!(f.skeletons[0].1[2].id & 0xffff, 3);
        }
    }

    #[test]
    fn wrong_version_does_not_panic() {
        let p = frame(Version { major: 4, minor: 1 });
        let _ = parse_frame(&p, Version { major: 3, minor: 0 });
        for cut in 0..p.len() {
            let _ = parse_frame(&p[..cut], Version { major: 4, minor: 1 });
        }
    }

    fn rb_desc(out: &mut Vec<u8>, v: Version, name: &str, id: i32, parent: i32, off: [f32; 3]) {
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&parent.to_le_bytes());
        for x in off {
            out.extend_from_slice(&x.to_le_bytes());
        }
        if v.major > 4 || (v.major == 4 && v.minor >= 2) {
            for x in [0.0f32, 0.0, 0.0, 1.0] {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        // two markers
        out.extend_from_slice(&2i32.to_le_bytes());
        out.extend_from_slice(&[0u8; 24]);
        out.extend_from_slice(&[0u8; 8]);
        if v.major >= 4 {
            out.extend_from_slice(b"m1\0m2\0");
        }
    }

    fn modeldef(v: Version) -> Vec<u8> {
        let sized = v.has_sizes();
        let mut p = Vec::new();
        p.extend_from_slice(&3i32.to_le_bytes());
        let mut push = |ty: i32, body: Vec<u8>| {
            p.extend_from_slice(&ty.to_le_bytes());
            if sized {
                p.extend_from_slice(&(body.len() as i32).to_le_bytes());
            }
            p.extend_from_slice(&body);
        };
        // A standalone rigid body first, so its marker block has to be skipped
        let mut b = Vec::new();
        rb_desc(&mut b, v, "Sword", 7, -1, [0.0; 3]);
        push(1, b);
        // A camera description in the middle.
        let mut c = Vec::new();
        c.extend_from_slice(b"Cam1\0");
        c.extend_from_slice(&[0u8; 28]);
        push(5, c);
        let mut sk = Vec::new();
        sk.extend_from_slice(b"Bob\0");
        sk.extend_from_slice(&3i32.to_le_bytes());
        sk.extend_from_slice(&3i32.to_le_bytes());
        rb_desc(&mut sk, v, "Bob_Hip", 1, 0, [0.0, 1.0, 0.0]);
        rb_desc(&mut sk, v, "Bob_Ab", 2, 1, [0.0, 0.1, 0.0]);
        rb_desc(&mut sk, v, "Bob_Chest", 3, 2, [0.0, 0.2, 0.0]);
        push(2, sk);
        p
    }

    #[test]
    fn modeldef_all_versions() {
        for v in [
            Version { major: 3, minor: 1 },
            Version { major: 4, minor: 0 },
            Version { major: 4, minor: 1 },
            Version { major: 4, minor: 2 },
        ] {
            let m = parse_modeldef(&modeldef(v), v).unwrap_or_else(|e| panic!("{v:?}: {e}"));
            assert_eq!(m.rigid_bodies, vec![(7, "Sword".to_string())], "{v:?}");
            assert_eq!(m.skeletons.len(), 1);
            assert_eq!(m.skeletons[0].name, "Bob");
            assert_eq!(m.skeletons[0].bones[2].parent, 2);
            assert_eq!(m.skeletons[0].bones[1].offset, [0.0, 0.1, 0.0]);
        }
    }

    #[test]
    fn custom_skeleton_name_maps_bones() {
        let v = Version { major: 4, minor: 1 };
        let m = parse_modeldef(&modeldef(v), v).unwrap();
        let mut k = SkelRt::new(&m.skeletons[0], false);
        let f = parse_frame(&frame(v), v).unwrap();
        let mut pose = BodyPose::default();
        k.pose(&f.skeletons[0].1, &mut pose);
        assert_eq!(k.global_mode, Some(false));
        use orvit_vmc::HumanBone::*;
        assert!(pose.mask.contains(Hips) && pose.mask.contains(Spine) && pose.mask.contains(Chest));
        assert!((pose.get(Chest).unwrap().pos - Vec3::new(0.0, 0.2, 0.0)).length() < 1e-5);
    }

    #[test]
    fn global_mode_is_converted_to_local() {
        let v = Version { major: 4, minor: 1 };
        let m = parse_modeldef(&modeldef(v), v).unwrap();
        let mut k = SkelRt::new(&m.skeletons[0], false);
        let r = Quat::from_rotation_y(0.5);
        // Hip at (0,1,0) rotated; Ab 0.1 above, Chest 0.2 above Ab, in world space.
        let sample = |id: i32, p: Vec3| RbSample {
            id: (3 << 16) | id,
            pos: p.to_array(),
            rot: [r.x, r.y, r.z, r.w],
            tracked: true,
        };
        let bones = [
            sample(1, Vec3::new(0.0, 1.0, 0.0)),
            sample(2, Vec3::new(0.0, 1.1, 0.0)),
            sample(3, Vec3::new(0.0, 1.3, 0.0)),
        ];
        let mut pose = BodyPose::default();
        k.pose(&bones, &mut pose);
        assert_eq!(k.global_mode, Some(true));
        use orvit_vmc::HumanBone::*;
        let chest = pose.get(Chest).unwrap();
        assert!(chest.rot.dot(Quat::IDENTITY).abs() > 0.9999, "local rotation is identity");
        assert!((chest.pos.length() - 0.2).abs() < 1e-4);
    }

    #[test]
    fn late_and_repeated_frames_are_dropped() {
        let t = Instant::now();
        let mut o = FrameOrder::default();
        let got: Vec<i32> =
            [5000, 5002, 5001, 5002, 5003, 4999, 5004].into_iter().filter(|&n| o.accept(n, t)).collect();
        assert_eq!(got, [5000, 5002, 5003, 5004]);
        // Motive started over: numbers jump far back
        assert!(o.accept(3, t));
        assert!(o.accept(4, t));
        // a short step back after a long silence is a new stream too
        assert!(o.accept(2, t + Duration::from_secs(2)));
    }

    /// Frames 42, 44, 43, 44: only 42 and 44 reach the engine.
    #[test]
    fn out_of_order_frames_never_reach_the_engine() {
        let v = Version { major: 4, minor: 1 };
        let (tx, rx) = crossbeam_channel::unbounded();
        let (ctx, _stop) = Ctx::new(NAME, tx);
        let shared = Mutex::new(Shared::default());
        let packet = |id: u16, payload: &[u8]| {
            let mut p = id.to_le_bytes().to_vec();
            p.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            p.extend_from_slice(payload);
            p
        };
        let mut info = vec![0u8; 264];
        info[260] = v.major;
        info[261] = v.minor;
        handle_packet(&ctx, &packet(NAT_SERVERINFO, &info), &shared, false);
        handle_packet(&ctx, &packet(NAT_MODELDEF, &modeldef(v)), &shared, false);
        for n in [42i32, 44, 43, 44] {
            let mut f = frame(v);
            f[..4].copy_from_slice(&n.to_le_bytes());
            handle_packet(&ctx, &packet(NAT_FRAMEOFDATA, &f), &shared, false);
        }
        let bodies = rx.try_iter().filter(|e| matches!(e, SourceEvent::Body { .. })).count();
        assert_eq!(bodies, 2);
        assert_eq!(shared.lock().order.late, 1);
    }

    #[test]
    fn connect_packet_layout() {
        let p = connect_packet();
        assert_eq!(u16::from_le_bytes([p[0], p[1]]), NAT_CONNECT);
        assert_eq!(u16::from_le_bytes([p[2], p[3]]) as usize, p.len() - 4);
        assert_eq!(&p[4..8], b"Ping");
        assert_eq!(&p[4 + 265..4 + 269], &[0, 0, 0, 0]);
    }
}
