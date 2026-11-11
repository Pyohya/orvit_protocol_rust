//! FaceMotion3D / iFacialMocap receiver.
//!
//! The phone streams text packets to our listen port. FaceMotion3D only starts after it
//! receives a request packet on its control port, so the request is repeated every 1.5 s
//! for devices with a known IP. A device configured with an empty IP binds to the first
//! unknown sender.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use orvit_core::config::{FaceApp, FaceDevice, FaceSettings};
use orvit_core::face::{FaceProcessor, Rejected, parse_packet};
use orvit_core::frame::{Discovered, DiscoveredKind, LinkState, SourceEvent};

use crate::udp::{Recv, bind_hint, bind_listener, recv};
use crate::{Ctx, Exit, SourceHandle};

pub const NAME: &str = "face";
const FACEMOTION3D_REQUEST: &[u8] = b"FACEMOTION3D_OtherStreaming";
const IFACIALMOCAP_REQUEST: &[u8] = b"iFacialMocap_sahuasouryya9218sauhuiayeta91555dy3719";
const IFACIALMOCAP_PORT: u16 = 49983;
const REQUEST_INTERVAL: Duration = Duration::from_millis(1500);
/// A sender silent for this long is forgotten.
const SENDER_TIMEOUT: Duration = Duration::from_secs(10);

pub fn spawn(cfg: FaceSettings, tx: Sender<SourceEvent>) -> SourceHandle {
    SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, cfg.clone(), SENDER_TIMEOUT))
}

struct Sender_ {
    device: Option<u32>,
    last: Instant,
    packets: u64,
    dropped: u64,
}

fn run(ctx: Ctx, cfg: FaceSettings, sender_timeout: Duration) -> Exit {
    ctx.status(LinkState::Connecting, format!("UDP {}", cfg.listen_port));
    let sock = match bind_listener(None, cfg.listen_port) {
        Ok(s) => s,
        Err(e) => {
            ctx.status(LinkState::Error(bind_hint(&e, cfg.listen_port)), "");
            return Exit::Done;
        }
    };
    ctx.status(LinkState::Connected, format!("UDP {}에서 받는 중", cfg.listen_port));

    let devices: Vec<FaceDevice> = cfg.devices.iter().filter(|d| d.enabled).cloned().collect();
    let mut by_ip: HashMap<IpAddr, u32> = HashMap::new();
    for d in &devices {
        if let Ok(ip) = d.ip.trim().parse::<IpAddr>() {
            by_ip.insert(ip, d.id);
        }
    }
    // Devices without an IP, in config order, waiting for a sender.
    let mut free: Vec<u32> = devices.iter().filter(|d| d.ip.trim().is_empty()).map(|d| d.id).collect();
    let mut processors: HashMap<u32, FaceProcessor> = HashMap::new();
    let mut senders: HashMap<IpAddr, Sender_> = HashMap::new();
    let mut last_request = Instant::now() - REQUEST_INTERVAL;
    let mut last_discovery = Instant::now();
    let mut buf = vec![0u8; 65_536];

    while !ctx.stopped() {
        let now = Instant::now();
        if now.duration_since(last_request) >= REQUEST_INTERVAL {
            last_request = now;
            for d in &devices {
                let Ok(ip) = d.ip.trim().parse::<IpAddr>() else { continue };
                let (payload, port) = match d.app {
                    FaceApp::FaceMotion3D => (FACEMOTION3D_REQUEST, d.control_port),
                    FaceApp::IFacialMocap => (IFACIALMOCAP_REQUEST, IFACIALMOCAP_PORT),
                    FaceApp::Passive => continue,
                };
                let _ = sock.send_to(payload, SocketAddr::new(ip, port));
            }
        }
        if now.duration_since(last_discovery) >= Duration::from_secs(1) {
            last_discovery = now;
            senders.retain(|ip, s| {
                let alive = now.duration_since(s.last) < sender_timeout;
                // A device without a fixed IP goes back to waiting when its sender falls
                // silent, so the same phone is picked up again under a new address.
                if !alive
                    && let Some(id) = s.device
                    && devices.iter().any(|d| d.id == id && d.ip.trim().is_empty())
                {
                    by_ip.remove(ip);
                    if !free.contains(&id) {
                        free.push(id);
                    }
                }
                alive
            });
            let items = senders
                .iter()
                .map(|(ip, s)| Discovered {
                    id: s.device.unwrap_or(u32::MAX),
                    name: ip.to_string(),
                    detail: match s.device {
                        Some(id) => format!("{id}번 기기, 패킷 {}개", s.packets),
                        None => "연결된 기기 없음".into(),
                    },
                })
                .collect();
            ctx.emit(SourceEvent::Discovered { source: NAME, kind: DiscoveredKind::FaceDevices, items });
        }

        let (n, from) = match recv(&sock, &mut buf) {
            Recv::Data(n, from) => (n, from),
            Recv::Idle => continue,
            Recv::Fatal(e) => {
                ctx.status(LinkState::Error(format!("받기 실패: {e}")), "");
                return Exit::Retry;
            }
        };
        let ip = from.ip();
        let entry = senders.entry(ip).or_insert_with(|| {
            let device = by_ip.get(&ip).copied().or_else(|| {
                if free.is_empty() {
                    None
                } else {
                    let id = free.remove(0);
                    tracing::info!("face: {ip}을(를) {id}번 기기로 연결했어요");
                    by_ip.insert(ip, id);
                    Some(id)
                }
            });
            if device.is_none() {
                tracing::warn!("face: {ip}에서 온 패킷은 무시해요 (이 주소로 설정한 기기가 없어요)");
            }
            Sender_ { device, last: now, packets: 0, dropped: 0 }
        });
        entry.last = now;
        entry.packets += 1;
        let Some(device) = entry.device else { continue };

        let proc = processors.entry(device).or_insert_with(|| FaceProcessor::new(cfg.processing.clone()));
        let parsed = std::str::from_utf8(&buf[..n]).map(parse_packet);
        let verdict = match &parsed {
            Ok(p) => proc.admit(p),
            Err(_) => Err(Rejected::Malformed),
        };
        match verdict {
            Ok(()) => {}
            Err(Rejected::Empty) => continue,
            Err(why) => {
                entry.dropped += 1;
                if entry.dropped == 1 || entry.dropped % 1000 == 0 {
                    let why = if why == Rejected::Short { "블렌드셰이프가 빠짐" } else { "형식이 깨짐" };
                    tracing::warn!("face: {ip}에서 온 깨진 패킷 {}개를 버렸어요 ({why})", entry.dropped);
                }
                continue;
            }
        }
        let Ok(parsed) = parsed else { continue };
        let frame = proc.process(&parsed, now);
        ctx.emit(SourceEvent::Face { device, frame, at: now });
    }
    Exit::Done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    /// A broken packet between good ones produces no frame, over real UDP.
    #[test]
    fn broken_packets_never_become_frames() {
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut cfg = FaceSettings { enabled: true, listen_port: port, ..Default::default() };
        cfg.devices.push(FaceDevice { app: FaceApp::Passive, ..Default::default() });
        let (tx, rx) = crossbeam_channel::unbounded();
        let src = spawn(cfg, tx);
        let phone = UdpSocket::bind("127.0.0.1:0").unwrap();
        let full: String = orvit_vmc::arkit::ARKIT_52.iter().map(|n| format!("{n}&50|")).collect();
        let packets = [
            full.as_bytes().to_vec(),
            b"jawOpen&50|mouthClose&5".to_vec(),
            b"jawOpen&5\xff0|mouthClose&50".to_vec(),
            full[..200].as_bytes().to_vec(),
            full.as_bytes().to_vec(),
        ];
        for p in &packets {
            phone.send_to(p, ("127.0.0.1", port)).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut frames = 0;
        let deadline = Instant::now() + Duration::from_secs(2);
        while frames < 2 && Instant::now() < deadline {
            if let Ok(SourceEvent::Face { .. }) = rx.recv_timeout(Duration::from_millis(100)) {
                frames += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
        frames += rx.try_iter().filter(|e| matches!(e, SourceEvent::Face { .. })).count();
        drop(src);
        assert_eq!(frames, 2, "only the two whole packets");
    }

    /// The listen port is taken: the source must end up saying so.
    #[test]
    fn a_busy_port_stays_reported() {
        let holder = UdpSocket::bind("0.0.0.0:0").unwrap();
        let port = holder.local_addr().unwrap().port();
        let cfg = FaceSettings { enabled: true, listen_port: port, ..Default::default() };
        let (tx, rx) = crossbeam_channel::unbounded();
        let src = spawn(cfg, tx);
        let t0 = Instant::now();
        while !src.is_finished() && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let last = rx
            .try_iter()
            .filter_map(|e| match e {
                SourceEvent::Status { state, .. } => Some(state),
                _ => None,
            })
            .last();
        assert!(matches!(&last, Some(LinkState::Error(e)) if e.contains(&port.to_string())), "{last:?}");
    }

    /// A phone that comes back with a new address (Wi-Fi reconnect, new DHCP lease) takes
    /// its device over again once the old address has gone quiet.
    #[test]
    fn a_phone_with_a_new_address_is_picked_up_again() {
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut cfg = FaceSettings { enabled: true, listen_port: port, ..Default::default() };
        cfg.devices.push(FaceDevice { app: FaceApp::Passive, ..Default::default() });
        let (tx, rx) = crossbeam_channel::unbounded();
        let src = SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, cfg.clone(), Duration::from_millis(1200)));
        let full: String = orvit_vmc::arkit::ARKIT_52.iter().map(|n| format!("{n}&50|")).collect();
        let faces = |rx: &crossbeam_channel::Receiver<SourceEvent>| {
            std::thread::sleep(Duration::from_millis(150));
            rx.try_iter().filter(|e| matches!(e, SourceEvent::Face { .. })).count()
        };
        std::thread::sleep(Duration::from_millis(100));
        let old = UdpSocket::bind("127.0.0.1:0").unwrap();
        old.send_to(full.as_bytes(), ("127.0.0.1", port)).unwrap();
        assert_eq!(faces(&rx), 1, "first address");
        // the same phone from another address, after the old one has been silent a while
        std::thread::sleep(Duration::from_millis(2500));
        let new = UdpSocket::bind("127.0.0.2:0").unwrap();
        for _ in 0..3 {
            new.send_to(full.as_bytes(), ("127.0.0.1", port)).unwrap();
            std::thread::sleep(Duration::from_millis(30));
        }
        let n = faces(&rx);
        drop(src);
        assert_eq!(n, 3, "frames from the new address");
    }
}
