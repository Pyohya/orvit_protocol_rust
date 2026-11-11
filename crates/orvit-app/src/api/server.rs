//! 리스너와 요청 처리. 연결마다 스레드 하나, 요청 하나 처리 후 닫는다.
//!
//! 처리 순서: Host 헤더 -> Origin 헤더(브라우저 차단) -> 라우트 -> 토큰 -> 본문 JSON -> 핸들러

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use orvit_core::config::ApiSettings;
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};

use super::host::Host;
use super::http::{self, ApiError, Request};
use super::routes::{self, Handler, Req};
use super::{TOKEN_FILE, auth};

const MAX_CONNECTIONS: usize = 32;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

pub struct ApiServer {
    ctx: Arc<Ctx>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApiStatus {
    pub enabled: bool,
    /// 실제로 연 포트. 꺼져 있으면 설정값.
    pub port: u16,
    pub running: bool,
    pub url: Option<String>,
    pub error: Option<String>,
    pub token_file: String,
}

pub(crate) struct Ctx {
    /// 핸들러가 `sync`로 리스너를 다시 띄울 때 필요하다
    me: Weak<Ctx>,
    pub host: Arc<dyn Host>,
    token: Mutex<Option<String>>,
    pub token_file: PathBuf,
    pub started: Instant,
    pub sse_clients: AtomicUsize,
    connections: AtomicUsize,
    next_id: AtomicU64,
    rate: Mutex<RateSample>,
    listener: Mutex<Listener>,
}

#[derive(Default)]
struct Listener {
    applied: Option<ApiSettings>,
    running: Option<Running>,
    error: Option<String>,
}

struct Running {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct RateSample {
    at: Option<(Instant, u64)>,
    pps: Option<f32>,
}

impl ApiServer {
    /// 토큰 파일을 준비하고 `cfg`대로 연다. 포트가 막혀 있어도 앱은 계속 돈다.
    pub fn start(host: Arc<dyn Host>, cfg: &ApiSettings) -> Self {
        let token_file = host.paths().data.join(TOKEN_FILE);
        let token = match auth::ensure_token(&token_file) {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::error!("{e} 로컬 API를 열지 않아요.");
                None
            }
        };
        let ctx = Arc::new_cyclic(|me| Ctx {
            me: me.clone(),
            host,
            token: Mutex::new(token),
            token_file,
            started: Instant::now(),
            sse_clients: AtomicUsize::new(0),
            connections: AtomicUsize::new(0),
            next_id: AtomicU64::new(1),
            rate: Mutex::new(RateSample::default()),
            listener: Mutex::new(Listener::default()),
        });
        ctx.sync(cfg);
        Self { ctx }
    }

    /// 화면에서 보여 주고 복사하는 토큰
    pub fn token(&self) -> Option<String> {
        self.ctx.token.lock().clone()
    }

    /// 토큰을 새로 만든다. 열려 있는 서버는 바로 새 토큰만 받는다.
    pub fn rotate_token(&self) -> Result<String, String> {
        let t = auth::rotate_token(&self.ctx.token_file)?;
        *self.ctx.token.lock() = Some(t.clone());
        if self.ctx.listener.lock().error.is_some() {
            let cfg = self.ctx.listener.lock().applied.clone().unwrap_or_default();
            self.ctx.listener.lock().applied = None;
            self.ctx.sync(&cfg);
        }
        Ok(t)
    }

    /// 설정이 바뀌었으면 다시 연다(포트 변경, 켜기/끄기).
    pub fn sync(&self, cfg: &ApiSettings) {
        self.ctx.sync(cfg);
    }

    pub fn status(&self) -> ApiStatus {
        self.ctx.status()
    }

    pub fn stop(&self) {
        let mut l = self.ctx.listener.lock();
        if let Some(r) = l.running.take() {
            r.shutdown();
        }
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Running {
    fn shutdown(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // accept()에 걸린 스레드를 깨운다. 못 깨우면 다음 연결 때 스스로 끝난다.
        if TcpStream::connect_timeout(&self.addr, Duration::from_millis(500)).is_ok()
            && let Some(j) = self.join.take()
        {
            let _ = j.join();
        }
    }
}

impl Ctx {
    pub fn sync(&self, cfg: &ApiSettings) {
        let Some(me) = self.me.upgrade() else { return };
        let mut l = self.listener.lock();
        if l.applied.as_ref() == Some(cfg) {
            return;
        }
        if let Some(r) = l.running.take() {
            r.shutdown();
            tracing::info!("로컬 API를 닫았어요");
        }
        l.applied = Some(cfg.clone());
        l.error = None;
        if !cfg.enabled {
            return;
        }
        if self.token.lock().is_none() {
            l.error = Some("토큰 파일을 만들지 못해서 열지 않았어요.".into());
            return;
        }
        match TcpListener::bind(("127.0.0.1", cfg.port)) {
            Ok(listener) => {
                let addr = listener.local_addr().unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], cfg.port)));
                let stop = Arc::new(AtomicBool::new(false));
                let s = stop.clone();
                let join = std::thread::Builder::new()
                    .name("orvit-api".into())
                    .spawn(move || accept_loop(me, listener, s))
                    .ok();
                tracing::info!("로컬 API를 http://{addr}에서 열었어요");
                l.running = Some(Running { addr, stop, join });
            }
            Err(e) => {
                let msg = if e.kind() == std::io::ErrorKind::AddrInUse {
                    format!("포트 {}를 다른 프로그램이 쓰고 있어요. 설정에서 포트를 바꿔 주세요.", cfg.port)
                } else {
                    format!("포트 {}를 열지 못했어요: {e}", cfg.port)
                };
                tracing::warn!("로컬 API: {msg}");
                l.error = Some(msg);
            }
        }
    }

    pub fn status(&self) -> ApiStatus {
        let l = self.listener.lock();
        let cfg = l.applied.clone().unwrap_or_default();
        let addr = l.running.as_ref().map(|r| r.addr);
        ApiStatus {
            enabled: cfg.enabled,
            port: addr.map(|a| a.port()).unwrap_or(cfg.port),
            running: addr.is_some(),
            url: addr.map(|a| format!("http://{a}")),
            error: l.error.clone(),
            token_file: self.token_file.display().to_string(),
        }
    }

    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::Relaxed)
    }

    /// 보낸 패킷 수로 계산한 초당 패킷. 직전 표본이 없거나 너무 오래됐으면 None.
    pub fn pps(&self, datagrams: u64) -> Option<f32> {
        let mut r = self.rate.lock();
        let now = Instant::now();
        if let Some((at, n)) = r.at {
            let dt = now.duration_since(at);
            if dt < Duration::from_millis(200) {
                return r.pps;
            }
            r.pps = (dt < Duration::from_secs(10)).then(|| datagrams.saturating_sub(n) as f32 / dt.as_secs_f32());
        }
        r.at = Some((now, datagrams));
        r.pps
    }
}

fn accept_loop(ctx: Arc<Ctx>, listener: TcpListener, stop: Arc<AtomicBool>) {
    for conn in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(mut stream) = conn else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        if ctx.connections.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
            let e = ApiError::new(503, "BUSY", "동시 요청이 너무 많아요. 잠시 뒤 다시 해 주세요.");
            let _ = http::write_json(&mut stream, e.status, &http::error_envelope(&e), "-", &[]);
            continue;
        }
        ctx.connections.fetch_add(1, Ordering::Relaxed);
        let (c, s) = (ctx.clone(), stop.clone());
        let spawned = std::thread::Builder::new().name("orvit-api-conn".into()).spawn(move || {
            // 핸들러가 패닉해도 연결 수는 줄어야 한다. 안 그러면 32번 뒤에는 API가 모두 거절한다
            struct Done<'a>(&'a AtomicUsize);
            impl Drop for Done<'_> {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, Ordering::Relaxed);
                }
            }
            let _done = Done(&c.connections);
            handle(&c, stream, &s);
        });
        if spawned.is_err() {
            ctx.connections.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

fn handle(ctx: &Ctx, mut stream: TcpStream, stop: &AtomicBool) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_nodelay(true);
    let req = match http::read_request(&mut stream) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err(e) => {
            let _ = http::write_json(&mut stream, e.status, &http::error_envelope(&e), "-", &[]);
            return;
        }
    };
    let id = request_id(ctx, &req);
    let status = dispatch(ctx, &req, &mut stream, &id, stop);
    tracing::debug!("API 요청 {} {} -> {status}", req.method, req.path);
}

fn request_id(ctx: &Ctx, req: &Request) -> String {
    match req.header("x-request-id") {
        Some(v) if !v.is_empty() && v.len() <= 100 && v.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)) => {
            v.to_string()
        }
        _ => format!("req-{}", ctx.next_id.fetch_add(1, Ordering::Relaxed)),
    }
}

fn hostname(host: &str) -> &str {
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("");
    }
    host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host)
}

/// 응답을 쓰고 상태 코드를 돌려준다.
fn dispatch(ctx: &Ctx, req: &Request, out: &mut TcpStream, id: &str, stop: &AtomicBool) -> u16 {
    let fail = |out: &mut TcpStream, e: ApiError, extra: &[(&str, String)]| {
        let _ = http::write_json(out, e.status, &http::error_envelope(&e), id, extra);
        e.status
    };

    // DNS 리바인딩 방지
    let host = req.header("host").map(|h| hostname(h).to_ascii_lowercase()).unwrap_or_default();
    if host != "127.0.0.1" && host != "localhost" {
        return fail(out, ApiError::new(400, "BAD_HOST", "Host 헤더는 127.0.0.1이나 localhost여야 해요."), &[]);
    }
    if req.header("origin").is_some() {
        let e = ApiError::new(
            403,
            "BROWSER_ORIGIN_FORBIDDEN",
            "브라우저에서 보낸 요청은 받지 않아요. CLI나 스크립트에서 호출해 주세요.",
        );
        return fail(out, e, &[]);
    }

    let segs: Option<Vec<String>> = req.path.split('/').filter(|s| !s.is_empty()).map(http::percent_decode).collect();
    let Some(segs) = segs else {
        return fail(out, ApiError::new(400, "BAD_REQUEST", "경로 인코딩이 잘못됐어요."), &[]);
    };
    let (route, params) = match routes::find(&req.method, &segs) {
        routes::Match::Found(r, p) => (r, p),
        routes::Match::WrongMethod(allowed) => {
            let e = ApiError::new(405, "METHOD_NOT_ALLOWED", format!("{} {}는 지원하지 않아요.", req.method, req.path))
                .with_details(json!({ "allowed": allowed }));
            return fail(out, e, &[("Allow", allowed.join(", "))]);
        }
        routes::Match::None => {
            return fail(out, ApiError::not_found("NOT_FOUND", format!("{} 경로는 없어요.", req.path)), &[]);
        }
    };

    if !route.public {
        let expected = ctx.token.lock().clone();
        let ok = match (expected, auth::bearer(req.header("authorization"))) {
            (Some(expected), Some(given)) => auth::token_eq(given, &expected),
            _ => false,
        };
        if !ok {
            let e = ApiError::new(
                401,
                "UNAUTHORIZED",
                "토큰이 없거나 맞지 않아요. Authorization: Bearer <토큰> 헤더를 보내 주세요.",
            )
            .with_details(json!({ "token_file": ctx.token_file.display().to_string() }));
            return fail(out, e, &[("WWW-Authenticate", "Bearer".into())]);
        }
    }

    let body = if req.body.iter().all(u8::is_ascii_whitespace) {
        Value::Null
    } else {
        let ct = req.header("content-type").unwrap_or("").to_ascii_lowercase();
        if !ct.starts_with("application/json") {
            let e = ApiError::new(415, "UNSUPPORTED_MEDIA_TYPE", "본문은 Content-Type: application/json으로 보내 주세요.");
            return fail(out, e, &[]);
        }
        match serde_json::from_slice(&req.body) {
            Ok(v) => v,
            Err(e) => return fail(out, ApiError::new(400, "INVALID_JSON", format!("JSON 본문을 읽지 못했어요: {e}")), &[]),
        }
    };
    let r = Req { params, query: req.query.clone(), body };

    match route.handler {
        Handler::Json(f) => match f(ctx, &r) {
            Ok(data) => {
                let _ = http::write_json(out, 200, &http::ok_envelope(data), id, &[]);
                200
            }
            Err(e) => {
                if e.status >= 500 {
                    tracing::warn!("로컬 API {} {} 처리 중 오류: {}", req.method, req.path, e.message);
                }
                fail(out, e, &[])
            }
        },
        Handler::Raw(f) => {
            let _ = http::write_json(out, 200, &f(ctx), id, &[]);
            200
        }
        Handler::Stream(f) => match f(ctx, &r, out, id, stop) {
            Ok(()) => 200,
            Err(e) => fail(out, e, &[]),
        },
    }
}
