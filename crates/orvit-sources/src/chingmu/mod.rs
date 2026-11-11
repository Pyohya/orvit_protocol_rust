//! ChingMu (CMAvatar / CMTracker) over VRPN via `CMVrpn.dll`.
//!
//! One thread polls every human at the configured rate. The old app ran one Electron
//! worker process per human plus a discovery process and probe child processes; a single
//! loop is simpler and lets Goldilocks see every performer for cross-human contacts.

pub mod bonemap;
pub mod ffi;
pub mod goldilocks;

use std::collections::HashMap;
use std::ffi::CString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use orvit_core::config::ChingMuSettings;
use orvit_core::frame::{
    Backend, BodyPose, Discovered, DiscoveredKind, LinkState, PropSample, PropSourceId, SourceEvent, SubjectId,
};
use orvit_core::math::{Transform, chingmu};
use orvit_core::skeleton::{MapOptions, SkeletonMap, SourceBone, base_name, infer_human_bone};
use orvit_vmc::HumanBone;

use self::ffi::{Api, MAX_BONES, PoseBuffers, SENSOR_BASE};
use self::goldilocks::{Goldilocks, RawSkeleton};
use crate::{Ctx, Exit, SourceHandle};

pub const NAME: &str = "chingmu";

/// Extra inputs the ChingMu source needs besides its settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChingMuParams {
    /// Tracker ids used by props.
    pub prop_ids: Vec<u32>,
    /// Where bone map caches live.
    pub data_dir: PathBuf,
}

pub fn spawn(cfg: ChingMuSettings, params: ChingMuParams, tx: Sender<SourceEvent>) -> SourceHandle {
    SourceHandle::spawn(NAME, tx, move |ctx| {
        run(ctx, cfg.clone(), params.clone());
        Exit::Done
    })
}

pub fn address(prefix: &str, ip: &str, port: u16) -> String {
    format!("{prefix}@{}:{port}", ip.trim())
}

/// Child offsets come in model units; pick a power of ten that makes limbs ~30 cm.
fn estimate_scale(lengths: &mut [f64]) -> Option<f64> {
    if lengths.len() < 4 {
        return None;
    }
    lengths.sort_by(|a, b| a.total_cmp(b));
    let median = lengths[lengths.len() / 2];
    if median.is_nan() || median <= 0.0 {
        return None;
    }
    if (50.0..=2000.0).contains(&median) {
        return Some(1.0);
    }
    let exp = (300.0 / median).log10().round().clamp(-3.0, 4.0);
    Some(10f64.powf(exp))
}

struct Human {
    id: u32,
    name: String,
    map: Option<SkeletonMap>,
    map_gen: u64,
    hips: Option<usize>,
    /// Child-offset multiplier to millimetres; `None` until estimated.
    scale: Option<f64>,
    frame: i32,
    last_ok: Option<Instant>,
    first_seen: Instant,
    cache_tried: bool,
    locals: Vec<Transform>,
    world: Vec<Transform>,
    gold: Goldilocks,
    raw: Option<RawSkeleton>,
    /// This tick's mapped pose, held back for Goldilocks.
    pose: BodyPose,
    tick_ok: bool,
}

impl Human {
    fn new(id: u32) -> Self {
        Self {
            id,
            name: String::new(),
            map: None,
            map_gen: u64::MAX,
            hips: None,
            scale: None,
            frame: 0,
            last_ok: None,
            first_seen: Instant::now(),
            cache_tried: false,
            locals: vec![Transform::IDENTITY; MAX_BONES],
            world: Vec::with_capacity(MAX_BONES),
            gold: Goldilocks::default(),
            raw: None,
            pose: BodyPose::default(),
            tick_ok: false,
        }
    }

    fn active(&self, now: Instant) -> bool {
        self.last_ok.is_some_and(|t| now.duration_since(t) < Duration::from_secs(3))
    }

    fn set_map(&mut self, bones: &[SourceBone], fingers: bool) {
        let map = SkeletonMap::build(bones, MapOptions { hips_is_world: true, fingers }, |_, n| infer_human_bone(n));
        self.hips = map.source_index(HumanBone::Hips);
        self.scale = None;
        self.map = (map.structure().len() >= 8).then_some(map);
        self.gold = Goldilocks::default();
    }
}

/// Bones for `human` from the live hierarchy, indexed by `sensor - base`.
fn bones_from_hierarchy(h: &ffi::Hierarchy, human: u32) -> (Vec<SourceBone>, String, usize) {
    let base = SENSOR_BASE + human as i32 * MAX_BONES as i32;
    let mut bones = vec![SourceBone { name: String::new(), parent: None }; MAX_BONES];
    let mut named = 0;
    let mut avatar = String::new();
    for (&sensor, (parent, name)) in h.bones.range(base..base + MAX_BONES as i32) {
        let i = (sensor - base) as usize;
        if i == 0 && avatar.is_empty() {
            avatar = name.split(':').next().unwrap_or("").to_string();
        }
        let p = parent - base;
        bones[i] = SourceBone {
            name: base_name(name, None).to_string(),
            parent: (0..MAX_BONES as i32).contains(&p).then_some(p as usize),
        };
        if !name.is_empty() {
            named += 1;
        }
    }
    (bones, avatar, named)
}

fn run(ctx: Ctx, cfg: ChingMuSettings, params: ChingMuParams) {
    let candidates = ffi::candidates(&cfg.dll_path, &params.data_dir);
    let api = match Api::get(&candidates) {
        Ok(a) => a,
        Err(e) => {
            ctx.status(LinkState::Error(e), "");
            return;
        }
    };
    if !cfg.dll_path.trim().is_empty()
        && !api.path.ends_with(cfg.dll_path.trim())
        && std::path::Path::new(cfg.dll_path.trim()).is_file()
    {
        tracing::warn!(
            "chingmu: 이미 {}을(를) 쓰고 있어요. DLL을 바꾸려면 앱을 다시 시작해 주세요",
            api.path.display()
        );
    }
    api.ensure_started(cfg.dll_log);

    let prefix = cfg.server.prefix();
    let host = address(prefix, &cfg.server_ip, cfg.port);
    let addr = CString::new(host.clone()).unwrap_or_default();
    let skel_addr = CString::new(address(prefix, &cfg.server_ip, cfg.skeleton_port)).unwrap_or_default();
    let use_gold = cfg.goldilocks.enabled && api.has_skeleton();
    if cfg.goldilocks.enabled && !api.has_skeleton() {
        tracing::warn!("chingmu: 이 CMVrpn.dll에는 원본 스켈레톤 함수가 없어서 Goldilocks를 꺼요");
    }

    ctx.status(LinkState::Connecting, host.clone());
    if !api.connect(&addr) {
        tracing::warn!("chingmu: 아직 {host}에 연결되지 않아요. 계속 다시 시도해요");
    }
    if use_gold && skel_addr != addr {
        api.connect(&skel_addr);
    }
    let mut registered = api.register_hierarchy(&addr);
    if !registered {
        tracing::warn!("chingmu: 계층 구조 콜백을 아직 등록하지 못했어요. 다시 시도해요");
    }

    let interval = Duration::from_secs_f64(1.0 / cfg.fps.clamp(1.0, 1000.0) as f64);
    let bonemap_dir = params.data_dir.join("boneMaps");
    let mut humans: HashMap<u32, Human> = HashMap::new();
    let mut probe = 0u32;
    let mut buf = PoseBuffers::default();
    let mut raw_buf = PoseBuffers::default();
    let mut pose = BodyPose::default();
    let started = Instant::now();
    let mut last_any_ok: Option<Instant> = None;
    let mut last_reconnect = Instant::now();
    let mut fail_streak = 0u32;
    let mut last_discovery = Instant::now();
    let mut prop_frame = 0i32;
    let mut scan_id = 0u32;
    let mut seen_trackers: HashMap<u32, Instant> = HashMap::new();
    let mut next = Instant::now();
    let mut state_connected = false;
    let mut last_gold_report = Instant::now();

    while !ctx.stopped() {
        let now = Instant::now();
        let hier_gen = ffi::hierarchy_generation();
        let hierarchy = humans.values().any(|h| h.map_gen != hier_gen).then(ffi::hierarchy);

        // Which humans to poll this tick: active ones plus one probe.
        let max = cfg.discover_max_human.min(63);
        let mut ids: Vec<u32> = humans.values().filter(|h| h.active(now)).map(|h| h.id).collect();
        probe = (probe + 1) % (max + 1);
        if !ids.contains(&probe) {
            ids.push(probe);
        }
        ids.sort_unstable();

        let mut any_ok = false;
        for id in ids {
            let h = humans.entry(id).or_insert_with(|| Human::new(id));
            h.frame = h.frame.wrapping_add(1);
            if !api.retarget(&addr, id as i32, h.frame, &mut buf) {
                continue;
            }
            let detected = buf.detected.iter().filter(|&&d| d == 1).count();
            if detected < 3 {
                continue;
            }
            any_ok = true;
            if h.last_ok.is_none() {
                h.first_seen = now;
            }
            h.last_ok = Some(now);

            // (Re)build the bone map when the hierarchy changes.
            if h.map_gen != hier_gen {
                let hier = hierarchy.clone().unwrap_or_else(ffi::hierarchy);
                let (bones, avatar, named) = bones_from_hierarchy(&hier, id);
                if named >= 20 {
                    h.name = avatar;
                    h.set_map(&bones, cfg.fingers);
                    h.map_gen = hier_gen;
                    if h.map.is_some() {
                        let _ = bonemap::save(&bonemap_dir, &host, id, &bones);
                        tracing::info!(
                            "chingmu: Human {id} '{}'에서 휴머노이드 본 {}개를 찾았어요",
                            h.name,
                            h.map.as_ref().map(|m| m.structure().len()).unwrap_or(0)
                        );
                    }
                }
            }
            // No hierarchy after a while: fall back to the last cached bone map.
            if h.map.is_none() && !h.cache_tried && now.duration_since(h.first_seen) > Duration::from_secs(5) {
                h.cache_tried = true;
                match bonemap::load(&bonemap_dir, &host, id) {
                    Some(bones) => {
                        tracing::info!("chingmu: Human {id}: 저장해 둔 본 매핑을 써요");
                        h.set_map(&bones, cfg.fingers);
                    }
                    None => tracing::warn!(
                        "chingmu: Human {id}: 서버에서 계층 구조를 받지 못했고 저장해 둔 본 매핑도 없어요"
                    ),
                }
            }
            let Some(map) = &h.map else { continue };

            let hips = h.hips.unwrap_or(usize::MAX);
            if h.scale.is_none() {
                h.scale = match cfg.local_scale.filter(|s| *s > 0.0) {
                    Some(s) => Some(s as f64),
                    None => {
                        use HumanBone::*;
                        let mut lens: Vec<f64> = [
                            LeftLowerArm,
                            LeftHand,
                            RightLowerArm,
                            RightHand,
                            LeftLowerLeg,
                            LeftFoot,
                            RightLowerLeg,
                            RightFoot,
                        ]
                        .iter()
                        .filter_map(|b| map.source_index(*b))
                        .filter(|&i| buf.detected[i] == 1)
                        .map(|i| {
                            let p = &buf.pos[3 * i..3 * i + 3];
                            (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt()
                        })
                        .collect();
                        estimate_scale(&mut lens)
                    }
                };
            }
            let child_scale = h.scale.unwrap_or(1.0) / 1000.0;
            for i in 0..map.len().min(MAX_BONES) {
                let p = [buf.pos[3 * i], buf.pos[3 * i + 1], buf.pos[3 * i + 2]];
                let q = [buf.quat[4 * i], buf.quat[4 * i + 1], buf.quat[4 * i + 2], buf.quat[4 * i + 3]];
                let s = if i == hips { 0.001 } else { child_scale };
                h.locals[i] = Transform::new(chingmu::pos(p, s), chingmu::rot(q));
            }
            let det = buf.detected;
            map.apply(&h.locals, |i| det[i] == 1, &mut h.world, &mut pose);
            if pose.mask.is_empty() {
                continue;
            }

            if use_gold {
                // Held back until every human is polled (cross-human contacts).
                h.raw = api
                    .skeleton(&skel_addr, id as i32, &mut raw_buf)
                    .then(|| RawSkeleton::from_buffers(&raw_buf.pos, &raw_buf.quat, &raw_buf.detected));
                h.pose = pose;
                h.tick_ok = true;
            } else {
                ctx.emit(SourceEvent::Body {
                    subject: SubjectId { backend: Backend::ChingMu, id },
                    pose: Box::new(pose),
                    at: now,
                });
            }
        }

        // Goldilocks runs after all humans are polled so cross-human contacts see
        // this tick's skeletons.
        if use_gold {
            let raws: Vec<(u32, RawSkeleton)> =
                humans.values().filter(|h| h.tick_ok).filter_map(|h| h.raw.clone().map(|r| (h.id, r))).collect();
            let mut report = Vec::new();
            for h in humans.values_mut().filter(|h| h.tick_ok) {
                h.tick_ok = false;
                let mut out = h.pose;
                if let Some((_, raw_sk)) = raws.iter().find(|(id, _)| *id == h.id) {
                    let others: Vec<&RawSkeleton> = raws.iter().filter(|(o, _)| *o != h.id).map(|(_, r)| r).collect();
                    let world = out.world();
                    let targets = h.gold.targets(&cfg.goldilocks, raw_sk, &world, &others);
                    h.gold.apply(&cfg.goldilocks, targets, raw_sk, &mut out, now);
                    let snap = match h.gold.snap(&cfg.goldilocks, raw_sk, &mut out) {
                        [true, true] => " snap LR",
                        [true, false] => " snap L",
                        [false, true] => " snap R",
                        [false, false] => "",
                    };
                    report.push(format!("#{} L{:.2} R{:.2}{snap}", h.id, h.gold.weights[0], h.gold.weights[1]));
                }
                ctx.emit(SourceEvent::Body {
                    subject: SubjectId { backend: Backend::ChingMu, id: h.id },
                    pose: Box::new(out),
                    at: now,
                });
            }
            if now.duration_since(last_gold_report) > Duration::from_millis(500) && !report.is_empty() {
                last_gold_report = now;
                ctx.status(LinkState::Connected, format!("{host} · Goldilocks 원본 비중 {}", report.join(", ")));
            }
        }

        // Props and tracker discovery.
        if api.has_trackers() {
            prop_frame = prop_frame.wrapping_add(1);
            for &id in &params.prop_ids {
                if let Some((p, q)) = api.tracker(&addr, id as i32, prop_frame) {
                    seen_trackers.insert(id, now);
                    ctx.emit(SourceEvent::Prop {
                        source: PropSourceId { backend: Backend::ChingMu, id },
                        sample: PropSample { pos: chingmu::pos(p, 0.001), rot: chingmu::rot(q), tracked: true },
                        at: now,
                    });
                } else {
                    ctx.emit(SourceEvent::Prop {
                        source: PropSourceId { backend: Backend::ChingMu, id },
                        sample: PropSample { pos: glam::Vec3::ZERO, rot: glam::Quat::IDENTITY, tracked: false },
                        at: now,
                    });
                }
            }
            // Slow scan of ids 0..16 for the props UI: one id per tick.
            scan_id = (scan_id + 1) % 16;
            if !params.prop_ids.contains(&scan_id) && api.tracker(&addr, scan_id as i32, prop_frame).is_some() {
                seen_trackers.insert(scan_id, now);
            }
        }

        // Connection health.
        if any_ok {
            last_any_ok = Some(now);
            fail_streak = 0;
            if !state_connected {
                state_connected = true;
                ctx.status(LinkState::Connected, host.clone());
            }
        } else {
            let since = now.duration_since(last_any_ok.unwrap_or(started));
            let cooldown = if last_any_ok.is_some() { Duration::from_secs(2) } else { Duration::from_secs(5) };
            if since >= Duration::from_secs(5) && now.duration_since(last_reconnect) >= cooldown {
                last_reconnect = now;
                if state_connected {
                    state_connected = false;
                    ctx.status(LinkState::Retrying, format!("{host}: {}초째 데이터 없음", since.as_secs()));
                }
                let connected = api.connect(&addr);
                if use_gold && skel_addr != addr {
                    api.connect(&skel_addr);
                }
                fail_streak += 1;
                // Every few failed attempts, also re-register the hierarchy callbacks.
                if fail_streak % 6 == 0 || !registered {
                    api.unregister_hierarchy(&addr);
                    registered = api.register_hierarchy(&addr);
                }
                if !connected {
                    ctx.status(LinkState::Retrying, format!("{host}: 연결 실패 ({fail_streak}번째)"));
                }
            }
        }

        if now.duration_since(last_discovery) >= Duration::from_secs(1) {
            last_discovery = now;
            let mut items: Vec<Discovered> = humans
                .values()
                .filter(|h| h.active(now))
                .map(|h| Discovered {
                    id: h.id,
                    name: if h.name.is_empty() { format!("Human {}", h.id) } else { h.name.clone() },
                    detail: match &h.map {
                        Some(m) => format!("본 {}개", m.structure().len()),
                        None => "계층 구조 기다리는 중".into(),
                    },
                })
                .collect();
            items.sort_by_key(|d| d.id);
            ctx.emit(SourceEvent::Discovered { source: NAME, kind: DiscoveredKind::Subjects(Backend::ChingMu), items });
            seen_trackers.retain(|_, t| now.duration_since(*t) < Duration::from_secs(5));
            let mut props: Vec<Discovered> = seen_trackers
                .keys()
                .map(|id| Discovered { id: *id, name: format!("Tracker {id}"), detail: String::new() })
                .collect();
            props.sort_by_key(|d| d.id);
            ctx.emit(SourceEvent::Discovered {
                source: NAME,
                kind: DiscoveredKind::Props(Backend::ChingMu),
                items: props,
            });
        }

        // Fixed-rate schedule without drift; skip ahead after a stall.
        next += interval;
        let now = Instant::now();
        if next <= now {
            next = now + interval;
        } else {
            let wait = next - now;
            if wait > Duration::from_millis(50) {
                if !ctx.sleep(wait) {
                    break;
                }
            } else {
                std::thread::sleep(wait);
            }
        }
    }
    // Leave the DLL running (it can't be restarted reliably); just stop listening.
    api.unregister_hierarchy(&addr);
}

/// Stops the DLL's VRPN thread. Call once when the app exits.
pub fn shutdown_dll() {
    if let Some(api) = Api::loaded() {
        api.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_estimation() {
        assert_eq!(estimate_scale(&mut [250.0, 260.0, 400.0, 420.0]), Some(1.0));
        assert_eq!(estimate_scale(&mut [0.25, 0.26, 0.4, 0.42]), Some(1000.0));
        assert_eq!(estimate_scale(&mut [25.0, 26.0, 40.0, 42.0]), Some(10.0));
        assert_eq!(estimate_scale(&mut [1.0, 2.0]), None);
    }

    #[test]
    fn address_format() {
        assert_eq!(address("MCAvatar", " 10.0.0.2 ", 3884), "MCAvatar@10.0.0.2:3884");
    }

    #[test]
    fn hierarchy_to_bones() {
        let mut h = ffi::Hierarchy::default();
        for (s, p, n) in
            [(300, -1, "Chaenna:Root"), (301, 300, "Chaenna:Hips"), (302, 301, "Chaenna:Spine"), (455, 452, "Other")]
        {
            h.bones.insert(s, (p, n.to_string()));
        }
        let (bones, avatar, named) = bones_from_hierarchy(&h, 0);
        assert_eq!(avatar, "Chaenna");
        assert_eq!(named, 3);
        assert_eq!(bones[1].name, "Hips");
        assert_eq!(bones[1].parent, Some(0));
        assert_eq!(bones[0].parent, None);
        let (bones1, _, named1) = bones_from_hierarchy(&h, 1);
        assert_eq!(named1, 1);
        assert_eq!(bones1[5].parent, Some(2));
    }
}
