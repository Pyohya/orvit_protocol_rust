//! Vicon (Shogun / Nexus / Tracker) through the DataStream SDK C API
//! (`ViconDataStreamSDK_C.dll`).
//!
//! Uses segment *local* transforms; global ones aren't parent-relative. Stream mode values
//! follow the SDK (ClientPull 0, PreFetch 1, ServerPush 2), `Client_Connect` returns a
//! result code (Success = 2), and output structs are 1-byte packed as in `CTypeDefs.h`.

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use orvit_core::config::{ViconSettings, ViconStreamMode};
use orvit_core::frame::{Backend, BodyPose, Discovered, DiscoveredKind, LinkState, SourceEvent, SubjectId};
use orvit_core::math::{Transform, vicon};
use orvit_core::skeleton::{MapOptions, SkeletonMap, SourceBone, base_name, infer_human_bone};

use crate::{Ctx, SourceHandle};

pub const NAME: &str = "vicon";

const SUCCESS: c_int = 2;
const NOT_CONNECTED: c_int = 9;
const NO_FRAME: c_int = 10;

#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct OutCount {
    result: c_int,
    count: c_uint,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct OutTranslation {
    result: c_int,
    t: [f64; 3],
    occluded: c_int,
}

#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct OutRotation {
    result: c_int,
    q: [f64; 4],
    occluded: c_int,
}

const _: () = assert!(std::mem::size_of::<OutTranslation>() == 32);
const _: () = assert!(std::mem::size_of::<OutRotation>() == 40);

type Client = c_void;

struct Api {
    _lib: libloading::Library,
    create: unsafe extern "C" fn() -> *mut Client,
    destroy: unsafe extern "C" fn(*mut Client),
    connect: unsafe extern "C" fn(*mut Client, *const c_char) -> c_int,
    disconnect: unsafe extern "C" fn(*mut Client) -> c_int,
    is_connected: unsafe extern "C" fn(*mut Client) -> c_int,
    set_stream_mode: unsafe extern "C" fn(*mut Client, c_int) -> c_int,
    enable_segments: unsafe extern "C" fn(*mut Client) -> c_int,
    get_frame: unsafe extern "C" fn(*mut Client) -> c_int,
    frame_number: unsafe extern "C" fn(*mut Client, *mut OutCount),
    subject_count: unsafe extern "C" fn(*mut Client, *mut OutCount),
    subject_name: unsafe extern "C" fn(*mut Client, c_uint, c_int, *mut c_char) -> c_int,
    segment_count: unsafe extern "C" fn(*mut Client, *const c_char, *mut OutCount),
    segment_name: unsafe extern "C" fn(*mut Client, *const c_char, c_uint, c_int, *mut c_char) -> c_int,
    segment_parent: unsafe extern "C" fn(*mut Client, *const c_char, *const c_char, c_int, *mut c_char) -> c_int,
    local_t: unsafe extern "C" fn(*mut Client, *const c_char, *const c_char, *mut OutTranslation),
    local_r: unsafe extern "C" fn(*mut Client, *const c_char, *const c_char, *mut OutRotation),
}

impl Api {
    unsafe fn load(path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        let lib = unsafe {
            libloading::os::windows::Library::load_with_flags(
                path,
                libloading::os::windows::LOAD_WITH_ALTERED_SEARCH_PATH,
            )
            .map(libloading::Library::from)
        };
        #[cfg(not(windows))]
        let lib = unsafe { libloading::Library::new(path) };
        let lib = lib.map_err(|e| format!("{}: {e}", path.display()))?;
        macro_rules! sym {
            ($name:literal) => {
                unsafe { *lib.get($name.as_bytes()).map_err(|e| format!("{}: {e}", $name))? }
            };
        }
        Ok(Self {
            create: sym!("Client_Create"),
            destroy: sym!("Client_Destroy"),
            connect: sym!("Client_Connect"),
            disconnect: sym!("Client_Disconnect"),
            is_connected: sym!("Client_IsConnected"),
            set_stream_mode: sym!("Client_SetStreamMode"),
            enable_segments: sym!("Client_EnableSegmentData"),
            get_frame: sym!("Client_GetFrame"),
            frame_number: sym!("Client_GetFrameNumber"),
            subject_count: sym!("Client_GetSubjectCount"),
            subject_name: sym!("Client_GetSubjectName"),
            segment_count: sym!("Client_GetSegmentCount"),
            segment_name: sym!("Client_GetSegmentName"),
            segment_parent: sym!("Client_GetSegmentParentName"),
            local_t: sym!("Client_GetSegmentLocalTranslation"),
            local_r: sym!("Client_GetSegmentLocalRotationQuaternion"),
            _lib: lib,
        })
    }
}

fn candidates(dir: &str, data_dir: &Path) -> Vec<PathBuf> {
    let file = "ViconDataStreamSDK_C.dll";
    let mut out = Vec::new();
    if !dir.trim().is_empty() {
        let p = PathBuf::from(dir.trim());
        out.push(if p.is_dir() { p.join(file) } else { p });
    }
    let mut roots = vec![data_dir.join("sdk").join("vicon")];
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        roots.push(d.to_path_buf());
        roots.push(d.join("sdk").join("vicon"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join("sdk").join("vicon"));
    }
    roots.push(PathBuf::from(r"C:\Program Files\Vicon\DataStream SDK\Win64\C"));
    roots.push(PathBuf::from(r"C:\Program Files\Vicon\DataStream SDK\Win64\CPP"));
    for r in roots {
        out.push(r.join(file));
    }
    out
}

/// Owns a native client; destroyed on drop (after disconnecting).
struct Session<'a> {
    api: &'a Api,
    client: *mut Client,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.disconnect)(self.client);
            (self.api.destroy)(self.client);
        }
    }
}

fn read_str(f: impl FnOnce(c_int, *mut c_char) -> c_int) -> Option<String> {
    let mut buf = [0 as c_char; 256];
    if f(buf.len() as c_int, buf.as_mut_ptr()) != SUCCESS {
        return None;
    }
    let bytes: Vec<u8> = buf.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

struct Subject {
    id: u32,
    name: CString,
    segments: Vec<CString>,
    map: SkeletonMap,
    locals: Vec<Transform>,
    valid: Vec<bool>,
    world: Vec<Transform>,
}

impl Session<'_> {
    fn frame_number(&self) -> Option<u32> {
        let mut o = OutCount::default();
        unsafe { (self.api.frame_number)(self.client, &mut o) };
        let r = o.result;
        (r == SUCCESS).then_some(o.count)
    }

    fn subjects(&self) -> Vec<String> {
        let mut o = OutCount::default();
        unsafe { (self.api.subject_count)(self.client, &mut o) };
        if { o.result } != SUCCESS {
            return Vec::new();
        }
        (0..o.count).filter_map(|i| read_str(|n, b| unsafe { (self.api.subject_name)(self.client, i, n, b) })).collect()
    }

    fn build_subject(&self, id: u32, name: &str, fingers: bool) -> Option<Subject> {
        let cname = CString::new(name).ok()?;
        let mut o = OutCount::default();
        unsafe { (self.api.segment_count)(self.client, cname.as_ptr(), &mut o) };
        if { o.result } != SUCCESS || o.count == 0 {
            return None;
        }
        let names: Vec<String> = (0..o.count)
            .filter_map(|i| read_str(|n, b| unsafe { (self.api.segment_name)(self.client, cname.as_ptr(), i, n, b) }))
            .collect();
        let bones: Vec<SourceBone> = names
            .iter()
            .map(|seg| {
                let cseg = CString::new(seg.as_str()).unwrap_or_default();
                let parent = read_str(|n, b| unsafe {
                    (self.api.segment_parent)(self.client, cname.as_ptr(), cseg.as_ptr(), n, b)
                })
                .and_then(|p| names.iter().position(|x| *x == p));
                SourceBone { name: base_name(seg, Some(name)).to_string(), parent }
            })
            .collect();
        let map = SkeletonMap::build(&bones, MapOptions { hips_is_world: false, fingers }, |_, n| infer_human_bone(n));
        if map.structure().len() < 5 {
            return None;
        }
        let n = names.len();
        Some(Subject {
            id,
            name: cname,
            segments: names.iter().map(|s| CString::new(s.as_str()).unwrap_or_default()).collect(),
            map,
            locals: vec![Transform::IDENTITY; n],
            valid: vec![false; n],
            world: Vec::with_capacity(n),
        })
    }

    fn sample(&self, s: &mut Subject, out: &mut BodyPose) {
        for (i, seg) in s.segments.iter().enumerate() {
            let mut t = OutTranslation::default();
            let mut r = OutRotation::default();
            unsafe {
                (self.api.local_t)(self.client, s.name.as_ptr(), seg.as_ptr(), &mut t);
                (self.api.local_r)(self.client, s.name.as_ptr(), seg.as_ptr(), &mut r);
            }
            let (tr, rr, to, ro) = ({ t.result }, { r.result }, { t.occluded }, { r.occluded });
            let ok = tr == SUCCESS && rr == SUCCESS && !(to != 0 && ro != 0);
            s.valid[i] = ok;
            if ok {
                let (tv, rv) = (t.t, r.q);
                s.locals[i] = Transform::new(vicon::pos(tv), vicon::rot(rv));
            }
        }
        let valid = &s.valid;
        s.map.apply(&s.locals, |i| valid[i], &mut s.world, out);
    }
}

pub fn spawn(cfg: ViconSettings, data_dir: PathBuf, tx: Sender<SourceEvent>) -> SourceHandle {
    SourceHandle::spawn(NAME, tx, move |ctx| {
        run(ctx, cfg.clone(), data_dir.clone());
        crate::Exit::Done
    })
}

fn run(ctx: Ctx, cfg: ViconSettings, data_dir: PathBuf) {
    let paths = candidates(&cfg.dll_dir, &data_dir);
    let Some(path) = paths.iter().find(|p| p.is_file()) else {
        ctx.status(LinkState::Error("ViconDataStreamSDK_C.dll을 찾지 못했어요 (SDK 폴더를 지정해 주세요)".into()), "");
        return;
    };
    // Each start loads its own handle; the SDK has no global thread state to keep alive.
    let api = match unsafe { Api::load(path) } {
        Ok(a) => a,
        Err(e) => {
            ctx.status(LinkState::Error(e), "");
            return;
        }
    };
    let host = format!("{}:{}", cfg.server_ip.trim(), cfg.port);
    let chost = CString::new(host.clone()).unwrap_or_default();
    let filters: Vec<String> =
        cfg.subject_filter.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    let mode = match cfg.stream_mode {
        ViconStreamMode::ClientPull => 0,
        ViconStreamMode::ClientPullPreFetch => 1,
        ViconStreamMode::ServerPush => 2,
    };

    let mut backoff = Duration::from_secs(1);
    let mut ids: HashMap<String, u32> = HashMap::new();
    'connect: while !ctx.stopped() {
        ctx.status(LinkState::Connecting, host.clone());
        let session = Session { api: &api, client: unsafe { (api.create)() } };
        if session.client.is_null() {
            ctx.status(LinkState::Error("Client_Create 실패".into()), "");
            return;
        }
        // Connect blocks until it succeeds or times out inside the SDK.
        let r = unsafe { (api.connect)(session.client, chost.as_ptr()) };
        let connected = r == SUCCESS || unsafe { (api.is_connected)(session.client) } != 0;
        if !connected {
            drop(session);
            ctx.status(LinkState::Retrying, format!("{host}: 연결 실패 (코드 {r})"));
            if !ctx.sleep(backoff) {
                return;
            }
            backoff = (backoff * 2).min(Duration::from_secs(10));
            continue;
        }
        backoff = Duration::from_secs(1);
        unsafe {
            (api.set_stream_mode)(session.client, mode);
            (api.enable_segments)(session.client);
        }
        ctx.status(LinkState::Connected, host.clone());

        let mut subjects: HashMap<String, Subject> = HashMap::new();
        let mut last_number = None;
        let mut last_scan = Instant::now() - Duration::from_secs(10);
        let mut last_frame_at = Instant::now();
        let mut pose = BodyPose::default();
        while !ctx.stopped() {
            let r = unsafe { (api.get_frame)(session.client) };
            if r == NOT_CONNECTED {
                ctx.status(LinkState::Retrying, format!("{host}: 연결 끊김"));
                continue 'connect;
            }
            if r != SUCCESS {
                if r != NO_FRAME {
                    tracing::debug!("vicon: GetFrame 결과 {r}");
                }
                if last_frame_at.elapsed() > Duration::from_secs(5) {
                    ctx.status(LinkState::Retrying, format!("{host}: 프레임 없음"));
                    continue 'connect;
                }
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let n = session.frame_number();
            if n.is_some() && n == last_number {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            last_number = n;
            last_frame_at = Instant::now();
            let now = last_frame_at;

            // Subject list changes rarely; rescan every couple of seconds.
            if now.duration_since(last_scan) > Duration::from_secs(2) {
                last_scan = now;
                let names: Vec<String> = session
                    .subjects()
                    .into_iter()
                    .filter(|n| filters.is_empty() || filters.iter().any(|f| n.to_lowercase().contains(f)))
                    .collect();
                subjects.retain(|k, _| names.contains(k));
                for name in &names {
                    let next = ids.len() as u32;
                    let id = *ids.entry(name.clone()).or_insert(next);
                    if !subjects.contains_key(name)
                        && let Some(s) = session.build_subject(id, name, cfg.fingers)
                    {
                        tracing::info!(
                            "vicon: 서브젝트 '{name}'에서 휴머노이드 본 {}개를 찾았어요",
                            s.map.structure().len()
                        );
                        subjects.insert(name.clone(), s);
                    }
                }
                let items = names
                    .iter()
                    .map(|n| Discovered {
                        id: ids[n],
                        name: n.clone(),
                        detail: subjects
                            .get(n)
                            .map(|s| format!("{} bones", s.map.structure().len()))
                            .unwrap_or_else(|| "휴머노이드 아님".into()),
                    })
                    .collect();
                ctx.emit(SourceEvent::Discovered {
                    source: NAME,
                    kind: DiscoveredKind::Subjects(Backend::Vicon),
                    items,
                });
            }

            for s in subjects.values_mut() {
                session.sample(s, &mut pose);
                if !pose.mask.is_empty() {
                    ctx.emit(SourceEvent::Body {
                        subject: SubjectId { backend: Backend::Vicon, id: s.id },
                        pose: Box::new(pose),
                        at: now,
                    });
                }
            }
            if mode == 0 {
                // Client pull: don't spin faster than ~1 kHz.
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        break;
    }
}
