//! 서버 쪽 HTTP/1.1. 요청 하나 읽고, 응답 하나 쓰고, 연결을 닫는다(keep-alive 없음).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

pub const MAX_HEAD: usize = 16 * 1024;
pub const MAX_BODY: usize = 1024 * 1024;

/// `{ok:false, error:{code, message, details?}}`로 나가는 오류. message는 사용자에게 그대로 보인다.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    pub details: Option<Value>,
}

impl ApiError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self {
        Self { status, code, message: message.into(), details: None }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(400, "VALIDATION_ERROR", message)
    }

    pub fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(404, code, message)
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(409, code, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(500, "INTERNAL", message)
    }

    pub fn no_scene() -> Self {
        Self::conflict("NO_SCENE_OPEN", "열린 씬이 없어요. 먼저 씬을 열어 주세요.")
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}

pub struct Request {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    /// 이름은 소문자
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// 요청 하나를 읽는다. 상대가 아무것도 안 보내고 닫았으면 `Ok(None)`.
pub fn read_request(stream: &mut impl Read) -> Result<Option<Request>, ApiError> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let (head_len, method, target, headers) = loop {
        let n = match stream.read(&mut chunk) {
            Ok(0) if buf.is_empty() => return Ok(None),
            Ok(0) => return Err(ApiError::new(400, "BAD_REQUEST", "요청이 중간에 끊겼어요.")),
            Ok(n) => n,
            Err(e) if buf.is_empty() => {
                tracing::debug!("API 요청을 읽지 못했어요: {e}");
                return Ok(None);
            }
            Err(_) => return Err(ApiError::new(408, "TIMEOUT", "요청을 다 받기 전에 시간이 지났어요.")),
        };
        buf.extend_from_slice(&chunk[..n]);
        let mut raw = [httparse::EMPTY_HEADER; 64];
        let mut req = httparse::Request::new(&mut raw);
        match req.parse(&buf) {
            Ok(httparse::Status::Complete(len)) => {
                let headers = req
                    .headers
                    .iter()
                    .map(|h| (h.name.to_ascii_lowercase(), String::from_utf8_lossy(h.value).trim().to_string()))
                    .collect::<Vec<_>>();
                break (len, req.method.unwrap_or("GET").to_string(), req.path.unwrap_or("/").to_string(), headers);
            }
            Ok(httparse::Status::Partial) if buf.len() > MAX_HEAD => {
                return Err(ApiError::new(431, "HEADERS_TOO_LARGE", "요청 헤더가 너무 커요."));
            }
            Ok(httparse::Status::Partial) => continue,
            Err(e) => return Err(ApiError::new(400, "BAD_REQUEST", format!("HTTP 요청을 읽지 못했어요: {e}"))),
        }
    };

    let find = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    if find("transfer-encoding").is_some() {
        return Err(ApiError::new(411, "LENGTH_REQUIRED", "본문은 Content-Length와 함께 보내 주세요."));
    }
    let len: usize = match find("content-length") {
        Some(v) => v.parse().map_err(|_| ApiError::new(400, "BAD_REQUEST", "Content-Length 값이 잘못됐어요."))?,
        None => 0,
    };
    if len > MAX_BODY {
        return Err(ApiError::new(413, "PAYLOAD_TOO_LARGE", format!("본문은 {MAX_BODY}바이트까지 보낼 수 있어요."))
            .with_details(json!({ "max": MAX_BODY })));
    }
    let mut body = buf.split_off(head_len);
    while body.len() < len {
        let n = stream
            .read(&mut chunk)
            .map_err(|_| ApiError::new(408, "TIMEOUT", "본문을 다 받기 전에 시간이 지났어요."))?;
        if n == 0 {
            return Err(ApiError::new(400, "BAD_REQUEST", "본문이 Content-Length보다 짧아요."));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), parse_query(q)?),
        None => (target, BTreeMap::new()),
    };
    Ok(Some(Request { method: method.to_ascii_uppercase(), path, query, headers, body }))
}

fn parse_query(q: &str) -> Result<BTreeMap<String, String>, ApiError> {
    let mut out = BTreeMap::new();
    for pair in q.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let bad = || ApiError::new(400, "BAD_REQUEST", "쿼리 문자열 인코딩이 잘못됐어요.");
        let k = percent_decode(&k.replace('+', " ")).ok_or_else(bad)?;
        let v = percent_decode(&v.replace('+', " ")).ok_or_else(bad)?;
        // 같은 키가 여러 번 오면 첫 값
        out.entry(k).or_insert(v);
    }
    Ok(out)
}

pub fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &c in s.as_bytes() {
        if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~') {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "",
    }
}

pub fn write_head(
    out: &mut impl Write,
    status: u16,
    content_type: &str,
    len: Option<usize>,
    request_id: &str,
    extra: &[(&str, String)],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nCache-Control: no-store\r\nConnection: close\r\nX-Request-Id: {request_id}\r\n",
        reason(status)
    );
    if let Some(n) = len {
        head.push_str(&format!("Content-Length: {n}\r\n"));
    }
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    out.write_all(head.as_bytes())
}

pub fn write_json(
    out: &mut impl Write,
    status: u16,
    body: &Value,
    request_id: &str,
    extra: &[(&str, String)],
) -> std::io::Result<()> {
    let text = serde_json::to_vec(body).unwrap_or_default();
    write_head(out, status, "application/json; charset=utf-8", Some(text.len()), request_id, extra)?;
    out.write_all(&text)?;
    out.flush()
}

pub fn ok_envelope(data: Value) -> Value {
    json!({ "ok": true, "data": data, "ts": now_ms() })
}

pub fn error_envelope(e: &ApiError) -> Value {
    let mut err = json!({ "code": e.code, "message": e.message });
    if let Some(d) = &e.details {
        err["details"] = d.clone();
    }
    json!({ "ok": false, "error": err, "ts": now_ms() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_request_with_body_and_query() {
        let raw = b"POST /v1/x?a=1&b=%ED%95%9C+%EA%B8%80&a=2 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 7\r\n\r\n{\"k\":1}";
        let req = read_request(&mut &raw[..]).unwrap().unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/x");
        assert_eq!(req.query["a"], "1");
        assert_eq!(req.query["b"], "한 글");
        assert_eq!(req.header("content-type"), Some("application/json"));
        assert_eq!(req.body, b"{\"k\":1}");
    }

    #[test]
    fn rejects_oversized_and_chunked_bodies() {
        let raw = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
        assert_eq!(read_request(&mut raw.as_bytes()).err().unwrap().status, 413);
        let raw = b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
        assert_eq!(read_request(&mut &raw[..]).err().unwrap().status, 411);
        assert!(read_request(&mut &b""[..]).unwrap().is_none());
    }

    #[test]
    fn percent_roundtrip() {
        let s = "라이브 방송/0412?";
        assert_eq!(percent_decode(&percent_encode(s)).unwrap(), s);
        assert!(percent_decode("%zz").is_none());
    }
}
