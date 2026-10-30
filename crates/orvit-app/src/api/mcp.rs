//! `orvit mcp`: stdin/stdout으로 MCP(JSON-RPC 2.0, 줄 단위)를 말하고 도구 호출은 로컬 API로 넘긴다.
//! 도구 목록은 라우트 표에서 바로 만든다. 앱이 꺼져 있어도 initialize와 tools/list는 된다.

use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::client::Client;
use super::http::percent_encode;
use super::routes::{Route, path_params};
use super::spec;

const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "실행 중인 Orvit Protocol을 로컬 API로 제어해요. 씬이나 액터를 고치기 전에 \
get_current_scene, list_actors로 지금 값을 먼저 읽어 주세요. 녹화와 재생 시작은 실패해도 자동으로 다시 시도하지 마세요.";

pub fn run(client: Client) -> i32 {
    let client = Arc::new(client);
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                write(&out, &error(Value::Null, -32700, format!("JSON을 읽지 못했어요: {e}")));
                continue;
            }
        };
        // 오래 걸리는 도구 호출(녹화 정지, 캡처)이 ping을 막지 않게 따로 돌린다
        if msg.get("method").and_then(Value::as_str) == Some("tools/call") {
            workers.retain(|w| !w.is_finished());
            let (c, o) = (client.clone(), out.clone());
            workers.push(std::thread::spawn(move || {
                if let Some(r) = handle(&c, &msg) {
                    write(&o, &r);
                }
            }));
        } else if let Some(r) = handle_any(&client, &msg) {
            write(&out, &r);
        }
    }
    for w in workers {
        let _ = w.join();
    }
    0
}

fn write(out: &Mutex<std::io::Stdout>, v: &Value) {
    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
    let _ = writeln!(o, "{}", serde_json::to_string(v).unwrap_or_default());
    let _ = o.flush();
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

/// 배치(배열)도 받는다
pub fn handle_any(client: &Client, msg: &Value) -> Option<Value> {
    match msg {
        Value::Array(items) if items.is_empty() => Some(error(Value::Null, -32600, "빈 배치예요.")),
        Value::Array(items) => {
            let out: Vec<Value> = items.iter().filter_map(|m| handle(client, m)).collect();
            (!out.is_empty()).then_some(Value::Array(out))
        }
        _ => handle(client, msg),
    }
}

/// 응답이 필요 없는 알림이면 None
pub fn handle(client: &Client, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // 상대가 보낸 응답(result/error)은 무시
        if msg.get("result").is_some() || msg.get("error").is_some() {
            return None;
        }
        return Some(error(id.unwrap_or(Value::Null), -32600, "method가 없어요."));
    };
    if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error(id.unwrap_or(Value::Null), -32600, "jsonrpc는 \"2.0\"이어야 해요."));
    }
    // notifications/initialized, notifications/cancelled 같은 알림
    let id = id?;
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": spec::tools() })),
        "tools/call" => call_tool(client, &params),
        _ => Err((-32601, format!("'{method}' 메서드는 없어요."))),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, m)) => error(id, code, m),
    })
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| PROTOCOLS.contains(v)).unwrap_or(PROTOCOLS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "orvit", "title": "Orvit Protocol", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn call_tool(client: &Client, params: &Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str).ok_or((-32602, "name이 없어요.".to_string()))?;
    let route = spec::operations()
        .find(|r| r.name == name)
        .ok_or_else(|| (-32602, format!("'{name}' 도구는 없어요.")))?;
    let args = match params.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err((-32602, "arguments는 객체여야 해요.".to_string())),
    };
    let envelope = match route_request(route, args) {
        Err(m) => json!({ "ok": false, "error": { "code": "VALIDATION_ERROR", "message": m } }),
        Ok((path, query, body)) => {
            match client.call(route.method, &path, &query, body.as_ref(), Duration::from_secs(route.timeout + 5)) {
                Ok(env) => env,
                Err(e) => json!({ "ok": false, "error": { "code": "API_UNAVAILABLE", "message": e.message() } }),
            }
        }
    };
    let is_error = envelope.get("ok") != Some(&Value::Bool(true));
    Ok(json!({
        "content": [{ "type": "text", "text": serde_json::to_string(&envelope).unwrap_or_default() }],
        "structuredContent": envelope,
        "isError": is_error,
    }))
}

type HttpCall = (String, Vec<(String, String)>, Option<Value>);

/// 평평한 인자를 경로, 쿼리, 본문으로 나눈다
pub fn route_request(route: &Route, mut args: Map<String, Value>) -> Result<HttpCall, String> {
    let mut path = route.path.to_string();
    for p in path_params(route.path) {
        let v = match args.remove(p) {
            Some(Value::String(s)) if !s.is_empty() => s,
            Some(Value::Number(n)) => n.to_string(),
            _ => return Err(format!("'{p}' 값이 필요해요.")),
        };
        path = path.replace(&format!("{{{p}}}"), &percent_encode(&v));
    }
    if route.method == "GET" || route.method == "DELETE" {
        let query = args
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| (k, if let Value::String(s) = v { s } else { v.to_string() }))
            .collect();
        Ok((path, query, None))
    } else {
        Ok((path, Vec::new(), Some(Value::Object(args))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::routes::ROUTES;

    fn offline() -> Client {
        // 아무도 안 듣는 포트
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        Client::for_port(port, "x".into())
    }

    #[test]
    fn initialize_list_ping_and_errors() {
        let c = offline();
        let r = handle(&c, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"0"}}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "orvit");
        let r = handle(&c, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], PROTOCOLS[0]);

        assert!(handle(&c, &json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        assert_eq!(handle(&c, &json!({"jsonrpc":"2.0","id":"a","method":"ping"})).unwrap()["result"], json!({}));

        let tools = handle(&c, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        let tools = tools["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "get_state"));
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
        assert!(!tools.iter().any(|t| t["name"] == "stream_events" || t["name"] == "get_openapi"));

        assert_eq!(handle(&c, &json!({"jsonrpc":"2.0","id":3,"method":"nope"})).unwrap()["error"]["code"], -32601);
        assert_eq!(handle(&c, &json!({"id":3,"method":"ping"})).unwrap()["error"]["code"], -32600);
        assert_eq!(
            handle(&c, &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope"}})).unwrap()["error"]["code"],
            -32602
        );
        let batch = handle_any(&c, &json!([{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/x"}]));
        assert_eq!(batch.unwrap().as_array().unwrap().len(), 1);
    }

    #[test]
    fn tool_call_without_app_reports_unavailable() {
        let c = offline();
        let r = handle(&c, &json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"get_state","arguments":{}}}))
            .unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert_eq!(r["result"]["structuredContent"]["error"]["code"], "API_UNAVAILABLE");
    }

    #[test]
    fn splits_arguments_into_path_query_and_body() {
        let by = |n: &str| ROUTES.iter().find(|r| r.name == n).unwrap();
        let args = |v: Value| v.as_object().unwrap().clone();
        let (p, q, b) = route_request(by("open_scene"), args(json!({"name":"라이브 1"}))).unwrap();
        assert_eq!(p, "/v1/scenes/%EB%9D%BC%EC%9D%B4%EB%B8%8C%201/open");
        assert!(q.is_empty());
        assert_eq!(b, Some(json!({})));
        let (p, mut q, b) = route_request(by("get_logs"), args(json!({"since": 5, "level": "warn"}))).unwrap();
        assert_eq!(p, "/v1/logs");
        q.sort();
        assert_eq!(q, vec![("level".to_string(), "warn".to_string()), ("since".to_string(), "5".to_string())]);
        assert!(b.is_none());
        let (p, _, b) = route_request(by("put_actor"), args(json!({"id": 2, "name": "Kim"}))).unwrap();
        assert_eq!(p, "/v1/actors/2");
        assert_eq!(b, Some(json!({"name":"Kim"})));
        assert!(route_request(by("get_actor"), Map::new()).is_err());
    }
}
