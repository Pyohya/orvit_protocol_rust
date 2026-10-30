//! GET /v1/events. SSE로 state(주기), log(새 줄), sources(바뀔 때)를 보낸다.

use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::http::{self, ApiError};
use super::routes::{self, Req, schema};
use super::server::Ctx;

pub const MAX_CLIENTS: usize = 8;
pub const TOPICS: &[&str] = &["state", "log", "sources"];
const PING: Duration = Duration::from_secs(15);

pub fn input() -> Value {
    schema(
        json!({
            "topics": { "type": "string", "description": "쉼표로 구분: state,log,sources (기본 전부)" },
            "interval_ms": { "type": "integer", "minimum": 50, "maximum": 10000, "description": "state 주기 (기본 250)" },
            "fields": { "type": "string", "description": "state에서 받을 최상위 키" },
            "skeleton": { "type": "boolean" },
        }),
        &[],
    )
}

struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn stream(ctx: &Ctx, req: &Req, out: &mut TcpStream, id: &str, stop: &AtomicBool) -> Result<(), ApiError> {
    let topics: Vec<&str> = match req.q_str("topics") {
        None => TOPICS.to_vec(),
        Some(s) => s
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| {
                TOPICS.iter().find(|x| **x == t).copied().ok_or_else(|| {
                    ApiError::invalid(format!("'{t}' topic은 없어요. state, log, sources 중에서 골라 주세요."))
                })
            })
            .collect::<Result<_, _>>()?,
    };
    let interval = Duration::from_millis(req.q_u64("interval_ms")?.unwrap_or(250).clamp(50, 10_000));
    let fields = req.q_str("fields").map(str::to_string);
    if let Some(f) = &fields {
        routes::check_fields(f)?;
    }
    let skeleton = req.q_bool("skeleton")?.unwrap_or(false);
    if ctx.sse_clients.fetch_add(1, Ordering::Relaxed) >= MAX_CLIENTS {
        ctx.sse_clients.fetch_sub(1, Ordering::Relaxed);
        return Err(ApiError::new(429, "TOO_MANY_STREAMS", format!("이벤트 스트림은 {MAX_CLIENTS}개까지 열 수 있어요.")));
    }
    let _slot = Slot(&ctx.sse_clients);

    // 여기부터는 헤더를 썼으니 오류가 나면 그냥 끊는다
    let _ = out.set_write_timeout(Some(Duration::from_secs(5)));
    if http::write_head(out, 200, "text/event-stream; charset=utf-8", None, id, &[]).is_err()
        || out.write_all(format!(": connected topics={}\n\n", topics.join(",")).as_bytes()).is_err()
    {
        return Ok(());
    }

    let mut next_id = 1u64;
    let mut send = |out: &mut TcpStream, event: &str, data: &Value| -> bool {
        let text = format!("id: {next_id}\nevent: {event}\ndata: {}\n\n", serde_json::to_string(data).unwrap_or_default());
        next_id += 1;
        out.write_all(text.as_bytes()).and_then(|_| out.flush()).is_ok()
    };
    let want = |t: &str| topics.contains(&t);
    let mut log_seq = ctx.host.logs().last_seq();
    let mut last_state: Option<Instant> = None;
    let mut scene_open: Option<bool> = None;
    let mut last_sources = String::new();
    let mut last_write = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if want("state") && last_state.is_none_or(|t| now.duration_since(t) >= interval) {
            last_state = Some(now);
            match routes::state_value(ctx, skeleton) {
                Ok(v) => {
                    scene_open = Some(true);
                    if !send(out, "state", &routes::pick_fields(v, fields.as_deref())) {
                        break;
                    }
                    last_write = now;
                }
                // 씬이 없을 때는 바뀐 순간에만 한 번
                Err(_) if scene_open != Some(false) => {
                    scene_open = Some(false);
                    if !send(out, "state", &json!({ "scene_open": false })) {
                        break;
                    }
                    last_write = now;
                }
                Err(_) => {}
            }
        }
        if want("log") {
            for line in ctx.host.logs().since(log_seq) {
                log_seq = line.seq;
                if !send(out, "log", &routes::to_json(&routes::log_dto(line))) {
                    return Ok(());
                }
                last_write = now;
            }
        }
        if want("sources") {
            let v = routes::sources_now(ctx);
            let key = v.to_string();
            if key != last_sources {
                last_sources = key;
                if !send(out, "sources", &v) {
                    break;
                }
                last_write = now;
            }
        }
        if now.duration_since(last_write) >= PING {
            if out.write_all(b": ping\n\n").is_err() {
                break;
            }
            last_write = now;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
