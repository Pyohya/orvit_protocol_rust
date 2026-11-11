//! 실제 서버를 빈 포트에 띄우고 headless 호스트(진짜 Runtime)로 라우트, 인증, 응답 모양을 확인한다.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use orvit_core::config::{self, Settings};
use orvit_core::logbuf::{Level, LogBuffer};
use serde_json::{Value, json};

use super::client::Client;
use super::{ApiServer, HeadlessHost, Host, mcp};
use crate::paths::AppPaths;

struct Env {
    dir: PathBuf,
    host: Arc<HeadlessHost>,
    server: ApiServer,
    client: Client,
    port: u16,
    token: String,
}

impl Env {
    fn new() -> Self {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("orvit-api-{n}"));
        let paths = AppPaths::resolve(Some(dir.clone()));
        // 포트 0이면 설정을 바꿔도 리스너가 그대로다
        let mut s = Settings::default();
        s.api.port = 0;
        config::save_json(&paths.settings, &s).unwrap();
        let logs = LogBuffer::new(200);
        let host = Arc::new(HeadlessHost::new(paths, logs, None));
        let server = ApiServer::start(host.clone(), &s.api);
        let st = server.status();
        assert!(st.running, "{:?}", st.error);
        let token = std::fs::read_to_string(&st.token_file).unwrap().trim().to_string();
        let client = Client::for_port(st.port, token.clone());
        Env { dir, host, server, client, port: st.port, token }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        self.client
            .call(method, path, &[], body.as_ref(), Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("{}", e.message()))
    }

    fn get_q(&self, path: &str, q: &[(&str, &str)]) -> Value {
        let q: Vec<(String, String)> = q.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        self.client.call("GET", path, &q, None, Duration::from_secs(30)).unwrap_or_else(|e| panic!("{}", e.message()))
    }

    fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let env = self.call(method, path, body);
        assert_eq!(env["ok"], true, "{method} {path}: {env}");
        assert!(env["ts"].is_u64());
        env["data"].clone()
    }

    fn err(&self, method: &str, path: &str, body: Option<Value>) -> String {
        let env = self.call(method, path, body);
        assert_eq!(env["ok"], false, "{method} {path}: {env}");
        assert!(env["error"]["message"].is_string());
        env["error"]["code"].as_str().unwrap().to_string()
    }

    /// 헤더를 직접 쓰는 요청. (상태 코드, 본문 JSON)
    fn raw(&self, head: &str, body: &str) -> (u16, Value) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        s.write_all(format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).unwrap();
        let text = String::from_utf8_lossy(&buf).into_owned();
        let status = text.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.server.stop();
        if let Some(rt) = self.host.runtime().take() {
            rt.close();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `orvit headless`도 창처럼 로그인과 라이선스가 있어야 씬을 연다
#[test]
fn headless_needs_a_licence_to_open_a_scene() {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("orvit-api-lic-{n}"));
    let paths = AppPaths::resolve(Some(dir.clone()));
    let mut s = Settings::default();
    s.api.port = 0;
    config::save_json(&paths.settings, &s).unwrap();
    crate::scenes::create(&paths, "Live").unwrap();
    // 새 데이터 폴더라 로그인한 적이 없다
    let account = crate::account::Accounts::open(&paths);
    let host = Arc::new(HeadlessHost::licensed(paths, LogBuffer::new(50), None, account));
    let server = ApiServer::start(host.clone(), &s.api);
    let st = server.status();
    let token = std::fs::read_to_string(&st.token_file).unwrap().trim().to_string();
    let client = Client::for_port(st.port, token);
    let env = client
        .call("POST", "/v1/scenes/Live/open", &[], None, Duration::from_secs(10))
        .unwrap_or_else(|e| panic!("{}", e.message()));
    assert_eq!(env["ok"], false, "{env}");
    assert_eq!(env["error"]["code"], "LICENSE_REQUIRED");
    assert!(host.runtime().is_none());
    server.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn auth_host_origin_and_routing() {
    let e = Env::new();
    let t = &e.token;

    let (status, v) = e.raw("GET /health HTTP/1.1\r\nHost: 127.0.0.1", "");
    assert_eq!(status, 200);
    assert_eq!(v["data"]["scene_open"], false);
    assert_eq!(v["data"]["mode"], "headless");

    let (status, v) = e.raw("GET /v1/system/info HTTP/1.1\r\nHost: localhost", "");
    assert_eq!((status, v["error"]["code"].as_str()), (401, Some("UNAUTHORIZED")));
    let (status, _) = e.raw("GET /v1/system/info HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer nope", "");
    assert_eq!(status, 401);
    let (status, v) = e.raw(&format!("GET /v1/system/info HTTP/1.1\r\nHost: 127.0.0.1:1\r\nAuthorization: Bearer {t}"), "");
    assert_eq!(status, 200);
    assert_eq!(v["data"]["version"], env!("CARGO_PKG_VERSION"));

    let (status, v) = e.raw(&format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://evil.example\r\nAuthorization: Bearer {t}"), "");
    assert_eq!((status, v["error"]["code"].as_str()), (403, Some("BROWSER_ORIGIN_FORBIDDEN")));
    let (status, v) = e.raw("GET /health HTTP/1.1\r\nHost: evil.example", "");
    assert_eq!((status, v["error"]["code"].as_str()), (400, Some("BAD_HOST")));

    let (status, _) = e.raw(&format!("GET /v1/nope HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {t}"), "");
    assert_eq!(status, 404);
    let (status, v) = e.raw(&format!("DELETE /v1/state HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {t}"), "");
    assert_eq!((status, v["error"]["details"]["allowed"].clone()), (405, json!(["GET"])));

    let auth = format!("POST /v1/scenes HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {t}");
    let (status, _) = e.raw(&auth, "{\"name\":\"x\"}");
    assert_eq!(status, 415);
    let (status, v) = e.raw(&format!("{auth}\r\nContent-Type: application/json"), "{nope");
    assert_eq!((status, v["error"]["code"].as_str()), (400, Some("INVALID_JSON")));
    let (status, v) = e.raw(&format!("{auth}\r\nContent-Type: application/json"), "{\"name\":\"x\",\"extra\":1}");
    assert_eq!((status, v["error"]["code"].as_str()), (400, Some("VALIDATION_ERROR")));

    let doc = e.call("GET", "/openapi.json", None);
    assert_eq!(doc["openapi"], "3.1.0");
    assert!(doc["paths"]["/v1/scenes/{name}/open"]["post"]["parameters"][0]["in"] == "path");
    let caps = e.ok("GET", "/v1/capabilities", None);
    assert!(caps["operations"].as_array().unwrap().len() > 40);
}

#[test]
fn scenes_actors_settings_recording() {
    let e = Env::new();
    assert_eq!(e.err("GET", "/v1/state", None), "NO_SCENE_OPEN");
    assert_eq!(e.ok("POST", "/v1/scenes", Some(json!({"name": "Live"})))["name"], "Live");
    assert_eq!(e.err("POST", "/v1/scenes", Some(json!({"name": "Live"}))), "ALREADY_EXISTS");
    assert_eq!(e.ok("POST", "/v1/scenes/Live/duplicate", Some(json!({})))["name"], "Live 복사본");
    let list = e.ok("GET", "/v1/scenes", None);
    assert_eq!(list["scenes"].as_array().unwrap().len(), 2);
    assert!(list["current"].is_null());
    assert_eq!(e.err("POST", "/v1/scenes/Nope/open", Some(json!({}))), "SCENE_NOT_FOUND");

    let opened = e.ok("POST", "/v1/scenes/Live/open", Some(json!({})));
    assert_eq!(opened["switched"], false);
    assert_eq!(e.ok("GET", "/health", None)["scene_open"], true);
    assert_eq!(e.err("DELETE", "/v1/scenes/Live", None), "SCENE_IN_USE");
    assert_eq!(e.err("POST", "/v1/scenes/Live/rename", Some(json!({"new_name": "X"}))), "SCENE_IN_USE");

    // 액터
    let a = e.ok("PUT", "/v1/actors/0", Some(json!({"name": "Kim", "outputs": [{"port": 39601}]})));
    assert_eq!((a["created"].clone(), a["actor"]["name"].clone()), (json!(true), json!("Kim")));
    assert_eq!(e.err("PUT", "/v1/actors/1", Some(json!({"outputs": [{"port": 39601}]}))), "PORT_CONFLICT");
    let b = e.ok("PUT", "/v1/actors/1", Some(json!({"outputs": [{"port": 39601}], "allow_conflict": true})));
    assert_eq!(b["warnings"].as_array().unwrap().len(), 1);
    e.ok("PUT", "/v1/actors/1", Some(json!({"outputs": [{"port": 39602}], "enabled": false})));
    assert_eq!(e.err("PUT", "/v1/actors/1", Some(json!({"nmae": "typo"}))), "VALIDATION_ERROR");
    assert_eq!(e.err("PUT", "/v1/actors/1", Some(json!({"body": {"backend": "nope", "id": 1}}))), "VALIDATION_ERROR");
    let actors = e.ok("GET", "/v1/actors", None);
    assert_eq!(actors["actors"].as_array().unwrap().len(), 2);
    assert_eq!(e.ok("GET", "/v1/actors/1", None)["enabled"], false);
    assert_eq!(e.err("GET", "/v1/actors/7", None), "ACTOR_NOT_FOUND");
    let cur = e.ok("GET", "/v1/scenes/current", None);
    assert_eq!(cur["scene"]["actors"].as_array().unwrap().len(), 2);
    let on_disk: orvit_core::config::Scene = config::load_json(&e.host.paths().scene_file("Live")).unwrap();
    assert_eq!(on_disk.actors.len(), 2);

    // 씬 통째로 바꾸기, revision
    let mut scene = cur["scene"].clone();
    scene["actors"].as_array_mut().unwrap().pop();
    let rev = cur["revision"].as_str().unwrap();
    e.ok("PUT", "/v1/scenes/current", Some(json!({"scene": scene, "revision": rev})));
    assert_eq!(e.err("PUT", "/v1/scenes/current", Some(json!({"scene": scene, "revision": rev}))), "REVISION_CONFLICT");
    e.ok("DELETE", "/v1/actors/0", None);
    assert_eq!(e.err("DELETE", "/v1/actors/0", None), "ACTOR_NOT_FOUND");
    e.ok("PUT", "/v1/actors/0", Some(json!({"name": "Kim"})));

    // 상태
    let st = e.ok("GET", "/v1/state", None);
    assert_eq!(st["scene"], "Live");
    assert!(st["actors"].is_array() && st["recording"].is_object());
    assert!(st["actors"][0].get("skeleton").is_none());
    let picked = e.get_q("/v1/state", &[("fields", "recording,output_paused")]);
    assert_eq!(picked["data"].as_object().unwrap().len(), 2);
    assert_eq!(e.get_q("/v1/state", &[("fields", "bogus")])["error"]["code"], "FIELD_UNKNOWN");
    assert!(e.ok("GET", "/v1/metrics", None)["datagrams"].is_u64());
    let src = e.ok("GET", "/v1/sources", None);
    assert_eq!(src["sources"].as_array().unwrap().len(), 6);
    assert_eq!(e.err("POST", "/v1/sources/nope/reconnect", Some(json!({}))), "SOURCE_NOT_FOUND");
    e.ok("POST", "/v1/sources/face/reconnect", Some(json!({})));

    // 설정
    let s = e.ok("GET", "/v1/settings", None);
    let rev = s["revision"].as_str().unwrap().to_string();
    let next = e.ok("PATCH", "/v1/settings", Some(json!({"patch": {"output": {"mirror": true}}, "revision": rev})));
    assert_eq!(next["settings"]["output"]["mirror"], true);
    assert_eq!(e.err("PATCH", "/v1/settings", Some(json!({"patch": {"output": {"mirror": false}}, "revision": rev}))), "REVISION_CONFLICT");
    assert_eq!(e.err("PATCH", "/v1/settings", Some(json!({"patch": {"outptu": {}}}))), "VALIDATION_ERROR");
    let on_disk: Settings = config::load_json(&e.host.paths().settings).unwrap();
    assert!(on_disk.output.mirror);
    assert_eq!(e.ok("POST", "/v1/output/pause", Some(json!({"paused": true})))["paused"], true);

    // 녹화
    assert_eq!(e.err("POST", "/v1/recording/stop", Some(json!({}))), "NOT_RUNNING");
    assert_eq!(e.err("POST", "/v1/recording/start", Some(json!({"actors": [9]}))), "ACTOR_NOT_FOUND");
    let r = e.ok("POST", "/v1/recording/start", Some(json!({"name": "api_take", "fps": 30})));
    assert_eq!(r["recording"]["active"], true);
    assert_eq!(e.err("POST", "/v1/recording/start", Some(json!({}))), "ALREADY_RUNNING");
    std::thread::sleep(Duration::from_millis(200));
    let saved = e.ok("POST", "/v1/recording/stop", Some(json!({})));
    assert!(saved["saved"]["folder"].as_str().unwrap().contains("api_take"));
    assert!(e.ok("GET", "/v1/recording", None)["last"].is_object());
    assert!(e.ok("GET", "/v1/takes", None)["takes"].is_array());
    assert_eq!(e.err("POST", "/v1/takes/export", Some(json!({"take": "../../etc"}))), "TAKE_NOT_FOUND");

    // 재생 없음
    assert_eq!(e.ok("GET", "/v1/playback", None)["player"], Value::Null);
    assert_eq!(e.err("POST", "/v1/playback/pause", Some(json!({}))), "NOT_RUNNING");
    assert_eq!(e.ok("POST", "/v1/playback/stop", Some(json!({})))["stopped"], false);

    // 닫기
    let closed = e.ok("POST", "/v1/scenes/current/close", Some(json!({})));
    assert_eq!(closed["closed"], true);
    assert_eq!(e.err("GET", "/v1/actors", None), "NO_SCENE_OPEN");
    // 허브에서도 설정은 파일로 바뀐다
    e.ok("PATCH", "/v1/settings", Some(json!({"patch": {"output": {"mirror": false}}})));
    let on_disk: Settings = config::load_json(&e.host.paths().settings).unwrap();
    assert!(!on_disk.output.mirror);
    e.ok("DELETE", "/v1/scenes/Live 복사본", None);
}

#[test]
fn logs_self_test_events_and_mcp() {
    let e = Env::new();
    e.host.logs().push(Level::Info, "orvit", "first".into());
    e.host.logs().push(Level::Warn, "orvit", "second".into());
    let l = e.get_q("/v1/logs", &[("level", "warn")])["data"].clone();
    assert_eq!(l["lines"].as_array().unwrap().len(), 1);
    assert_eq!(l["lines"][0]["message"], "second");
    let seq = l["last_seq"].as_u64().unwrap();
    assert!(e.get_q("/v1/logs", &[("since", &seq.to_string())])["data"]["lines"].as_array().unwrap().is_empty());
    assert_eq!(e.get_q("/v1/logs", &[("level", "loud")])["error"]["code"], "VALIDATION_ERROR");

    let t = e.ok("POST", "/v1/diag/self-test", Some(json!({})));
    let items = t["items"].as_array().unwrap();
    let vmc = items.iter().find(|i| i["id"] == "vmc_loopback").unwrap();
    assert_eq!(vmc["ok"], true, "{vmc}");
    assert_eq!(items.iter().find(|i| i["id"] == "scene_issues").unwrap()["skipped"], true);
    assert!(e.ok("GET", "/v1/diag/summary", None)["api"]["running"] == true);

    // SSE: 씬이 없으니 state는 scene_open:false, log는 새 줄
    let mut got = Vec::new();
    let host = e.host.clone();
    let pusher = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        host.logs().push(Level::Info, "orvit", "streamed".into());
    });
    e.client
        .stream("/v1/events", &[("topics".into(), "state,log".into())], |event, v| {
            got.push((event.to_string(), v));
            got.iter().filter(|(ev, _)| ev == "log").count() < 1
        })
        .unwrap_or_else(|e| panic!("{}", e.message()));
    pusher.join().unwrap();
    assert!(got.iter().any(|(ev, v)| ev == "state" && v["scene_open"] == false));
    assert!(got.iter().any(|(ev, v)| ev == "log" && v["message"] == "streamed"));

    // MCP 도구 호출이 실제 API를 탄다
    let r = mcp::handle(&e.client, &json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"create_scene","arguments":{"name":"FromMcp"}}})).unwrap();
    assert_eq!(r["result"]["isError"], false, "{r}");
    let r = mcp::handle(&e.client, &json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"get_scene","arguments":{"name":"FromMcp"}}})).unwrap();
    assert_eq!(r["result"]["structuredContent"]["data"]["scene"]["name"], "FromMcp");
    let r = mcp::handle(&e.client, &json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"get_state"}})).unwrap();
    assert_eq!(r["result"]["isError"], true);
    assert_eq!(r["result"]["structuredContent"]["error"]["code"], "NO_SCENE_OPEN");
}

#[test]
fn sync_restarts_or_closes_the_listener() {
    let e = Env::new();
    let cfg = orvit_core::config::ApiSettings { enabled: false, port: 0 };
    e.server.sync(&cfg);
    let st = e.server.status();
    assert!(!st.running && !st.enabled);
    assert!(TcpStream::connect(("127.0.0.1", e.port)).is_err());
    e.server.sync(&orvit_core::config::ApiSettings { enabled: true, port: 0 });
    let st = e.server.status();
    assert!(st.running);
    let c = Client::for_port(st.port, e.token.clone());
    let env = c.call("GET", "/health", &[], None, Duration::from_secs(5)).unwrap_or_else(|e| panic!("{}", e.message()));
    assert_eq!(env["ok"], true);

    // 다른 프로그램이 쓰는 포트
    let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = busy.local_addr().unwrap().port();
    e.server.sync(&orvit_core::config::ApiSettings { enabled: true, port });
    let st = e.server.status();
    assert!(!st.running);
    assert!(st.error.unwrap().contains(&port.to_string()));
}
