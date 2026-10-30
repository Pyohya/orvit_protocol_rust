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
use orvit_core::face::{FaceProcessor, parse_packet};
use orvit_core::frame::{Discovered, DiscoveredKind, LinkState, SourceEvent};

use crate::udp::{Recv, bind_hint, bind_listener, recv};
use crate::{Ctx, SourceHandle};

pub const NAME: &str = "face";
const FACEMOTION3D_REQUEST: &[u8] = b"FACEMOTION3D_OtherStreaming";
const IFACIALMOCAP_REQUEST: &[u8] = b"iFacialMocap_sahuasouryya9218sauhuiayeta91555dy3719";
const IFACIALMOCAP_PORT: u16 = 49983;
const REQUEST_INTERVAL: Duration = Duration::from_millis(1500);

pub fn spawn(cfg: FaceSettings, tx: Sender<SourceEvent>) -> SourceHandle {
    SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, cfg))
}

struct Sender_ {
    device: Option<u32>,
    last: Instant,
    packets: u64,
}

fn run(ctx: Ctx, cfg: FaceSettings) {
    ctx.status(LinkState::Connecting, format!("UDP {}", cfg.listen_port));
    let sock = match bind_listener(None, cfg.listen_port) {
        Ok(s) => s,
        Err(e) => {
            ctx.status(LinkState::Error(bind_hint(&e, cfg.listen_port)), "");
            return;
        }
    };
    ctx.status(LinkState::Connected, format!("listening on UDP {}", cfg.listen_port));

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
            senders.retain(|_, s| now.duration_since(s.last) < Duration::from_secs(10));
            let items = senders
                .iter()
                .map(|(ip, s)| Discovered {
                    id: s.device.unwrap_or(u32::MAX),
                    name: ip.to_string(),
                    detail: match s.device {
                        Some(id) => format!("device {id}, {} packets", s.packets),
                        None => "not assigned to a device".into(),
                    },
                })
                .collect();
            ctx.emit(SourceEvent::Discovered { source: NAME, kind: DiscoveredKind::FaceDevices, items });
        }

        let (n, from) = match recv(&sock, &mut buf) {
            Recv::Data(n, from) => (n, from),
            Recv::Idle => continue,
            Recv::Fatal(e) => {
                ctx.status(LinkState::Error(format!("receive failed: {e}")), "");
                return;
            }
        };
        let ip = from.ip();
        let entry = senders.entry(ip).or_insert_with(|| {
            let device = by_ip.get(&ip).copied().or_else(|| {
                if free.is_empty() {
                    None
                } else {
                    let id = free.remove(0);
                    tracing::info!("face: {ip} bound to device {id}");
                    by_ip.insert(ip, id);
                    Some(id)
                }
            });
            if device.is_none() {
                tracing::warn!("face: packets from {ip} ignored (no device configured for it)");
            }
            Sender_ { device, last: now, packets: 0 }
        });
        entry.last = now;
        entry.packets += 1;
        let Some(device) = entry.device else { continue };

        let text = String::from_utf8_lossy(&buf[..n]);
        let parsed = parse_packet(&text);
        if parsed.count == 0 {
            continue;
        }
        let proc = processors.entry(device).or_insert_with(|| FaceProcessor::new(cfg.processing.clone()));
        let frame = proc.process(&parsed, now);
        ctx.emit(SourceEvent::Face { device, frame, at: now });
    }
}
