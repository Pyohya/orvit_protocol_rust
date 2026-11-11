//! 라우트 표와 핸들러. 같은 표로 OpenAPI 문서, capabilities, MCP 도구 목록을 만든다.
//!
//! 입력 스키마는 경로 파라미터까지 합친 평평한 객체다. HTTP에서는 경로 파라미터는 경로로,
//! GET/DELETE는 나머지를 쿼리로, 그 밖에는 JSON 본문으로 보낸다.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use orvit_core::config::{self, Actor, OutputTarget, Scene, Settings};
use orvit_core::frame::LinkState;
use orvit_core::logbuf::{Level, LogLine};
use orvit_core::recording::fx::FxSettings;
use orvit_core::recording::session::SessionResult;
use orvit_core::recording::{LoopRange, PlayerCmd};
use orvit_core::telemetry::Telemetry;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::host::Change;
use super::http::ApiError;
use super::server::Ctx;
use super::{API_VERSION, events, spec};
use crate::gui::dto::{IssueDto, LogDto, MonitorDto, PlayerDto, SavedDto, SceneDto, TelemetryDto, secs};
use crate::gui::takes;
use crate::monitor::Monitor;
use crate::runtime::Runtime;
use crate::scenes;
use crate::testsignal::TestSignal;

type R = Result<Value, ApiError>;

pub enum Handler {
    Json(fn(&Ctx, &Req) -> R),
    /// 봉투 없이 그대로 (openapi.json)
    Raw(fn(&Ctx) -> Value),
    /// 응답을 직접 쓴다(SSE). 헤더를 쓰기 전에만 Err를 돌려준다.
    Stream(fn(&Ctx, &Req, &mut TcpStream, &str, &AtomicBool) -> Result<(), ApiError>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    /// 바꾸지만 같은 요청을 다시 보내도 결과가 같다
    Idempotent,
    Write,
    Destructive,
}

impl Kind {
    pub fn annotations(self) -> Value {
        json!({
            "readOnlyHint": self == Kind::Read,
            "destructiveHint": self == Kind::Destructive,
            "idempotentHint": matches!(self, Kind::Read | Kind::Idempotent | Kind::Destructive),
            "openWorldHint": false,
        })
    }
}

pub struct Route {
    pub name: &'static str,
    pub method: &'static str,
    pub path: &'static str,
    pub summary: &'static str,
    pub kind: Kind,
    /// 토큰 없이 받는다
    pub public: bool,
    pub input: fn() -> Value,
    pub handler: Handler,
    /// 클라이언트 쪽 타임아웃(초)
    pub timeout: u64,
}

const fn r(
    name: &'static str,
    method: &'static str,
    path: &'static str,
    kind: Kind,
    summary: &'static str,
    input: fn() -> Value,
    handler: fn(&Ctx, &Req) -> R,
) -> Route {
    Route { name, method, path, summary, kind, public: false, input, handler: Handler::Json(handler), timeout: 30 }
}

use Kind::{Destructive, Idempotent, Read as Get, Write};

pub static ROUTES: &[Route] = &[
    // 앱
    Route { public: true, ..r("get_health", "GET", "/health", Get, "앱이 떠 있는지 확인해요. 토큰이 필요 없어요.", none, health) },
    Route {
        public: true,
        handler: Handler::Raw(spec::openapi),
        ..r("get_openapi", "GET", "/openapi.json", Get, "OpenAPI 3.1 문서예요. 토큰이 필요 없어요.", none, health)
    },
    r("get_info", "GET", "/v1/system/info", Get, "앱 버전, 데이터 폴더, 열린 씬, 계정, API 정보를 보여줘요.", none, info),
    r("get_local_ips", "GET", "/v1/system/local-ips", Get, "이 PC의 IPv4 주소 목록이에요.", none, local_ips),
    r("get_capabilities", "GET", "/v1/capabilities", Get, "모든 작업의 입력 스키마와 동작 힌트예요.", none, capabilities),
    r("list_models", "GET", "/v1/models", Get, "손가락 리타겟 모델 파일 목록이에요.", none, models),
    // 실시간 상태
    r("get_state", "GET", "/v1/state", Get, "소스 연결, 액터 수신률, 출력, 녹화, 재생 같은 실시간 상태예요.", state_input, state),
    r("get_metrics", "GET", "/v1/metrics", Get, "송출 카운터와 액터별 수신률만 간단히 보여줘요.", none, metrics),
    // 설정
    r("get_settings", "GET", "/v1/settings", Get, "전체 설정과 revision을 보여줘요.", none, get_settings),
    r(
        "patch_settings",
        "PATCH",
        "/v1/settings",
        Idempotent,
        "설정 일부를 바꾸고 바로 적용해요. patch는 JSON merge patch예요. 예: {\"patch\":{\"output\":{\"mirror\":true}}}",
        settings_input,
        patch_settings,
    ),
    r("set_output_paused", "POST", "/v1/output/pause", Idempotent, "VMC 출력을 멈추거나 다시 보내요.", paused_input, set_output_paused),
    // 씬
    r("list_scenes", "GET", "/v1/scenes", Get, "씬 파일 목록과 지금 열린 씬이에요.", none, list_scenes),
    r("create_scene", "POST", "/v1/scenes", Write, "빈 씬 파일을 만들어요. 열지는 않아요.", name_input, create_scene),
    r("get_current_scene", "GET", "/v1/scenes/current", Get, "열린 씬의 내용, 문제 목록, revision이에요.", none, get_current_scene),
    r(
        "put_current_scene",
        "PUT",
        "/v1/scenes/current",
        Idempotent,
        "열린 씬 내용을 통째로 바꾸고 저장해요. 보통은 put_actor가 더 편해요.",
        scene_put_input,
        put_current_scene,
    ),
    r("close_scene", "POST", "/v1/scenes/current/close", Write, "열린 씬을 닫고 엔진과 소스를 멈춰요. GUI는 허브로 돌아가요.", none, close_scene),
    r("get_scene", "GET", "/v1/scenes/{name}", Get, "씬 파일 내용을 보여줘요.", scene_name_input, get_scene),
    r("delete_scene", "DELETE", "/v1/scenes/{name}", Destructive, "씬 파일을 지워요. 열린 씬은 지울 수 없어요.", scene_name_input, delete_scene),
    r("open_scene", "POST", "/v1/scenes/{name}/open", Idempotent, "씬을 열어요. 이미 열린 씬이 있으면 그 자리에서 바꿔요.", scene_name_input, open_scene),
    r("rename_scene", "POST", "/v1/scenes/{name}/rename", Write, "씬 이름을 바꿔요. 열린 씬은 바꿀 수 없어요.", rename_input, rename_scene),
    r("duplicate_scene", "POST", "/v1/scenes/{name}/duplicate", Write, "씬을 복사해요.", scene_name_input, duplicate_scene),
    // 액터
    r("list_actors", "GET", "/v1/actors", Get, "열린 씬의 액터와 실시간 수신률이에요.", none, list_actors),
    r("get_actor", "GET", "/v1/actors/{id}", Get, "액터 하나를 보여줘요.", actor_id_input, get_actor),
    r(
        "put_actor",
        "PUT",
        "/v1/actors/{id}",
        Idempotent,
        "액터를 만들거나 일부 필드만 바꿔요. 다른 액터와 출력 포트가 겹치면 allow_conflict 없이는 거절해요.",
        actor_input,
        put_actor,
    ),
    r("delete_actor", "DELETE", "/v1/actors/{id}", Destructive, "액터를 씬에서 지워요.", actor_id_input, delete_actor),
    // 소스
    r("list_sources", "GET", "/v1/sources", Get, "트래킹 소스의 켜짐, 연결 상태, 발견한 대상이에요.", none, list_sources),
    r("reconnect_source", "POST", "/v1/sources/{key}/reconnect", Idempotent, "소스를 다시 연결해요.", source_input, reconnect_source),
    // 녹화
    r("get_recording", "GET", "/v1/recording", Get, "녹화 상태와 마지막으로 저장한 결과예요.", none, get_recording),
    r("start_recording", "POST", "/v1/recording/start", Write, "녹화를 시작해요. actors를 비우면 켜진 액터 전부예요.", record_input, start_recording),
    Route {
        // 긴 테이크는 압축에 시간이 걸린다 (runtime::wait_saved와 같은 한도)
        timeout: 600,
        ..r("stop_recording", "POST", "/v1/recording/stop", Write, "녹화를 멈추고 저장해요.", none, stop_recording)
    },
    // 테이크
    r("list_takes", "GET", "/v1/takes", Get, "녹화 폴더의 테이크 목록이에요.", none, list_takes),
    Route {
        timeout: 300,
        ..r("export_take", "POST", "/v1/takes/export", Write, "테이크를 BVH, FBX, Unity .anim(얼굴)으로 내보내요. 파일은 테이크 옆에 생겨요.", export_input, export_take)
    },
    // 재생
    r("get_playback", "GET", "/v1/playback", Get, "재생 상태예요.", none, get_playback),
    Route {
        timeout: 60,
        ..r("start_playback", "POST", "/v1/playback/start", Write, "테이크를 재생해요. 이름이나 녹화 폴더 안의 경로를 받아요.", play_input, start_playback)
    },
    r("stop_playback", "POST", "/v1/playback/stop", Idempotent, "재생을 멈춰요.", none, stop_playback),
    r("pause_playback", "POST", "/v1/playback/pause", Idempotent, "재생을 일시정지해요.", none, pause_playback),
    r("resume_playback", "POST", "/v1/playback/resume", Idempotent, "일시정지한 재생을 이어가요.", none, resume_playback),
    r("seek_playback", "POST", "/v1/playback/seek", Idempotent, "재생 위치를 옮겨요(ms).", seek_input, seek_playback),
    r("set_playback_speed", "POST", "/v1/playback/speed", Idempotent, "재생 속도를 바꿔요(0.1~4).", speed_input, set_playback_speed),
    r("set_playback_loop", "POST", "/v1/playback/loop", Idempotent, "반복 재생을 켜고 끄거나 구간을 정해요.", loop_input, set_playback_loop),
    r("mute_track", "POST", "/v1/playback/mute", Idempotent, "멀티트랙 재생에서 트랙 하나를 끄거나 켜요.", mute_input, mute_track),
    r("set_playback_fx", "POST", "/v1/playback/fx", Idempotent, "재생 필터(스무딩, 노이즈 제거, 스텝)를 바꿔요.", fx_input, set_playback_fx),
    // 로그
    r("get_logs", "GET", "/v1/logs", Get, "앱 로그예요. since로 이어서 받을 수 있어요.", logs_input, get_logs),
    r("clear_logs", "DELETE", "/v1/logs", Destructive, "화면 로그를 비워요. 로그 파일은 그대로예요.", none, clear_logs),
    // 진단
    r("tail_log_file", "GET", "/v1/diag/logs", Get, "로그 파일(orvit.log) 끝부분이에요.", log_file_input, tail_log_file),
    r("get_diag_summary", "GET", "/v1/diag/summary", Get, "버전, 씬, 소스, 출력, 녹화, API, 최근 경고를 한 번에 보여줘요.", none, diag_summary),
    Route {
        timeout: 60,
        ..r("run_self_test", "POST", "/v1/diag/self-test", Idempotent, "설정 파일, 씬 파일, 모델, 대상 주소, 토큰, VMC 루프백을 점검해요.", none, self_test)
    },
    Route {
        timeout: 60,
        ..r("capture_vmc", "POST", "/v1/diag/vmc-capture", Idempotent, "UDP 포트에 들어오는 VMC를 잠시 받아 분석해요.", capture_input, capture_vmc)
    },
    // 이벤트 스트림 (MCP 도구 아님)
    Route {
        handler: Handler::Stream(events::stream),
        ..r("stream_events", "GET", "/v1/events", Get, "SSE로 state, log, sources 이벤트를 계속 보내요.", events::input, health)
    },
];

pub enum Match {
    Found(&'static Route, Vec<(&'static str, String)>),
    WrongMethod(Vec<&'static str>),
    None,
}

/// 표 순서대로 찾는다. `/v1/scenes/current`가 `/v1/scenes/{name}`보다 앞에 있어야 한다.
pub fn find(method: &str, segs: &[String]) -> Match {
    let mut allowed = Vec::new();
    for route in ROUTES {
        if let Some(params) = match_path(route.path, segs) {
            if route.method == method {
                return Match::Found(route, params);
            }
            allowed.push(route.method);
        }
    }
    if allowed.is_empty() { Match::None } else { Match::WrongMethod(allowed) }
}

pub fn path_params(path: &'static str) -> impl Iterator<Item = &'static str> {
    path.split('/').filter_map(|s| s.strip_prefix('{')?.strip_suffix('}'))
}

fn match_path(pattern: &'static str, segs: &[String]) -> Option<Vec<(&'static str, String)>> {
    let pat: Vec<&'static str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    if pat.len() != segs.len() {
        return None;
    }
    let mut params = Vec::new();
    for (p, s) in pat.iter().zip(segs) {
        match p.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
            Some(name) => params.push((name, s.clone())),
            None if p != s => return None,
            None => {}
        }
    }
    Some(params)
}

pub struct Req {
    pub params: Vec<(&'static str, String)>,
    pub query: BTreeMap<String, String>,
    pub body: Value,
}

impl Req {
    pub fn param(&self, name: &str) -> &str {
        self.params.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }

    pub fn q_str(&self, key: &str) -> Option<&str> {
        self.query.get(key).map(String::as_str).filter(|s| !s.is_empty())
    }

    pub fn q_u64(&self, key: &str) -> Result<Option<u64>, ApiError> {
        self.q_str(key)
            .map(|s| s.parse().map_err(|_| ApiError::invalid(format!("'{key}'는 0 이상의 정수여야 해요."))))
            .transpose()
    }

    pub fn q_bool(&self, key: &str) -> Result<Option<bool>, ApiError> {
        self.q_str(key)
            .map(|s| match s.to_ascii_lowercase().as_str() {
                "1" | "true" | "yes" | "on" => Ok(true),
                "0" | "false" | "no" | "off" => Ok(false),
                _ => Err(ApiError::invalid(format!("'{key}'는 true나 false여야 해요."))),
            })
            .transpose()
    }

    pub fn body<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        let v = if self.body.is_null() { json!({}) } else { self.body.clone() };
        serde_json::from_value(v).map_err(|e| ApiError::invalid(format!("본문이 맞지 않아요: {e}")))
    }
}

// ---------------------------------------------------------------------------------------
// 입력 스키마
// ---------------------------------------------------------------------------------------

pub fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn none() -> Value {
    schema(json!({}), &[])
}

fn state_input() -> Value {
    schema(
        json!({
            "fields": { "type": "string", "description": "쉼표로 구분한 최상위 키만 받아요. 예: actors,recording" },
            "skeleton": { "type": "boolean", "description": "액터 뼈대 좌표까지 받아요(기본 false)" },
        }),
        &[],
    )
}

fn settings_input() -> Value {
    schema(
        json!({
            "patch": { "type": "object", "description": "바꿀 부분만 담은 설정 객체. null은 기본값으로 되돌려요." },
            "revision": { "type": "string", "description": "get_settings의 revision. 주면 그사이 바뀐 경우 거절해요." },
        }),
        &["patch"],
    )
}

fn paused_input() -> Value {
    schema(json!({ "paused": { "type": "boolean" } }), &["paused"])
}

fn name_input() -> Value {
    schema(json!({ "name": { "type": "string", "minLength": 1 } }), &["name"])
}

fn scene_name_input() -> Value {
    schema(json!({ "name": { "type": "string", "minLength": 1, "description": "씬 이름" } }), &["name"])
}

fn rename_input() -> Value {
    schema(
        json!({
            "name": { "type": "string", "minLength": 1, "description": "지금 씬 이름" },
            "new_name": { "type": "string", "minLength": 1 },
        }),
        &["name", "new_name"],
    )
}

fn scene_put_input() -> Value {
    schema(
        json!({
            "scene": { "type": "object", "description": "get_current_scene의 scene과 같은 모양" },
            "revision": { "type": "string" },
        }),
        &["scene"],
    )
}

fn actor_id_input() -> Value {
    schema(json!({ "id": { "type": "integer", "minimum": 0 } }), &["id"])
}

fn actor_input() -> Value {
    let id = json!({ "type": ["integer", "null"], "minimum": 0 });
    schema(
        json!({
            "id": { "type": "integer", "minimum": 0 },
            "name": { "type": "string" },
            "enabled": { "type": "boolean" },
            "body": {
                "type": ["object", "null"],
                "description": "바디 소스. 예: {\"backend\":\"chingmu\",\"id\":1}",
                "properties": {
                    "backend": { "enum": ["chingmu", "optitrack", "vicon", "vmc_in"] },
                    "id": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" },
                },
            },
            "face": id,
            "fingers": id,
            "fingers_left": id,
            "fingers_right": id,
            "finger_model": { "type": "string", "description": "models 폴더의 파일 이름. 비우면 기본 모델" },
            "finger_amplify": { "type": "number" },
            "thumb_amplify": { "type": ["number", "null"] },
            "face_amplify": { "type": "number" },
            "outputs": {
                "type": "array",
                "description": "첫 항목이 주 출력이에요. host를 빼면 기본 대상 IP로 보내요.",
                "items": {
                    "type": "object",
                    "properties": { "host": { "type": "string" }, "port": { "type": "integer", "minimum": 1, "maximum": 65535 } },
                    "required": ["port"],
                },
            },
            "allow_conflict": { "type": "boolean", "description": "다른 액터와 포트가 겹쳐도 저장" },
        }),
        &["id"],
    )
}

fn source_input() -> Value {
    schema(
        json!({ "key": { "enum": SOURCES.iter().map(|(k, _)| *k).collect::<Vec<_>>() } }),
        &["key"],
    )
}

fn record_input() -> Value {
    schema(
        json!({
            "name": { "type": "string", "description": "테이크 이름. 비우면 씬 이름과 시각으로 지어요." },
            "actors": { "type": "array", "items": { "type": "integer", "minimum": 0 } },
            "fps": { "type": "number", "minimum": 1, "maximum": 240 },
        }),
        &[],
    )
}

fn export_input() -> Value {
    schema(
        json!({
            "take": { "type": "string", "description": "테이크 이름, 또는 녹화 폴더 안의 .orvs/.orv 경로" },
            "format": { "enum": ["bvh", "fbx", "anim"], "description": "기본 bvh. anim은 Unity 얼굴 애니메이션" },
            "character": { "type": "string", "description": "fbx: 이 캐릭터 FBX에 애니메이션을 입혀요. 비우면 본만" },
            "mesh_path": { "type": "string", "description": "anim: Animator 기준 얼굴 메시 경로. 예: Body/Face" },
        }),
        &["take"],
    )
}

fn play_input() -> Value {
    schema(
        json!({
            "take": { "type": "string", "description": "테이크 이름, 또는 녹화 폴더 안의 .orvs/.orv 경로" },
            "loop": { "type": "boolean" },
            "speed": { "type": "number", "minimum": 0.1, "maximum": 4 },
        }),
        &["take"],
    )
}

fn seek_input() -> Value {
    schema(json!({ "ms": { "type": "number", "minimum": 0 } }), &["ms"])
}

fn speed_input() -> Value {
    schema(json!({ "speed": { "type": "number", "minimum": 0.1, "maximum": 4 } }), &["speed"])
}

fn loop_input() -> Value {
    schema(
        json!({
            "on": { "type": "boolean" },
            "start_ms": { "type": "number", "minimum": 0 },
            "end_ms": { "type": "number", "minimum": 0 },
        }),
        &["on"],
    )
}

fn mute_input() -> Value {
    schema(json!({ "track": { "type": "integer", "minimum": 0 }, "muted": { "type": "boolean" } }), &["track", "muted"])
}

fn fx_input() -> Value {
    schema(json!({ "fx": { "type": "object", "description": "get_playback 화면의 재생 필터 설정과 같은 모양" } }), &["fx"])
}

fn logs_input() -> Value {
    schema(
        json!({
            "since": { "type": "integer", "minimum": 0, "description": "이 seq 다음 줄부터" },
            "limit": { "type": "integer", "minimum": 1, "maximum": 5000 },
            "level": { "enum": ["error", "warn", "info", "debug", "trace"], "description": "이 수준 이상만" },
        }),
        &[],
    )
}

fn log_file_input() -> Value {
    schema(
        json!({
            "tail": { "type": "integer", "minimum": 1, "maximum": 5000 },
            "grep": { "type": "string", "description": "이 글자가 들어간 줄만 (대소문자 무시)" },
            "previous": { "type": "boolean", "description": "이전 로그 파일(orvit.log.1)" },
        }),
        &[],
    )
}

fn capture_input() -> Value {
    schema(
        json!({
            "port": { "type": "integer", "minimum": 1, "maximum": 65535 },
            "seconds": { "type": "number", "minimum": 0.2, "maximum": 30 },
        }),
        &["port"],
    )
}

// ---------------------------------------------------------------------------------------
// 공통
// ---------------------------------------------------------------------------------------

fn rt<T>(ctx: &Ctx, f: impl FnOnce(&mut Runtime) -> Result<T, ApiError>) -> Result<T, ApiError> {
    let mut g = ctx.host.runtime();
    f(g.as_mut().ok_or_else(ApiError::no_scene)?)
}

pub fn to_json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// 내용 해시. 그사이 바뀌었는지 확인하는 용도
pub fn revision<T: Serialize>(v: &T) -> String {
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    let h = bytes.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    format!("{h:016x}")
}

fn check_revision<T: Serialize>(given: &Option<String>, cur: &T) -> Result<(), ApiError> {
    let now = revision(cur);
    match given {
        Some(r) if *r != now => Err(ApiError::conflict(
            "REVISION_CONFLICT",
            "그사이 내용이 바뀌었어요. 다시 읽고 고쳐 주세요.",
        )
        .with_details(json!({ "revision": now }))),
        _ => Ok(()),
    }
}

/// RFC 7396 JSON merge patch
pub fn merge(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let t = target.as_object_mut().expect("object");
    for (k, v) in p {
        if v.is_null() {
            t.remove(k);
        } else {
            merge(t.entry(k.clone()).or_insert(Value::Null), v);
        }
    }
}

/// 오타 난 키가 조용히 무시되지 않게 막는다.
fn check_known(patch: &Value, target: &Value, at: &str) -> Result<(), ApiError> {
    let (Value::Object(p), Value::Object(t)) = (patch, target) else { return Ok(()) };
    for (k, v) in p {
        let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
        match t.get(k) {
            Some(tv) => check_known(v, tv, &path)?,
            None => return Err(ApiError::invalid(format!("'{path}' 항목은 없어요."))),
        }
    }
    Ok(())
}

pub fn apply_patch<T: Serialize + DeserializeOwned>(cur: &T, patch: &Value) -> Result<T, ApiError> {
    let mut v = to_json(cur);
    check_known(patch, &v, "")?;
    merge(&mut v, patch);
    serde_json::from_value(v).map_err(|e| ApiError::invalid(format!("값이 맞지 않아요: {e}")))
}

fn link(state: &LinkState) -> (&'static str, Option<String>) {
    match state {
        LinkState::Stopped => ("stopped", None),
        LinkState::Connecting => ("connecting", None),
        LinkState::Connected => ("connected", None),
        LinkState::Retrying => ("retrying", None),
        LinkState::Error(e) => ("error", Some(e.clone())),
    }
}

fn issues(scene: &Scene) -> Vec<IssueDto> {
    scene.issues().into_iter().map(|i| IssueDto { actor: i.actor, message: i.message }).collect()
}

fn saved_dto(r: SessionResult) -> SavedDto {
    SavedDto { folder: r.folder.display().to_string(), files: r.files.len(), errors: r.errors }
}

fn load_settings(ctx: &Ctx) -> Result<Settings, ApiError> {
    config::load_json(&ctx.host.paths().settings).map_err(|e| ApiError::internal(e.to_string()))
}

fn actor_missing(id: u32) -> ApiError {
    ApiError::not_found("ACTOR_NOT_FOUND", format!("{id}번 액터가 열린 씬에 없어요."))
}

fn scene_missing(name: &str) -> ApiError {
    ApiError::not_found("SCENE_NOT_FOUND", format!("'{name}' 씬이 없어요."))
}

// ---------------------------------------------------------------------------------------
// 앱
// ---------------------------------------------------------------------------------------

fn health(ctx: &Ctx, _: &Req) -> R {
    let open = ctx.host.runtime().is_some();
    Ok(json!({ "ok": true, "api_version": API_VERSION, "mode": ctx.host.mode(), "scene_open": open }))
}

fn info(ctx: &Ctx, _: &Req) -> R {
    let scene = ctx.host.runtime().as_ref().and_then(|rt| rt.scene_name().map(str::to_string));
    let p = ctx.host.paths();
    let st = ctx.status();
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "api_version": API_VERSION,
        "pid": std::process::id(),
        "uptime_ms": ctx.started.elapsed().as_millis() as u64,
        "mode": ctx.host.mode(),
        "data_dir": p.data.display().to_string(),
        "portable": p.portable,
        "scene": scene,
        "account": ctx.host.account(),
        "api": { "port": st.port, "url": st.url, "token_file": st.token_file },
    }))
}

fn local_ips(_: &Ctx, _: &Req) -> R {
    let ips: Vec<String> = orvit_sources::udp::local_ipv4().iter().map(|i| i.to_string()).collect();
    Ok(json!({ "ips": ips }))
}

fn capabilities(_: &Ctx, _: &Req) -> R {
    Ok(spec::capabilities())
}

fn models(ctx: &Ctx, _: &Req) -> R {
    Ok(json!({ "models": ctx.host.paths().list_models() }))
}

// ---------------------------------------------------------------------------------------
// 상태
// ---------------------------------------------------------------------------------------

pub const STATE_FIELDS: &[&str] = &[
    "scene",
    "sources",
    "discovered",
    "actors",
    "gloves",
    "props",
    "datagrams",
    "pps",
    "send_errors",
    "last_send_error",
    "output_paused",
    "playback_active",
    "recording",
    "face_hz",
    "subject_hz",
    "player",
];

pub fn check_fields(fields: &str) -> Result<(), ApiError> {
    for f in fields.split(',').map(str::trim).filter(|f| !f.is_empty()) {
        if !STATE_FIELDS.contains(&f) {
            return Err(ApiError::new(400, "FIELD_UNKNOWN", format!("'{f}' 키는 없어요."))
                .with_details(json!({ "allowed": STATE_FIELDS })));
        }
    }
    Ok(())
}

pub fn pick_fields(v: Value, fields: Option<&str>) -> Value {
    let (Some(f), Value::Object(mut all)) = (fields.filter(|f| !f.trim().is_empty()), v.clone()) else { return v };
    let mut out = Map::new();
    for key in f.split(',').map(str::trim) {
        if let Some(x) = all.remove(key) {
            out.insert(key.to_string(), x);
        }
    }
    Value::Object(out)
}

pub fn state_value(ctx: &Ctx, skeleton: bool) -> R {
    let (tel, player, scene) = rt(ctx, |rt| {
        Ok((rt.telemetry().read().clone(), rt.player().map(|p| p.status()), rt.scene_name().map(str::to_string)))
    })?;
    let playing = ctx.host.playing().clone();
    let player = player.zip(playing).map(|(s, p)| PlayerDto::new(s, &p));
    let mut v = to_json(&TelemetryDto::new(&tel, 0.0, player));
    v["pps"] = json!(ctx.pps(tel.datagrams));
    v["scene"] = json!(scene);
    if !skeleton && let Some(actors) = v["actors"].as_array_mut() {
        for a in actors {
            if let Some(o) = a.as_object_mut() {
                o.remove("skeleton");
            }
        }
    }
    Ok(v)
}

fn state(ctx: &Ctx, req: &Req) -> R {
    let fields = req.q_str("fields");
    if let Some(f) = fields {
        check_fields(f)?;
    }
    let v = state_value(ctx, req.q_bool("skeleton")?.unwrap_or(false))?;
    Ok(pick_fields(v, fields))
}

fn metrics(ctx: &Ctx, _: &Req) -> R {
    let tel = rt(ctx, |rt| Ok(rt.telemetry().read().clone()))?;
    let actors: Vec<Value> = tel
        .actors
        .iter()
        .map(|a| {
            json!({
                "id": a.id, "name": a.name, "enabled": a.enabled, "body_hz": a.body_hz, "face_hz": a.face_hz,
                "hand_hz": a.hand_hz, "body_age_ms": a.body_age_ms, "frames_sent": a.frames_sent,
                "on_playback": a.on_playback,
            })
        })
        .collect();
    let sources: Map<String, Value> = tel.sources.iter().map(|(k, s)| (k.to_string(), json!(link(&s.state).0))).collect();
    Ok(json!({
        "datagrams": tel.datagrams,
        "bytes": tel.bytes,
        "pps": ctx.pps(tel.datagrams),
        "send_errors": tel.send_errors,
        "last_send_error": tel.last_send_error,
        "output_paused": tel.output_paused,
        "playback_active": tel.playback_active,
        "recording": tel.recording.active,
        "actors": actors,
        "sources": sources,
        "uptime_ms": ctx.started.elapsed().as_millis() as u64,
        "api": { "connections": ctx.connections(), "sse_clients": ctx.sse_clients.load(std::sync::atomic::Ordering::Relaxed) },
    }))
}

// ---------------------------------------------------------------------------------------
// 설정, 출력
// ---------------------------------------------------------------------------------------

fn get_settings(ctx: &Ctx, _: &Req) -> R {
    let s = {
        let g = ctx.host.runtime();
        match g.as_ref() {
            Some(rt) => rt.settings().clone(),
            None => load_settings(ctx)?,
        }
    };
    Ok(json!({ "settings": s, "revision": revision(&s) }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsPatch {
    patch: Value,
    #[serde(default)]
    revision: Option<String>,
}

fn patch_settings(ctx: &Ctx, req: &Req) -> R {
    let b: SettingsPatch = req.body()?;
    if !b.patch.is_object() {
        return Err(ApiError::invalid("patch는 JSON 객체여야 해요."));
    }
    let next = {
        let mut g = ctx.host.runtime();
        let cur = match g.as_ref() {
            Some(rt) => rt.settings().clone(),
            None => load_settings(ctx)?,
        };
        check_revision(&b.revision, &cur)?;
        let next: Settings = apply_patch(&cur, &b.patch)?;
        match g.as_mut() {
            Some(rt) => {
                rt.update_settings(next.clone());
                rt.flush();
            }
            // 허브에 있으면 파일만 바꾼다. 씬을 열 때 읽는다.
            None => config::save_json(&ctx.host.paths().settings, &next).map_err(|e| ApiError::internal(e.to_string()))?,
        }
        next
    };
    ctx.sync(&next.api);
    ctx.host.changed(Change::Workspace);
    Ok(json!({ "settings": next, "revision": revision(&next) }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PausedBody {
    paused: bool,
}

fn set_output_paused(ctx: &Ctx, req: &Req) -> R {
    let b: PausedBody = req.body()?;
    rt(ctx, |rt| {
        rt.set_paused(b.paused);
        Ok(())
    })?;
    Ok(json!({ "paused": b.paused }))
}

// ---------------------------------------------------------------------------------------
// 씬
// ---------------------------------------------------------------------------------------

fn current_name(ctx: &Ctx) -> Option<String> {
    ctx.host.runtime().as_ref().and_then(|rt| rt.scene_name().map(str::to_string))
}

fn list_scenes(ctx: &Ctx, _: &Req) -> R {
    let list: Vec<SceneDto> = scenes::list(ctx.host.paths())
        .into_iter()
        .map(|x| SceneDto { name: x.name, actors: x.actors, ports: x.ports, modified: x.modified.map(secs), error: x.error })
        .collect();
    Ok(json!({ "current": current_name(ctx), "scenes": list }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NameBody {
    name: String,
}

fn create_scene(ctx: &Ctx, req: &Req) -> R {
    let b: NameBody = req.body()?;
    let p = ctx.host.paths();
    if !b.name.trim().is_empty() && p.scene_file(b.name.trim()).exists() {
        return Err(ApiError::conflict("ALREADY_EXISTS", format!("'{}' 씬이 이미 있어요.", b.name.trim())));
    }
    let name = scenes::create(p, &b.name).map_err(ApiError::invalid)?;
    ctx.host.changed(Change::Scenes);
    Ok(json!({ "name": name }))
}

fn get_current_scene(ctx: &Ctx, _: &Req) -> R {
    rt(ctx, |rt| {
        let s = rt.scene();
        Ok(json!({ "name": rt.scene_name(), "scene": s, "issues": issues(s), "revision": revision(s) }))
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenePut {
    scene: Scene,
    #[serde(default)]
    revision: Option<String>,
}

fn put_current_scene(ctx: &Ctx, req: &Req) -> R {
    let b: ScenePut = req.body()?;
    let out = rt(ctx, |rt| {
        check_revision(&b.revision, rt.scene())?;
        rt.update_scene(b.scene);
        rt.flush();
        let s = rt.scene();
        Ok(json!({ "name": rt.scene_name(), "issues": issues(s), "revision": revision(s) }))
    })?;
    ctx.host.changed(Change::Workspace);
    Ok(out)
}

fn close_scene(ctx: &Ctx, _: &Req) -> R {
    let Some(rt) = ctx.host.runtime().take() else {
        return Ok(json!({ "closed": false, "saved": null }));
    };
    *ctx.host.playing() = None;
    let saved = rt.close().map(saved_dto);
    ctx.host.changed(Change::Closed);
    Ok(json!({ "closed": true, "saved": saved }))
}

fn load_scene(ctx: &Ctx, name: &str) -> Result<Scene, ApiError> {
    let file = ctx.host.paths().scene_file(name);
    if !file.exists() {
        return Err(scene_missing(name));
    }
    config::load_json(&file).map_err(|e| ApiError::new(400, "SCENE_INVALID", format!("씬 파일을 읽지 못했어요: {e}")))
}

fn get_scene(ctx: &Ctx, req: &Req) -> R {
    let name = req.param("name");
    let s = load_scene(ctx, name)?;
    Ok(json!({ "name": name, "scene": s, "revision": revision(&s) }))
}

fn not_open(ctx: &Ctx, name: &str, what: &str) -> Result<(), ApiError> {
    if current_name(ctx).as_deref() == Some(name) {
        return Err(ApiError::conflict("SCENE_IN_USE", format!("열린 씬은 {what} 수 없어요. 먼저 닫아 주세요.")));
    }
    Ok(())
}

fn delete_scene(ctx: &Ctx, req: &Req) -> R {
    let name = req.param("name");
    not_open(ctx, name, "지울")?;
    if !ctx.host.paths().scene_file(name).exists() {
        return Err(scene_missing(name));
    }
    scenes::delete(ctx.host.paths(), name).map_err(ApiError::internal)?;
    ctx.host.changed(Change::Scenes);
    Ok(json!({ "deleted": name }))
}

fn open_scene(ctx: &Ctx, req: &Req) -> R {
    let name = req.param("name").to_string();
    load_scene(ctx, &name)?;
    let switched = {
        let mut g = ctx.host.runtime();
        match g.as_mut() {
            Some(rt) => {
                rt.open_scene(&name).map_err(|e| ApiError::internal(format!("씬을 열지 못했어요: {e}")))?;
                true
            }
            None => {
                ctx.host.may_open().map_err(|e| ApiError::new(403, "LICENSE_REQUIRED", e))?;
                let rt = Runtime::open(ctx.host.paths().clone(), &name)
                    .map_err(|e| ApiError::internal(format!("씬을 열지 못했어요: {e}")))?;
                *g = Some(rt);
                false
            }
        }
    };
    ctx.host.changed(Change::Opened);
    Ok(json!({ "name": name, "switched": switched }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameBody {
    new_name: String,
}

fn rename_scene(ctx: &Ctx, req: &Req) -> R {
    let name = req.param("name");
    let b: RenameBody = req.body()?;
    not_open(ctx, name, "이름을 바꿀")?;
    let p = ctx.host.paths();
    if !p.scene_file(name).exists() {
        return Err(scene_missing(name));
    }
    let new = b.new_name.trim();
    if !new.is_empty() && new != name && p.scene_file(new).exists() {
        return Err(ApiError::conflict("ALREADY_EXISTS", format!("'{new}' 씬이 이미 있어요.")));
    }
    let out = scenes::rename(p, name, new).map_err(ApiError::invalid)?;
    ctx.host.changed(Change::Scenes);
    Ok(json!({ "name": out }))
}

fn duplicate_scene(ctx: &Ctx, req: &Req) -> R {
    let name = req.param("name");
    if !ctx.host.paths().scene_file(name).exists() {
        return Err(scene_missing(name));
    }
    let out = scenes::duplicate(ctx.host.paths(), name).map_err(ApiError::internal)?;
    ctx.host.changed(Change::Scenes);
    Ok(json!({ "name": out }))
}

// ---------------------------------------------------------------------------------------
// 액터
// ---------------------------------------------------------------------------------------

fn actor_view(a: &Actor, tel: &Telemetry) -> Value {
    let mut v = to_json(a);
    v["live"] = tel
        .actors
        .iter()
        .find(|t| t.id == a.id)
        .map(|t| {
            json!({
                "body_hz": t.body_hz, "face_hz": t.face_hz, "hand_hz": t.hand_hz, "body_age_ms": t.body_age_ms,
                "frames_sent": t.frames_sent, "targets": t.targets, "on_playback": t.on_playback,
            })
        })
        .unwrap_or(Value::Null);
    v
}

fn actor_id(req: &Req) -> Result<u32, ApiError> {
    req.param("id").parse().map_err(|_| ApiError::invalid("액터 id는 0 이상의 정수여야 해요."))
}

fn list_actors(ctx: &Ctx, _: &Req) -> R {
    rt(ctx, |rt| {
        let tel = rt.telemetry().read().clone();
        let actors: Vec<Value> = rt.scene().actors.iter().map(|a| actor_view(a, &tel)).collect();
        Ok(json!({ "scene": rt.scene_name(), "actors": actors }))
    })
}

fn get_actor(ctx: &Ctx, req: &Req) -> R {
    let id = actor_id(req)?;
    rt(ctx, |rt| {
        let tel = rt.telemetry().read().clone();
        rt.scene().actor(id).map(|a| actor_view(a, &tel)).ok_or_else(|| actor_missing(id))
    })
}

/// 다른 액터와 같은 (호스트, 포트)로 보내는 출력
fn port_collisions(scene: &Scene, actor: &Actor, default_host: &str) -> Vec<Value> {
    let eff = |o: &OutputTarget| {
        let h = o.host.as_deref().map(str::trim).filter(|h| !h.is_empty()).unwrap_or(default_host);
        (h.to_ascii_lowercase(), o.port)
    };
    let mine: Vec<_> = actor.outputs.iter().map(eff).collect();
    scene
        .actors
        .iter()
        .filter(|a| a.id != actor.id)
        .flat_map(|a| {
            a.outputs
                .iter()
                .filter(|o| mine.contains(&eff(o)))
                .map(move |o| json!({ "port": o.port, "actor": a.id, "name": a.name }))
        })
        .collect()
}

fn put_actor(ctx: &Ctx, req: &Req) -> R {
    let id = actor_id(req)?;
    let mut patch = match &req.body {
        Value::Object(m) => m.clone(),
        Value::Null => Map::new(),
        _ => return Err(ApiError::invalid("본문은 JSON 객체여야 해요.")),
    };
    let allow = match patch.remove("allow_conflict") {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(_) => return Err(ApiError::invalid("allow_conflict는 true나 false여야 해요.")),
    };
    patch.remove("id");
    let out = rt(ctx, |rt| {
        let mut scene = rt.scene().clone();
        let existing = scene.actor(id).cloned();
        let created = existing.is_none();
        let base = existing.unwrap_or_else(|| Actor {
            id,
            name: format!("Actor {id}"),
            outputs: vec![OutputTarget::port(scene.next_port())],
            ..Default::default()
        });
        let mut actor: Actor = apply_patch(&base, &Value::Object(patch))?;
        actor.id = id;
        let collisions = port_collisions(&scene, &actor, &rt.settings().output.target_host);
        let mut warnings = Vec::new();
        if !collisions.is_empty() {
            let list: Vec<String> = collisions
                .iter()
                .map(|c| format!("{} (액터 {})", c["port"], c["actor"]))
                .collect();
            if !allow {
                return Err(ApiError::conflict("PORT_CONFLICT", format!("출력 포트가 다른 액터와 겹쳐요: {}", list.join(", ")))
                    .with_details(json!({ "collisions": collisions })));
            }
            warnings.push(format!("포트 겹침을 허용했어요: {}. 받는 앱에서 아바타가 떨릴 수 있어요.", list.join(", ")));
        }
        match scene.actor_mut(id) {
            Some(a) => *a = actor.clone(),
            None => scene.actors.push(actor.clone()),
        }
        rt.update_scene(scene);
        rt.flush();
        let tel = rt.telemetry().read().clone();
        let issues: Vec<IssueDto> = issues(rt.scene()).into_iter().filter(|i| i.actor == Some(id)).collect();
        Ok(json!({ "actor": actor_view(&actor, &tel), "created": created, "issues": issues, "warnings": warnings }))
    })?;
    ctx.host.changed(Change::Workspace);
    Ok(out)
}

fn delete_actor(ctx: &Ctx, req: &Req) -> R {
    let id = actor_id(req)?;
    rt(ctx, |rt| {
        let mut scene = rt.scene().clone();
        let before = scene.actors.len();
        scene.actors.retain(|a| a.id != id);
        if scene.actors.len() == before {
            return Err(actor_missing(id));
        }
        rt.update_scene(scene);
        rt.flush();
        Ok(())
    })?;
    ctx.host.changed(Change::Workspace);
    Ok(json!({ "deleted": id }))
}

// ---------------------------------------------------------------------------------------
// 소스
// ---------------------------------------------------------------------------------------

pub const SOURCES: &[(&str, &str)] = &[
    ("chingmu", "ChingMu"),
    ("optitrack", "OptiTrack"),
    ("vicon", "Vicon"),
    ("vmc_in", "VMC 입력"),
    ("face", "얼굴"),
    ("fingers", "손가락"),
];

fn source_enabled(s: &Settings, key: &str) -> bool {
    match key {
        "chingmu" => s.chingmu.enabled,
        "optitrack" => s.optitrack.enabled,
        "vicon" => s.vicon.enabled,
        "vmc_in" => s.vmc_in.enabled,
        "face" => s.face.enabled,
        "fingers" => s.fingers.enabled,
        _ => false,
    }
}

pub fn sources_list(s: &Settings, tel: &Telemetry) -> Vec<Value> {
    SOURCES
        .iter()
        .map(|(key, label)| {
            let st = tel.sources.get(key);
            let (state, error) = st.map(|x| link(&x.state)).unwrap_or(("stopped", None));
            json!({
                "key": key,
                "label": label,
                "enabled": source_enabled(s, key),
                "state": state,
                "error": error,
                "detail": st.map(|x| x.detail.clone()).unwrap_or_default(),
            })
        })
        .collect()
}

/// SSE용. 씬이 없으면 null
pub fn sources_now(ctx: &Ctx) -> Value {
    let g = ctx.host.runtime();
    match g.as_ref() {
        Some(rt) => json!(sources_list(rt.settings(), &rt.telemetry().read())),
        None => Value::Null,
    }
}

fn list_sources(ctx: &Ctx, _: &Req) -> R {
    rt(ctx, |rt| {
        let tel = rt.telemetry().read().clone();
        let dto = TelemetryDto::new(&tel, 0.0, None);
        Ok(json!({ "sources": sources_list(rt.settings(), &tel), "discovered": dto.discovered }))
    })
}

fn reconnect_source(ctx: &Ctx, req: &Req) -> R {
    let key = req.param("key");
    if !SOURCES.iter().any(|(k, _)| *k == key) {
        return Err(ApiError::not_found("SOURCE_NOT_FOUND", format!("'{key}' 소스는 없어요.")));
    }
    rt(ctx, |rt| {
        rt.reconnect(key);
        Ok(())
    })?;
    Ok(json!({ "reconnected": key }))
}

// ---------------------------------------------------------------------------------------
// 녹화
// ---------------------------------------------------------------------------------------

fn recording_json(tel: &Telemetry) -> Value {
    let r = &tel.recording;
    json!({
        "active": r.active, "take": r.take, "elapsed_s": r.elapsed_s, "frames": r.frames,
        "actors": r.actors, "last_error": r.last_error,
    })
}

fn get_recording(ctx: &Ctx, _: &Req) -> R {
    rt(ctx, |rt| {
        Ok(json!({
            "recording": recording_json(&rt.telemetry().read()),
            "last": rt.last_recording.clone().map(saved_dto),
            "dir": rt.recordings_root().display().to_string(),
        }))
    })
}

#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RecordBody {
    name: String,
    actors: Vec<u32>,
    fps: Option<f32>,
}

fn start_recording(ctx: &Ctx, req: &Req) -> R {
    let b: RecordBody = req.body()?;
    let tel = rt(ctx, |rt| {
        let tel = rt.telemetry();
        if tel.read().recording.active {
            return Err(ApiError::conflict("ALREADY_RUNNING", "이미 녹화 중이에요."));
        }
        if rt.player().is_some() {
            return Err(ApiError::conflict("BUSY", "재생 중에는 녹화할 수 없어요. 재생을 먼저 멈춰 주세요."));
        }
        if let Some(id) = b.actors.iter().find(|id| rt.scene().actor(**id).is_none()) {
            return Err(actor_missing(*id));
        }
        if b.actors.is_empty() && !rt.scene().actors.iter().any(|a| a.enabled) {
            return Err(ApiError::conflict("NO_ACTORS", "녹화할 액터가 없어요. 켜진 액터가 하나도 없어요."));
        }
        let fps = b.fps.unwrap_or(rt.settings().recording.fps);
        if !(1.0..=240.0).contains(&fps) {
            return Err(ApiError::invalid("fps는 1에서 240 사이여야 해요."));
        }
        rt.start_recording(b.name.trim().to_string(), b.actors.clone(), fps)
            .map_err(|e| ApiError::conflict("BUSY", e.to_string()))?;
        Ok(tel)
    })?;
    // 엔진이 명령을 받아 텔레메트리에 반영할 때까지 기다린다
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        if tel.read().recording.active {
            return Ok(json!({ "recording": recording_json(&tel.read()) }));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(ApiError::internal("녹화가 시작되지 않았어요. 로그를 확인해 주세요."))
}

fn stop_recording(ctx: &Ctx, _: &Req) -> R {
    let rx = rt(ctx, |rt| {
        if !rt.telemetry().read().recording.active {
            return Err(ApiError::conflict("NOT_RUNNING", "녹화 중이 아니에요."));
        }
        Ok(rt.begin_stop_recording())
    })?;
    // 긴 테이크는 저장에 시간이 걸린다. 그동안 런타임을 잡고 있으면 화면과 다른 요청이 멈춘다
    let saved = crate::runtime::wait_saved(&rx)
        .ok_or_else(|| ApiError::internal("녹화 결과를 받지 못했어요. 로그를 확인해 주세요."))?;
    if let Some(rt) = ctx.host.runtime().as_mut() {
        rt.last_recording = Some(saved.clone());
    }
    Ok(json!({ "saved": saved_dto(saved) }))
}

// ---------------------------------------------------------------------------------------
// 테이크, 재생
// ---------------------------------------------------------------------------------------

fn recordings_root(ctx: &Ctx) -> PathBuf {
    if let Some(rt) = ctx.host.runtime().as_ref() {
        return rt.recordings_root();
    }
    let s: Settings = config::load_json(&ctx.host.paths().settings).unwrap_or_default();
    ctx.host.paths().recordings_dir(&s.recording.dir)
}

fn list_takes(ctx: &Ctx, _: &Req) -> R {
    let root = recordings_root(ctx);
    Ok(json!({ "root": root.display().to_string(), "takes": takes::scan(&root) }))
}

/// 테이크 이름이나 경로를 녹화 폴더 안의 파일로 바꾼다. 폴더 밖은 거절한다.
pub fn resolve_take(root: &Path, s: &str) -> Result<PathBuf, ApiError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ApiError::invalid("테이크 이름이나 경로를 적어 주세요."));
    }
    // 크래시 뒤 복구한 테이크는 .orv.raw만 있다
    let exists = |p: &Path| p.is_file() || PathBuf::from(format!("{}.raw", p.display())).is_file();
    let given = Path::new(s);
    let found = [given.to_path_buf(), root.join(given)]
        .into_iter()
        .find(|p| exists(p))
        .or_else(|| takes::scan(root).into_iter().find(|t| t.name == s).map(|t| PathBuf::from(t.path)));
    let Some(path) = found else {
        return Err(ApiError::not_found("TAKE_NOT_FOUND", format!("'{s}' 테이크를 찾지 못했어요.")));
    };
    let root_c = root.canonicalize().map_err(|_| ApiError::not_found("TAKE_NOT_FOUND", "녹화 폴더가 없어요."))?;
    let inside = path.parent().and_then(|d| d.canonicalize().ok()).is_some_and(|d| d.starts_with(&root_c));
    if !inside {
        return Err(ApiError::new(400, "INVALID_PATH", "녹화 폴더 밖의 파일은 쓸 수 없어요."));
    }
    Ok(path)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportBody {
    take: String,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    character: Option<String>,
    #[serde(default)]
    mesh_path: Option<String>,
}

fn export_take(ctx: &Ctx, req: &Req) -> R {
    let b: ExportBody = req.body()?;
    let fmt = b.format.as_deref().unwrap_or("bvh").to_ascii_lowercase();
    let path = resolve_take(&recordings_root(ctx), &b.take)?;
    let mut files = Vec::new();
    let mut errors = Vec::new();
    let mut notes = Vec::new();
    let done = |r: Result<takes::ExportDone, String>, files: &mut Vec<String>, notes: &mut Vec<String>| {
        r.map(|d| {
            files.push(format!("{} ({} 프레임)", d.path, d.frames));
            notes.extend(d.notes);
        })
    };
    match fmt.as_str() {
        "bvh" => {
            for r in takes::export_bvh(&path) {
                match r {
                    Ok(f) => files.push(f),
                    Err(e) => errors.push(e),
                }
            }
        }
        "fbx" => {
            let character = b.character.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(Path::new);
            if let Some(c) = character
                && !c.is_file()
            {
                return Err(ApiError::not_found("FILE_NOT_FOUND", format!("캐릭터 FBX가 없어요: {}", c.display())));
            }
            for r in takes::export_fbx(&path, character) {
                if let Err(e) = done(r, &mut files, &mut notes) {
                    errors.push(e);
                }
            }
        }
        "anim" => {
            for r in takes::export_anim(&path, b.mesh_path.as_deref().unwrap_or("")) {
                if let Err(e) = done(r, &mut files, &mut notes) {
                    errors.push(e);
                }
            }
        }
        _ => return Err(ApiError::invalid(format!("'{fmt}' 형식은 없어요. bvh, fbx, anim 중에서 골라 주세요."))),
    }
    if files.is_empty() && !errors.is_empty() {
        return Err(ApiError::new(500, "EXPORT_FAILED", "내보내지 못했어요.").with_details(json!({ "errors": errors })));
    }
    Ok(json!({ "take": path.display().to_string(), "format": fmt, "files": files, "notes": notes, "errors": errors }))
}

fn player_json(ctx: &Ctx) -> R {
    let st = rt(ctx, |rt| Ok(rt.player().map(|p| p.status())))?;
    let playing = ctx.host.playing().clone();
    Ok(json!({ "player": st.zip(playing).map(|(s, p)| PlayerDto::new(s, &p)) }))
}

fn get_playback(ctx: &Ctx, _: &Req) -> R {
    player_json(ctx)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayBody {
    take: String,
    #[serde(default, rename = "loop")]
    looping: bool,
    #[serde(default)]
    speed: Option<f32>,
}

fn check_speed(s: f32) -> Result<(), ApiError> {
    if (0.1..=4.0).contains(&s) { Ok(()) } else { Err(ApiError::invalid("speed는 0.1에서 4 사이여야 해요.")) }
}

fn start_playback(ctx: &Ctx, req: &Req) -> R {
    let b: PlayBody = req.body()?;
    if let Some(s) = b.speed {
        check_speed(s)?;
    }
    let path = resolve_take(&recordings_root(ctx), &b.take)?;
    rt(ctx, |rt| {
        if rt.telemetry().read().recording.active {
            return Err(ApiError::conflict("BUSY", "녹화 중에는 재생할 수 없어요."));
        }
        rt.play(&path).map_err(|e| ApiError::new(400, "PLAYBACK_FAILED", format!("재생하지 못했어요: {e}")))?;
        if b.looping {
            rt.player_cmd(PlayerCmd::Loop(true));
        }
        if let Some(s) = b.speed {
            rt.player_cmd(PlayerCmd::Speed(s));
        }
        Ok(())
    })?;
    *ctx.host.playing() = Some(path);
    std::thread::sleep(Duration::from_millis(50));
    player_json(ctx)
}

fn stop_playback(ctx: &Ctx, _: &Req) -> R {
    let had = rt(ctx, |rt| {
        let had = rt.player().is_some();
        rt.stop_playback();
        Ok(had)
    })?;
    *ctx.host.playing() = None;
    Ok(json!({ "stopped": had }))
}

fn send_player(ctx: &Ctx, cmds: Vec<PlayerCmd>) -> R {
    rt(ctx, |rt| {
        if rt.player().is_none() {
            return Err(ApiError::conflict("NOT_RUNNING", "재생 중인 테이크가 없어요."));
        }
        for c in cmds {
            rt.player_cmd(c);
        }
        Ok(())
    })?;
    // 플레이어 스레드가 다음 프레임에 반영한다
    std::thread::sleep(Duration::from_millis(50));
    player_json(ctx)
}

fn pause_playback(ctx: &Ctx, _: &Req) -> R {
    send_player(ctx, vec![PlayerCmd::Pause])
}

fn resume_playback(ctx: &Ctx, _: &Req) -> R {
    send_player(ctx, vec![PlayerCmd::Play])
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SeekBody {
    ms: f64,
}

fn seek_playback(ctx: &Ctx, req: &Req) -> R {
    let b: SeekBody = req.body()?;
    if !b.ms.is_finite() || b.ms < 0.0 {
        return Err(ApiError::invalid("ms는 0 이상이어야 해요."));
    }
    send_player(ctx, vec![PlayerCmd::Seek(b.ms)])
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeedBody {
    speed: f32,
}

fn set_playback_speed(ctx: &Ctx, req: &Req) -> R {
    let b: SpeedBody = req.body()?;
    check_speed(b.speed)?;
    send_player(ctx, vec![PlayerCmd::Speed(b.speed)])
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LoopBody {
    on: bool,
    #[serde(default)]
    start_ms: Option<f64>,
    #[serde(default)]
    end_ms: Option<f64>,
}

fn set_playback_loop(ctx: &Ctx, req: &Req) -> R {
    let b: LoopBody = req.body()?;
    let range = match (b.start_ms, b.end_ms) {
        (Some(a), Some(z)) if a >= 0.0 && z > a => Some(LoopRange { start_ms: a, end_ms: z }),
        (None, None) => None,
        _ => return Err(ApiError::invalid("구간은 start_ms와 end_ms를 함께, end_ms가 더 크게 적어 주세요.")),
    };
    send_player(ctx, vec![PlayerCmd::Loop(b.on), PlayerCmd::LoopRange(range.filter(|_| b.on))])
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MuteBody {
    track: usize,
    muted: bool,
}

fn mute_track(ctx: &Ctx, req: &Req) -> R {
    let b: MuteBody = req.body()?;
    let tracks = rt(ctx, |rt| Ok(rt.player().map(|p| p.status().tracks.len()).unwrap_or(0)))?;
    if tracks > 0 && b.track >= tracks {
        return Err(ApiError::invalid(format!("track은 0에서 {} 사이여야 해요.", tracks - 1)));
    }
    send_player(ctx, vec![PlayerCmd::Mute { track: b.track, muted: b.muted }])
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FxBody {
    fx: FxSettings,
}

fn set_playback_fx(ctx: &Ctx, req: &Req) -> R {
    let b: FxBody = req.body()?;
    send_player(ctx, vec![PlayerCmd::Fx(b.fx)])
}

// ---------------------------------------------------------------------------------------
// 로그
// ---------------------------------------------------------------------------------------

fn level_str(l: Level) -> &'static str {
    match l {
        Level::Error => "error",
        Level::Warn => "warn",
        Level::Info => "info",
        Level::Debug => "debug",
        Level::Trace => "trace",
    }
}

pub fn log_dto(l: LogLine) -> LogDto {
    LogDto { seq: l.seq, at: secs(l.at), level: level_str(l.level), target: l.target, message: l.message }
}

fn get_logs(ctx: &Ctx, req: &Req) -> R {
    let since = req.q_u64("since")?.unwrap_or(0);
    let limit = req.q_u64("limit")?.unwrap_or(200).clamp(1, 5000) as usize;
    let min = match req.q_str("level") {
        None => Level::Trace,
        Some(s) => [Level::Error, Level::Warn, Level::Info, Level::Debug, Level::Trace]
            .into_iter()
            .find(|l| level_str(*l) == s.to_ascii_lowercase())
            .ok_or_else(|| ApiError::invalid("level은 error, warn, info, debug, trace 중 하나여야 해요."))?,
    };
    let logs = ctx.host.logs();
    let mut lines: Vec<LogDto> = logs.since(since).into_iter().filter(|l| l.level >= min).map(log_dto).collect();
    if lines.len() > limit {
        lines.drain(..lines.len() - limit);
    }
    Ok(json!({ "lines": lines, "last_seq": logs.last_seq() }))
}

fn clear_logs(ctx: &Ctx, _: &Req) -> R {
    ctx.host.logs().clear();
    Ok(json!({ "cleared": true }))
}

/// 큰 로그 파일은 끝의 `max`바이트만 읽는다
fn read_tail(path: &Path, max: u64) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let start = len.saturating_sub(max);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    // 중간에서 잘린 첫 줄은 버린다
    Ok(if start > 0 { text.split_once('\n').map(|(_, r)| r.to_string()).unwrap_or_default() } else { text })
}

fn tail_log_file(ctx: &Ctx, req: &Req) -> R {
    let tail = req.q_u64("tail")?.unwrap_or(200).clamp(1, 5000) as usize;
    let previous = req.q_bool("previous")?.unwrap_or(false);
    let grep = req.q_str("grep").map(str::to_lowercase);
    let file = ctx.host.paths().logs.join(if previous { "orvit.log.1" } else { "orvit.log" });
    let text = read_tail(&file, 2 * 1024 * 1024).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ApiError::not_found("LOG_NOT_FOUND", format!("로그 파일이 없어요: {}", file.display()))
        } else {
            ApiError::internal(format!("로그 파일을 읽지 못했어요: {e}"))
        }
    })?;
    let mut lines: Vec<&str> =
        text.lines().filter(|l| grep.as_ref().is_none_or(|g| l.to_lowercase().contains(g))).collect();
    if lines.len() > tail {
        lines.drain(..lines.len() - tail);
    }
    Ok(json!({ "file": file.display().to_string(), "lines": lines }))
}

// ---------------------------------------------------------------------------------------
// 진단
// ---------------------------------------------------------------------------------------

fn diag_summary(ctx: &Ctx, _: &Req) -> R {
    let scene = {
        let g = ctx.host.runtime();
        g.as_ref().map(|rt| {
            let tel = rt.telemetry().read().clone();
            let s = rt.settings();
            json!({
                "name": rt.scene_name(),
                "actors": rt.scene().actors.len(),
                "issues": issues(rt.scene()),
                "sources": sources_list(s, &tel),
                "output": {
                    "target_host": s.output.target_host, "paused": tel.output_paused, "datagrams": tel.datagrams,
                    "send_errors": tel.send_errors, "last_send_error": tel.last_send_error,
                },
                "recording": recording_json(&tel),
                "playing": rt.player().is_some(),
            })
        })
    };
    let p = ctx.host.paths();
    let problems: Vec<LogDto> =
        ctx.host.logs().snapshot().into_iter().filter(|l| l.level >= Level::Warn).rev().take(10).map(log_dto).collect();
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "mode": ctx.host.mode(),
        "uptime_ms": ctx.started.elapsed().as_millis() as u64,
        "account": ctx.host.account(),
        "scene": scene,
        "api": ctx.status(),
        "paths": {
            "data": p.data.display().to_string(), "scenes": p.scenes.display().to_string(),
            "recordings": recordings_root(ctx).display().to_string(), "models": p.models.display().to_string(),
            "logs": p.logs.display().to_string(),
        },
        "recent_problems": problems,
    }))
}

fn check(id: &str, result: Option<Result<String, String>>, hint: &str) -> Value {
    match result {
        None => json!({ "id": id, "ok": true, "skipped": true, "detail": "열린 씬이 없어서 건너뛰었어요." }),
        Some(Ok(detail)) => json!({ "id": id, "ok": true, "skipped": false, "detail": detail }),
        Some(Err(detail)) => json!({ "id": id, "ok": false, "skipped": false, "detail": detail, "hint": hint }),
    }
}

/// 빈 포트에 모니터를 열고 테스트 신호를 보내 VMC 송수신이 되는지 본다
fn vmc_loopback() -> Result<String, String> {
    let port = UdpSocket::bind("127.0.0.1:0").and_then(|s| s.local_addr()).map_err(|e| e.to_string())?.port();
    let monitor = Monitor::start(port);
    std::thread::sleep(Duration::from_millis(100));
    let signal = TestSignal::start(SocketAddr::from(([127, 0, 0, 1], port)), 60.0).map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(600));
    drop(signal);
    let s = monitor.stats.lock().clone();
    drop(monitor);
    if let Some(e) = s.error {
        return Err(e);
    }
    if s.datagrams == 0 {
        return Err("패킷이 하나도 오지 않았어요.".into());
    }
    if s.malformed > 0 {
        return Err(format!("잘못된 패킷이 {}개 있었어요.", s.malformed));
    }
    Ok(format!("패킷 {}개, 본 {}개를 받았어요.", s.datagrams, s.bones.len()))
}

fn self_test(ctx: &Ctx, _: &Req) -> R {
    let p = ctx.host.paths();
    let mut items = Vec::new();

    let settings = config::load_json::<Settings>(&p.settings);
    items.push(check(
        "settings_file",
        Some(settings.as_ref().map(|_| "settings.json을 읽었어요.".to_string()).map_err(|e| e.to_string())),
        "settings.json을 고치거나 지우면 기본값으로 시작해요.",
    ));

    let all = scenes::list(p);
    let bad: Vec<String> = all.iter().filter_map(|s| s.error.as_ref().map(|e| format!("{}: {e}", s.name))).collect();
    items.push(check(
        "scene_files",
        Some(if bad.is_empty() { Ok(format!("씬 파일 {}개를 읽었어요.", all.len())) } else { Err(bad.join("; ")) }),
        "깨진 씬 파일을 고치거나 지워 주세요.",
    ));

    let (scene_check, models_check, hosts_check, sources_check) = {
        let g = ctx.host.runtime();
        match g.as_ref() {
            None => (None, None, None, None),
            Some(rt) => {
                let s = rt.settings();
                let scene = rt.scene();
                let iss = issues(scene);
                let scene_r = if iss.is_empty() {
                    Ok("씬 설정에 문제가 없어요.".to_string())
                } else {
                    Err(iss.iter().map(|i| i.message.clone()).collect::<Vec<_>>().join("; "))
                };
                let missing: Vec<String> = scene
                    .actors
                    .iter()
                    .filter(|a| s.fingers.enabled && (a.glove_left().is_some() || a.glove_right().is_some()))
                    .map(|a| if a.finger_model.is_empty() { s.fingers.default_model.clone() } else { a.finger_model.clone() })
                    .filter(|m| !p.models.join(m).is_file())
                    .collect();
                let models_r = if missing.is_empty() {
                    Ok("손가락 모델 파일이 다 있어요.".to_string())
                } else {
                    Err(format!("모델 파일이 없어요: {}", missing.join(", ")))
                };
                let mut hosts = vec![s.output.target_host.clone()];
                hosts.extend(scene.actors.iter().flat_map(|a| a.outputs.iter().filter_map(|o| o.host.clone())));
                let unresolved: Vec<String> =
                    hosts.into_iter().filter(|h| config::resolve_target(h, 1).is_none()).collect();
                let hosts_r = if unresolved.is_empty() {
                    Ok("출력 대상 주소를 모두 찾았어요.".to_string())
                } else {
                    Err(format!("주소를 찾지 못했어요: {}", unresolved.join(", ")))
                };
                let tel = rt.telemetry().read().clone();
                let errs: Vec<String> = sources_list(s, &tel)
                    .into_iter()
                    .filter(|x| x["enabled"] == true && x["state"] == "error")
                    .map(|x| format!("{}: {}", x["label"].as_str().unwrap_or(""), x["error"].as_str().unwrap_or("")))
                    .collect();
                let sources_r =
                    if errs.is_empty() { Ok("켜진 소스에 오류가 없어요.".to_string()) } else { Err(errs.join("; ")) };
                (Some(scene_r), Some(models_r), Some(hosts_r), Some(sources_r))
            }
        }
    };
    items.push(check("scene_issues", scene_check, "액터 화면에서 겹치는 포트나 소스를 정리해 주세요."));
    items.push(check("finger_models", models_check, "models 폴더에 모델 파일을 넣거나 액터의 모델을 바꿔 주세요."));
    items.push(check("output_hosts", hosts_check, "출력 대상 IP나 호스트 이름을 확인해 주세요."));
    items.push(check("sources", sources_check, "장치 화면에서 소스 설정을 확인하고 다시 연결해 보세요."));

    let token = std::fs::read_to_string(&ctx.token_file).map(|t| t.trim().len());
    items.push(check(
        "token_file",
        Some(match token {
            Ok(n) if n >= 32 => Ok("토큰 파일이 있어요.".to_string()),
            Ok(_) => Err("토큰 파일이 너무 짧아요.".to_string()),
            Err(e) => Err(e.to_string()),
        }),
        "앱을 다시 켜면 토큰 파일을 새로 만들어요.",
    ));
    items.push(check("vmc_loopback", Some(vmc_loopback()), "방화벽이나 보안 프로그램이 로컬 UDP를 막는지 확인해 주세요."));

    let failed = items.iter().filter(|i| i["ok"] == false).count();
    let skipped = items.iter().filter(|i| i["skipped"] == true).count();
    Ok(json!({ "passed": items.len() - failed - skipped, "failed": failed, "skipped": skipped, "items": items }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureBody {
    port: u16,
    #[serde(default)]
    seconds: Option<f64>,
}

fn capture_vmc(_: &Ctx, req: &Req) -> R {
    let b: CaptureBody = req.body()?;
    if b.port == 0 {
        return Err(ApiError::invalid("port는 1에서 65535 사이여야 해요."));
    }
    let seconds = b.seconds.unwrap_or(2.0);
    if !(0.2..=30.0).contains(&seconds) {
        return Err(ApiError::invalid("seconds는 0.2에서 30 사이여야 해요."));
    }
    let started = Instant::now();
    let monitor = Monitor::start(b.port);
    std::thread::sleep(Duration::from_secs_f64(seconds));
    let stats = monitor.stats.lock().clone();
    drop(monitor);
    if let Some(e) = &stats.error {
        return Err(ApiError::conflict(
            "PORT_IN_USE",
            format!("포트 {}에서 받지 못했어요: {e}. 받는 앱이 이 포트를 쓰고 있으면 잠시 끄고 다시 해 주세요.", b.port),
        ));
    }
    let mut v = to_json(&MonitorDto::new(stats, started));
    if let Some(pk) = v["packets"].as_array_mut() {
        let n = pk.len();
        pk.drain(..n.saturating_sub(30));
    }
    v["seconds"] = json!(seconds);
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_consistent() {
        let mut names = std::collections::HashSet::new();
        for r in ROUTES {
            assert!(names.insert(r.name), "duplicate name {}", r.name);
            let input = (r.input)();
            let props = input["properties"].as_object().unwrap();
            for p in path_params(r.path) {
                assert!(props.contains_key(p), "{} misses path param {p}", r.name);
            }
            assert!(!r.summary.is_empty());
        }
    }

    #[test]
    fn matches_routes_in_order() {
        let segs = |p: &str| p.split('/').filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>();
        match find("GET", &segs("/v1/scenes/current")) {
            Match::Found(r, _) => assert_eq!(r.name, "get_current_scene"),
            _ => panic!(),
        }
        match find("POST", &segs("/v1/scenes/라이브/open")) {
            Match::Found(r, p) => {
                assert_eq!(r.name, "open_scene");
                assert_eq!(p, vec![("name", "라이브".to_string())]);
            }
            _ => panic!(),
        }
        assert!(matches!(find("POST", &segs("/v1/state")), Match::WrongMethod(m) if m == vec!["GET"]));
        assert!(matches!(find("GET", &segs("/v1/nope")), Match::None));
    }

    #[test]
    fn merge_patch_and_unknown_keys() {
        let cur = Settings::default();
        let next: Settings =
            apply_patch(&cur, &json!({ "output": { "mirror": true }, "vrchat": { "actor": 2 } })).unwrap();
        assert!(next.output.mirror);
        assert_eq!(next.vrchat.actor, Some(2));
        assert_eq!(next.output.target_host, cur.output.target_host);
        let back: Settings = apply_patch(&next, &json!({ "vrchat": { "actor": null } })).unwrap();
        assert_eq!(back.vrchat.actor, None);
        let e = apply_patch(&cur, &json!({ "output": { "mirorr": true } })).unwrap_err();
        assert!(e.message.contains("output.mirorr"));
        assert!(apply_patch(&cur, &json!({ "output": { "mirror": "yes" } })).is_err());
        assert_ne!(revision(&cur), revision(&next));
        assert_eq!(revision(&cur), revision(&Settings::default()));
    }

    #[test]
    fn port_collisions_use_default_host() {
        let mut scene = Scene::default();
        scene.actors.push(Actor { id: 0, outputs: vec![OutputTarget::port(39539)], ..Default::default() });
        let a = Actor {
            id: 1,
            outputs: vec![OutputTarget { host: Some("127.0.0.1".into()), port: 39539 }],
            ..Default::default()
        };
        assert_eq!(port_collisions(&scene, &a, "127.0.0.1").len(), 1);
        assert!(port_collisions(&scene, &a, "192.168.0.2").is_empty());
    }

    #[test]
    fn take_paths_stay_inside_the_recordings_folder() {
        let dir = std::env::temp_dir().join(format!("orvit-takes-{}", std::process::id()));
        let root = dir.join("rec");
        std::fs::create_dir_all(root.join("t1")).unwrap();
        std::fs::write(root.join("t1").join("Kim.orv"), b"x").unwrap();
        std::fs::write(dir.join("outside.orv"), b"x").unwrap();
        assert!(resolve_take(&root, "t1/Kim.orv").is_ok());
        assert!(resolve_take(&root, &root.join("t1").join("Kim.orv").display().to_string()).is_ok());
        assert_eq!(resolve_take(&root, "../outside.orv").unwrap_err().code, "INVALID_PATH");
        assert_eq!(resolve_take(&root, "nope").unwrap_err().code, "TAKE_NOT_FOUND");
        let _ = std::fs::remove_dir_all(dir);
    }
}
