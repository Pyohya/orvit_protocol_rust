//! VMC receive monitor: listens on a port and reports what arrives. Point an actor's
//! extra output (or any VMC app) at it to verify packets reach the network.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use orvit_osc::for_each_message;
use orvit_sources::udp::{Recv, bind_listener, recv};
use orvit_vmc::receiver::{VmcEvent, decode};
use parking_lot::Mutex;

#[derive(Debug, Clone, Default)]
pub struct MonitorStats {
    pub port: u16,
    pub error: Option<String>,
    pub datagrams: u64,
    pub bytes: u64,
    pub max_datagram: usize,
    pub malformed: u64,
    pub pps: f32,
    /// Mean and max gap between body frames (`/VMC/Ext/Bone/Pos` Hips), milliseconds.
    pub frame_gap_ms: f32,
    pub frame_gap_max_ms: f32,
    pub stutters: u64,
    pub bones: BTreeMap<String, (u64, [f32; 7])>,
    pub blends: BTreeMap<String, f32>,
    pub trackers: BTreeMap<String, [f32; 3]>,
    pub addresses: BTreeMap<String, u64>,
    pub last_packet: Option<Instant>,
    /// The most recent datagrams, oldest first.
    pub packets: VecDeque<PacketRow>,
}

/// One received datagram, for the packet table.
#[derive(Debug, Clone)]
pub struct PacketRow {
    pub at: Instant,
    pub from: SocketAddr,
    pub size: usize,
    pub messages: usize,
    /// First OSC address in the datagram.
    pub first: String,
}

const KEEP_PACKETS: usize = 500;

pub struct Monitor {
    stop: Arc<AtomicBool>,
    pub stats: Arc<Mutex<MonitorStats>>,
    join: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(port: u16) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(MonitorStats { port, ..Default::default() }));
        let (s, st) = (stop.clone(), stats.clone());
        let join = std::thread::Builder::new().name("orvit-monitor".into()).spawn(move || run(port, s, st)).ok();
        Self { stop, stats, join }
    }

    pub fn reset(&self) {
        let mut s = self.stats.lock();
        let port = s.port;
        let error = s.error.clone();
        *s = MonitorStats { port, error, ..Default::default() };
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn run(port: u16, stop: Arc<AtomicBool>, stats: Arc<Mutex<MonitorStats>>) {
    let sock = match bind_listener(None, port) {
        Ok(s) => s,
        Err(e) => {
            stats.lock().error = Some(orvit_sources::udp::bind_hint(&e, port));
            return;
        }
    };
    let mut buf = vec![0u8; 65_536];
    let mut window_start = Instant::now();
    let mut window_count = 0u64;
    let mut last_frame: Option<Instant> = None;
    let mut gap_sum = 0.0f64;
    let mut gap_n = 0u64;
    while !stop.load(Ordering::Relaxed) {
        let (n, from) = match recv(&sock, &mut buf) {
            Recv::Data(n, from) => (n, from),
            Recv::Idle => continue,
            Recv::Fatal(e) => {
                stats.lock().error = Some(e.to_string());
                return;
            }
        };
        let now = Instant::now();
        let mut s = stats.lock();
        s.datagrams += 1;
        s.bytes += n as u64;
        s.max_datagram = s.max_datagram.max(n);
        s.last_packet = Some(now);
        window_count += 1;
        let el = now.duration_since(window_start).as_secs_f32();
        if el >= 1.0 {
            s.pps = window_count as f32 / el;
            window_count = 0;
            window_start = now;
        }
        let mut messages = 0usize;
        let mut first = String::new();
        let res = for_each_message(&buf[..n], |m| {
            messages += 1;
            if first.is_empty() {
                first = m.address.to_string();
            }
            *s.addresses.entry(m.address.to_string()).or_default() += 1;
            match decode(&m) {
                Some(VmcEvent::Bone { name, pos, rot, .. }) => {
                    if name == "Hips" {
                        if let Some(prev) = last_frame {
                            let gap = now.duration_since(prev).as_secs_f64() * 1000.0;
                            gap_sum += gap;
                            gap_n += 1;
                            s.frame_gap_ms = (gap_sum / gap_n as f64) as f32;
                            s.frame_gap_max_ms = s.frame_gap_max_ms.max(gap as f32);
                            if gap > 2.5 * s.frame_gap_ms as f64 && gap_n > 10 {
                                s.stutters += 1;
                            }
                        }
                        last_frame = Some(now);
                    }
                    let e = s.bones.entry(name.to_string()).or_insert((0, [0.0; 7]));
                    e.0 += 1;
                    e.1 = [pos.x, pos.y, pos.z, rot.x, rot.y, rot.z, rot.w];
                }
                Some(VmcEvent::Blend { name, value }) => {
                    s.blends.insert(name.to_string(), value);
                }
                Some(VmcEvent::Tracker { serial, pos, .. }) => {
                    s.trackers.insert(serial.to_string(), pos.to_array());
                }
                _ => {}
            }
        });
        if res.is_err() {
            s.malformed += 1;
        }
        if s.packets.len() == KEEP_PACKETS {
            s.packets.pop_front();
        }
        s.packets.push_back(PacketRow { at: now, from, size: n, messages, first });
    }
}
