//! CLI와 MCP가 쓰는 작은 HTTP 클라이언트. 127.0.0.1의 로컬 API만 부른다.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use super::http::percent_encode;
use super::{DEFAULT_PORT, TOKEN_FILE};

pub enum ClientError {
    /// 앱에 닿지 못함 (종료 코드 2)
    Connect(String),
    /// 응답이 이상함
    Protocol(String),
}

impl ClientError {
    pub fn message(&self) -> &str {
        match self {
            ClientError::Connect(m) | ClientError::Protocol(m) => m,
        }
    }
}

enum Token {
    Value(String),
    File(PathBuf),
}

pub struct Client {
    pub port: u16,
    token: Token,
}

/// 데이터 폴더. `paths.rs`의 `AppPaths::resolve`와 같은 순서지만 폴더를 만들지 않는다.
fn data_dir(explicit: Option<PathBuf>) -> PathBuf {
    if let Some(d) = explicit {
        return d;
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    if let Some(dir) = exe_dir.filter(|d| d.join("portable.txt").exists() || d.join("data").is_dir()) {
        return dir.join("data");
    }
    directories::ProjectDirs::from("com", "Orvit", "Orvit Protocol")
        .map(|p| p.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("orvit-data"))
}

/// `http://127.0.0.1:9989` 또는 `http://localhost:9989`만 받는다
pub fn parse_url(url: &str) -> Result<u16, String> {
    let bad = || format!("API 주소는 http://127.0.0.1:<포트> 꼴이어야 해요: {url}");
    let rest = url.trim().strip_prefix("http://").ok_or_else(bad)?;
    let rest = rest.trim_end_matches('/');
    let (host, port) = rest.rsplit_once(':').ok_or_else(bad)?;
    if host != "127.0.0.1" && host != "localhost" {
        return Err(bad());
    }
    port.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad)
}

impl Client {
    /// 주소: 인자 > ORVIT_API_URL > 설정 파일의 api.port > 9989
    /// 토큰: 인자 > ORVIT_API_TOKEN > ORVIT_API_TOKEN_FILE > 데이터 폴더의 agent-api.token
    pub fn resolve(url: Option<String>, token: Option<String>, data: Option<PathBuf>) -> Result<Self, String> {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let dir = data_dir(data);
        let port = match url.or_else(|| env("ORVIT_API_URL")) {
            Some(u) => parse_url(&u)?,
            None => orvit_core::config::load_json::<orvit_core::config::Settings>(&dir.join("settings.json"))
                .map(|s| s.api.port)
                .ok()
                .filter(|p| *p > 0)
                .unwrap_or(DEFAULT_PORT),
        };
        let token = match token.or_else(|| env("ORVIT_API_TOKEN")) {
            Some(t) => Token::Value(t.trim().to_string()),
            None => Token::File(env("ORVIT_API_TOKEN_FILE").map(PathBuf::from).unwrap_or_else(|| dir.join(TOKEN_FILE))),
        };
        Ok(Self { port, token })
    }

    #[cfg(test)]
    pub fn for_port(port: u16, token: String) -> Self {
        Self { port, token: Token::Value(token) }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// 파일이면 부를 때마다 읽는다(앱이 토큰을 새로 만들었을 수 있다)
    fn token(&self) -> Option<String> {
        match &self.token {
            Token::Value(v) => Some(v.clone()),
            Token::File(p) => std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
        }
    }

    pub fn token_hint(&self) -> String {
        match &self.token {
            Token::Value(_) => "--token 또는 ORVIT_API_TOKEN으로 준 토큰을 확인해 주세요.".into(),
            Token::File(p) => format!("토큰 파일: {} (--data-dir나 ORVIT_API_TOKEN_FILE로 바꿀 수 있어요)", p.display()),
        }
    }

    fn connect(&self, timeout: Duration) -> Result<TcpStream, ClientError> {
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| {
            ClientError::Connect(format!(
                "{}에 연결하지 못했어요 ({e}). 앱이 켜져 있는지, 설정에서 로컬 API가 켜져 있는지 확인해 주세요.",
                self.base()
            ))
        })?;
        let _ = s.set_read_timeout(Some(timeout));
        let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
        Ok(s)
    }

    fn send_head(
        &self,
        s: &mut TcpStream,
        method: &str,
        target: &str,
        body: Option<&[u8]>,
        accept: &str,
    ) -> Result<(), ClientError> {
        let mut head = format!(
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAccept: {accept}\r\nConnection: close\r\nUser-Agent: orvit/{}\r\n",
            self.port,
            env!("CARGO_PKG_VERSION")
        );
        if let Some(t) = self.token() {
            head.push_str(&format!("Authorization: Bearer {t}\r\n"));
        }
        if let Some(b) = body {
            head.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
        }
        head.push_str("\r\n");
        let io = |e: std::io::Error| ClientError::Connect(format!("요청을 보내지 못했어요: {e}"));
        s.write_all(head.as_bytes()).map_err(io)?;
        if let Some(b) = body {
            s.write_all(b).map_err(io)?;
        }
        s.flush().map_err(io)
    }

    /// 요청 하나를 보내고 응답 봉투를 돌려준다. HTTP 오류 상태여도 봉투면 Ok.
    pub fn call(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        body: Option<&Value>,
        timeout: Duration,
    ) -> Result<Value, ClientError> {
        let target = with_query(path, query);
        let payload = body.map(|b| serde_json::to_vec(b).unwrap_or_default());
        let mut s = self.connect(timeout)?;
        self.send_head(&mut s, method, &target, payload.as_deref(), "application/json")?;
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).map_err(|e| ClientError::Connect(format!("응답을 받지 못했어요: {e}")))?;
        let (status, body) = split_response(&raw)?;
        serde_json::from_slice(body).map_err(|_| {
            ClientError::Protocol(format!(
                "JSON이 아닌 응답이에요 (HTTP {status}): {}",
                String::from_utf8_lossy(&body[..body.len().min(300)])
            ))
        })
    }

    /// SSE를 열고 `(event, data)`마다 `on_event`를 부른다. false를 돌려주면 멈춘다.
    pub fn stream(
        &self,
        path: &str,
        query: &[(String, String)],
        mut on_event: impl FnMut(&str, Value) -> bool,
    ) -> Result<(), ClientError> {
        let mut s = self.connect(Duration::from_secs(60))?;
        self.send_head(&mut s, "GET", &with_query(path, query), None, "text/event-stream")?;
        let mut r = BufReader::new(s);
        let mut status_line = String::new();
        r.read_line(&mut status_line).map_err(|e| ClientError::Connect(e.to_string()))?;
        let status: u16 = status_line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        loop {
            let mut line = String::new();
            if r.read_line(&mut line).map_err(|e| ClientError::Connect(e.to_string()))? == 0 || line.trim().is_empty() {
                break;
            }
        }
        if status != 200 {
            let mut rest = Vec::new();
            let _ = r.read_to_end(&mut rest);
            let v: Value = serde_json::from_slice(&rest).unwrap_or(Value::Null);
            on_event("error", v);
            return Ok(());
        }
        let (mut event, mut data) = (String::from("message"), String::new());
        for line in r.lines() {
            let Ok(line) = line else { break };
            if line.is_empty() {
                if !data.is_empty() {
                    let v = serde_json::from_str(&data).unwrap_or(Value::String(data.clone()));
                    if !on_event(&event, v) {
                        return Ok(());
                    }
                }
                event = "message".into();
                data.clear();
            } else if let Some(e) = line.strip_prefix("event:") {
                event = e.trim().to_string();
            } else if let Some(d) = line.strip_prefix("data:") {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(d.strip_prefix(' ').unwrap_or(d));
            }
        }
        Ok(())
    }
}

/// 경로에 공백이나 한글이 그대로 와도 보낼 수 있게 인코딩한다(이미 %XX인 건 그대로)
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for &c in path.as_bytes() {
        if c.is_ascii_alphanumeric() || b"-._~/%!$&'()*+,;=:@".contains(&c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

fn with_query(path: &str, query: &[(String, String)]) -> String {
    let path = encode_path(path);
    if query.is_empty() {
        return path;
    }
    let q: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v))).collect();
    format!("{path}?{}", q.join("&"))
}

fn split_response(raw: &[u8]) -> Result<(u16, &[u8]), ClientError> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut resp = httparse::Response::new(&mut headers);
    match resp.parse(raw) {
        Ok(httparse::Status::Complete(n)) => {
            let len = resp
                .headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case("content-length"))
                .and_then(|h| std::str::from_utf8(h.value).ok()?.trim().parse::<usize>().ok());
            let body = &raw[n..];
            Ok((resp.code.unwrap_or(0), len.map(|l| &body[..l.min(body.len())]).unwrap_or(body)))
        }
        _ => Err(ClientError::Protocol("HTTP 응답을 읽지 못했어요.".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_loopback_urls() {
        assert_eq!(parse_url("http://127.0.0.1:9989").unwrap(), 9989);
        assert_eq!(parse_url("http://localhost:1234/").unwrap(), 1234);
        assert!(parse_url("http://192.168.0.2:9989").is_err());
        assert!(parse_url("https://127.0.0.1:9989").is_err());
        assert!(parse_url("http://127.0.0.1").is_err());
    }

    #[test]
    fn builds_query_strings() {
        assert_eq!(with_query("/v1/logs", &[]), "/v1/logs");
        assert_eq!(with_query("/v1/logs", &[("grep".into(), "a b".into())]), "/v1/logs?grep=a%20b");
        assert_eq!(with_query("/v1/scenes/A b", &[]), "/v1/scenes/A%20b");
        assert_eq!(with_query("/v1/scenes/A%20b", &[]), "/v1/scenes/A%20b");
    }
}
