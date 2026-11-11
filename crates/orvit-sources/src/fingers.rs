//! StretchSense Hand Engine OSC receiver (`/v1/animation/slider/all`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use orvit_core::config::FingerSettings;
use orvit_core::fingers::parse_slider_all;
use orvit_core::frame::{Discovered, DiscoveredKind, HandInput, LinkState, SourceEvent};
use orvit_osc::{Arg, for_each_message};
use orvit_vmc::Side;

use crate::udp::{Recv, bind_hint, bind_listener, recv};
use crate::{Ctx, Exit, SourceHandle};

pub const NAME: &str = "fingers";

pub fn spawn(cfg: FingerSettings, tx: Sender<SourceEvent>) -> SourceHandle {
    SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, cfg.clone()))
}

#[derive(Default)]
struct Performer {
    name: String,
    /// `None` until Hand Engine reports it; unknown performers are accepted.
    staged: Option<bool>,
    last: HashMap<Side, Instant>,
    battery: HashMap<Side, f32>,
}

fn run(ctx: Ctx, cfg: FingerSettings) -> Exit {
    ctx.status(LinkState::Connecting, format!("UDP {}", cfg.listen_port));
    let sock = match bind_listener(None, cfg.listen_port) {
        Ok(s) => s,
        Err(e) => {
            ctx.status(LinkState::Error(bind_hint(&e, cfg.listen_port)), "");
            return Exit::Done;
        }
    };
    ctx.status(LinkState::Connected, format!("UDP {}에서 받는 중", cfg.listen_port));

    let mut performers: HashMap<u32, Performer> = HashMap::new();
    let mut buf = vec![0u8; 65_536];
    let mut last_discovery = Instant::now();
    let mut decode_errors = 0u64;

    while !ctx.stopped() {
        let now = Instant::now();
        if now.duration_since(last_discovery) >= Duration::from_secs(1) {
            last_discovery = now;
            let mut items = Vec::new();
            for (pid, p) in &performers {
                for (side, at) in &p.last {
                    if now.duration_since(*at) < Duration::from_secs(5) {
                        let s = if *side == Side::Left { "L" } else { "R" };
                        let battery =
                            p.battery.get(side).map(|b| format!(", 배터리 {:.0}%", b * 100.0)).unwrap_or_default();
                        items.push(Discovered {
                            id: *pid,
                            name: if p.name.is_empty() { format!("Performer {pid}") } else { p.name.clone() },
                            detail: format!("{s}{battery}"),
                        });
                    }
                }
            }
            items.sort_by(|a, b| a.id.cmp(&b.id).then(a.detail.cmp(&b.detail)));
            ctx.emit(SourceEvent::Discovered { source: NAME, kind: DiscoveredKind::Gloves, items });
        }

        let n = match recv(&sock, &mut buf) {
            Recv::Data(n, _) => n,
            Recv::Idle => continue,
            Recv::Fatal(e) => {
                ctx.status(LinkState::Error(format!("받기 실패: {e}")), "");
                return Exit::Retry;
            }
        };
        let res = for_each_message(&buf[..n], |m| {
            let mut args = [Arg::Nil; 26];
            match m.address {
                "/v1/animation/slider/all" => {
                    let k = m.args_into(&mut args);
                    let Some((pid, side, sliders)) = parse_slider_all(&args[..k]) else { return };
                    let p = performers.entry(pid).or_default();
                    if p.staged == Some(false) {
                        return;
                    }
                    p.last.insert(side, now);
                    ctx.emit(SourceEvent::Hand { performer: pid, side, input: HandInput::Sliders(sliders), at: now });
                }
                "/v1/performer/all" => {
                    let k = m.args_into(&mut args);
                    if k < 2 {
                        return;
                    }
                    let (Some(pid), Some(staged)) = (args[0].as_i32(), args[1].as_i32()) else { return };
                    if pid < 0 {
                        return;
                    }
                    let p = performers.entry(pid as u32).or_default();
                    p.staged = Some(staged != 0);
                    if let Some(name) = args.get(2).and_then(|a| a.as_str()) {
                        p.name = name.to_string();
                    }
                }
                "/v1/performer/glove/status" => {
                    let k = m.args_into(&mut args);
                    if k < 11 {
                        return;
                    }
                    let (Some(pid), Some(hand)) = (args[0].as_i32(), args[1].as_i32()) else { return };
                    if pid < 0 {
                        return;
                    }
                    let side = if hand == 2 { Side::Right } else { Side::Left };
                    let battery = args[10].as_f32().filter(|b| b.is_finite() && *b >= 0.0);
                    let p = performers.entry(pid as u32).or_default();
                    if let Some(b) = battery {
                        p.battery.insert(side, b);
                    }
                    ctx.emit(SourceEvent::GloveInfo {
                        performer: pid as u32,
                        side,
                        name: p.name.clone(),
                        battery,
                        staged: p.staged.unwrap_or(true),
                    });
                }
                _ => {}
            }
        });
        if res.is_err() {
            decode_errors += 1;
            if decode_errors == 1 || decode_errors % 1000 == 0 {
                tracing::warn!("fingers: 깨진 OSC 패킷 {decode_errors}개");
            }
        }
    }
    Exit::Done
}
