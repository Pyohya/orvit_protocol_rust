//! 원격 제어 명령(`orvit status`, `orvit scenes open ...`). 실행 중인 앱의 로컬 API를 부른다.
//! 종료 코드: 0 성공, 1 API 오류, 2 연결 실패

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Subcommand};
use serde_json::{Map, Value, json};

use super::client::{Client, ClientError};
use super::http::percent_encode;
use super::mcp;

const HEADING: &str = "원격 제어";

#[derive(Args, Debug, Default, Clone)]
pub struct RemoteOpts {
    /// 로컬 API 주소 (기본: 설정의 포트, 없으면 http://127.0.0.1:9989, 환경 변수 ORVIT_API_URL)
    #[arg(long, global = true, help_heading = HEADING)]
    pub url: Option<String>,
    /// API 토큰 (기본: 데이터 폴더의 agent-api.token, 환경 변수 ORVIT_API_TOKEN)
    #[arg(long, global = true, help_heading = HEADING)]
    pub token: Option<String>,
    /// 응답을 JSON 그대로 출력
    #[arg(long, global = true, help_heading = HEADING)]
    pub json: bool,
}

#[derive(Subcommand, Debug)]
pub enum RemoteCmd {
    /// 실행 중인 앱의 상태 (씬, 소스, 액터, 녹화, 재생)
    Status,
    /// 로컬 API가 응답하는지 확인 (토큰 필요 없음)
    Health,
    /// 앱 버전, 데이터 폴더, API 정보
    Info,
    /// 씬 목록, 열기, 만들기, 이름 바꾸기, 지우기
    Scenes {
        #[command(subcommand)]
        cmd: Option<ScenesCmd>,
    },
    /// 열린 씬의 액터 보기와 고치기
    Actors {
        #[command(subcommand)]
        cmd: Option<ActorsCmd>,
    },
    /// 트래킹 소스 상태와 다시 연결
    Sources {
        #[command(subcommand)]
        cmd: Option<SourcesCmd>,
    },
    /// 설정 보기와 바꾸기
    Settings {
        #[command(subcommand)]
        cmd: Option<SettingsCmd>,
    },
    /// VMC 출력 멈추기와 다시 보내기
    Output {
        #[command(subcommand)]
        cmd: OutputCmd,
    },
    /// 녹화 시작, 정지, 상태
    Record {
        #[command(subcommand)]
        cmd: Option<RecordCmd>,
    },
    /// 테이크 목록과 내보내기
    Takes {
        #[command(subcommand)]
        cmd: Option<TakesCmd>,
    },
    /// 테이크 재생 (이름이나 녹화 폴더 안의 경로)
    Play {
        take: String,
        /// 반복 재생
        #[arg(long = "loop")]
        looping: bool,
        /// 재생 속도 (0.1~4)
        #[arg(long)]
        speed: Option<f32>,
    },
    /// 재생 정지
    Stop,
    /// 재생 제어 (일시정지, 이어서, 위치, 속도, 반복)
    Playback {
        #[command(subcommand)]
        cmd: Option<PlaybackCmd>,
    },
    /// 앱 로그
    Logs {
        /// 이 seq 다음 줄부터
        #[arg(long)]
        since: Option<u64>,
        /// 최대 줄 수 (기본 200)
        #[arg(long)]
        limit: Option<u64>,
        /// 이 수준 이상만 (error, warn, info, debug, trace)
        #[arg(long)]
        level: Option<String>,
        /// 새 로그를 계속 출력 (Ctrl+C로 끝)
        #[arg(long, short)]
        follow: bool,
        /// 화면 로그 비우기
        #[arg(long)]
        clear: bool,
    },
    /// 실시간 이벤트를 Ctrl+C까지 한 줄씩 출력
    Events {
        /// state,log,sources (기본 전부)
        #[arg(long)]
        topics: Option<String>,
        /// state 주기 (ms, 기본 250)
        #[arg(long)]
        interval: Option<u64>,
    },
    /// 송출 카운터와 액터별 수신률
    Metrics,
    /// 진단
    Diag {
        #[command(subcommand)]
        cmd: DiagCmd,
    },
    /// 손가락 리타겟 모델 목록
    Models,
    /// 아무 API나 호출. 예: orvit request GET /v1/state
    Request {
        method: String,
        path: String,
        /// JSON 본문, @파일, 또는 - (표준 입력)
        #[arg(long)]
        body: Option<String>,
    },
    /// OpenAPI 문서 출력
    Openapi,
    /// MCP 서버 (stdin/stdout JSON-RPC). MCP 호스트 설정에 넣어 써요
    Mcp,
}

#[derive(Subcommand, Debug)]
pub enum ScenesCmd {
    /// 씬 목록 (* 열린 씬)
    List,
    /// 열린 씬 내용
    Current,
    /// 빈 씬 만들기
    Create { name: String },
    /// 씬 열기 (열린 씬이 있으면 바꾸기)
    Open { name: String },
    /// 열린 씬 닫기
    Close,
    /// 이름 바꾸기
    Rename { name: String, new_name: String },
    /// 복사
    Duplicate { name: String },
    /// 지우기
    Delete { name: String },
}

#[derive(Subcommand, Debug)]
pub enum ActorsCmd {
    /// 액터 목록과 수신률
    List,
    /// 액터 하나
    Get { id: u32 },
    /// 액터 만들기 또는 고치기 (준 옵션만 바뀌어요)
    Set(ActorSet),
    /// 액터 지우기
    Rm { id: u32 },
}

#[derive(Args, Debug)]
pub struct ActorSet {
    pub id: u32,
    #[arg(long)]
    pub name: Option<String>,
    /// on 또는 off
    #[arg(long, value_parser = on_off)]
    pub enabled: Option<bool>,
    /// 주 출력 포트
    #[arg(long)]
    pub port: Option<u16>,
    /// 주 출력 호스트 (빈 문자열이면 기본 대상 IP)
    #[arg(long)]
    pub host: Option<String>,
    /// 바디 소스: chingmu:1, optitrack:2, vicon:0, vmc_in:0 또는 none
    #[arg(long)]
    pub body: Option<String>,
    /// 얼굴 기기 id 또는 none
    #[arg(long)]
    pub face: Option<String>,
    /// 글러브 id 또는 none
    #[arg(long)]
    pub fingers: Option<String>,
    /// 손가락 모델 파일 이름 (빈 문자열이면 기본 모델)
    #[arg(long)]
    pub model: Option<String>,
    #[arg(long)]
    pub finger_amp: Option<f32>,
    /// 숫자 또는 none (손가락 증폭을 따름)
    #[arg(long)]
    pub thumb_amp: Option<String>,
    #[arg(long)]
    pub face_amp: Option<f32>,
    /// 다른 액터와 포트가 겹쳐도 저장
    #[arg(long)]
    pub allow_conflict: bool,
}

#[derive(Subcommand, Debug)]
pub enum SourcesCmd {
    List,
    /// 소스 다시 연결: chingmu, optitrack, vicon, vmc_in, face, fingers
    Reconnect { key: String },
}

#[derive(Subcommand, Debug)]
pub enum SettingsCmd {
    /// 설정 보기. 예: orvit settings get output
    Get { section: Option<String> },
    /// 설정 일부 바꾸기. 예: orvit settings set '{"output":{"mirror":true}}'
    Set {
        /// JSON merge patch, @파일, 또는 - (표준 입력)
        patch: String,
        /// get에서 받은 revision. 그사이 바뀌었으면 거절
        #[arg(long)]
        revision: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum OutputCmd {
    Pause,
    Resume,
}

#[derive(Subcommand, Debug)]
pub enum RecordCmd {
    Status,
    Start {
        /// 테이크 이름 (기본: 씬 이름과 시각)
        #[arg(long)]
        name: Option<String>,
        /// 액터 id, 쉼표로 구분 (기본: 켜진 액터 전부)
        #[arg(long, value_delimiter = ',')]
        actors: Vec<u32>,
        #[arg(long)]
        fps: Option<f32>,
    },
    Stop,
}

#[derive(Subcommand, Debug)]
pub enum TakesCmd {
    List,
    /// 내보내기 (bvh, fbx, anim)
    Export {
        take: String,
        #[arg(long, default_value = "bvh")]
        format: String,
        /// fbx: 애니메이션을 입힐 캐릭터 FBX
        #[arg(long)]
        character: Option<String>,
        /// anim: Animator 기준 얼굴 메시 경로 (예: Body/Face)
        #[arg(long)]
        mesh_path: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum PlaybackCmd {
    Status,
    Pause,
    Resume,
    /// 위치 옮기기 (ms)
    Seek { ms: f64 },
    Speed { speed: f32 },
    /// 반복 on/off, --from/--to로 구간
    Loop {
        #[arg(value_parser = on_off, action = clap::ArgAction::Set)]
        on: bool,
        #[arg(long)]
        from: Option<f64>,
        #[arg(long)]
        to: Option<f64>,
    },
    /// 트랙 끄기/켜기
    Mute {
        track: usize,
        #[arg(value_parser = on_off, action = clap::ArgAction::Set)]
        muted: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum DiagCmd {
    /// 한눈에 보기
    Summary,
    /// 자가 점검
    SelfTest,
    /// UDP 포트에 들어오는 VMC를 잠시 받아 분석
    Capture {
        #[arg(long)]
        port: u16,
        #[arg(long, default_value_t = 2.0)]
        seconds: f64,
    },
    /// 로그 파일 끝부분
    LogFile {
        #[arg(long)]
        tail: Option<u64>,
        #[arg(long)]
        grep: Option<String>,
        /// 이전 파일 (orvit.log.1)
        #[arg(long)]
        previous: bool,
    },
}

fn on_off(s: &str) -> Result<bool, String> {
    match s.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        _ => Err("on 또는 off".into()),
    }
}

pub fn run(cmd: RemoteCmd, opts: &RemoteOpts, data_dir: Option<PathBuf>) -> i32 {
    let client = match Client::resolve(opts.url.clone(), opts.token.clone(), data_dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if let RemoteCmd::Mcp = cmd {
        return mcp::run(client);
    }
    let ctl = Ctl { c: client, json: opts.json };
    match ctl.exec(cmd) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

type Res<T = ()> = Result<T, i32>;

struct Ctl {
    c: Client,
    json: bool,
}

fn q(pairs: &[(&str, Option<String>)]) -> Vec<(String, String)> {
    pairs.iter().filter_map(|(k, v)| v.clone().map(|v| (k.to_string(), v))).collect()
}

impl Ctl {
    /// 봉투를 받아 data를 돌려준다. --json이면 봉투를 그대로 찍는다.
    fn call(&self, method: &str, path: &str, query: Vec<(String, String)>, body: Option<Value>, secs: u64) -> Res<Value> {
        let env = self.raw(method, path, query, body, secs)?;
        if self.json {
            println!("{}", pretty(&env));
        }
        self.unwrap(env)
    }

    fn raw(&self, method: &str, path: &str, query: Vec<(String, String)>, body: Option<Value>, secs: u64) -> Res<Value> {
        match self.c.call(method, path, &query, body.as_ref(), Duration::from_secs(secs)) {
            Ok(v) => Ok(v),
            Err(e @ ClientError::Connect(_)) => {
                eprintln!("{}", e.message());
                Err(2)
            }
            Err(e) => {
                eprintln!("{}", e.message());
                Err(1)
            }
        }
    }

    fn unwrap(&self, env: Value) -> Res<Value> {
        if env["ok"] == true {
            return Ok(env["data"].clone());
        }
        if !self.json {
            let e = &env["error"];
            eprintln!("{} ({})", e["message"].as_str().unwrap_or("알 수 없는 오류예요."), e["code"].as_str().unwrap_or("ERROR"));
            if e["code"] == "UNAUTHORIZED" {
                eprintln!("{}", self.c.token_hint());
            } else if !e["details"].is_null() {
                eprintln!("{}", e["details"]);
            }
        }
        Err(1)
    }

    fn get(&self, path: &str) -> Res<Value> {
        self.call("GET", path, Vec::new(), None, 30)
    }

    fn post(&self, path: &str, body: Value, secs: u64) -> Res<Value> {
        self.call("POST", path, Vec::new(), Some(body), secs)
    }

    /// 사람용 한 줄. --json이면 call()이 이미 찍었다.
    fn say(&self, text: impl AsRef<str>) {
        if !self.json {
            println!("{}", text.as_ref());
        }
    }

    fn show(&self, v: &Value) {
        if !self.json {
            print_value(v, 0);
        }
    }

    fn exec(&self, cmd: RemoteCmd) -> Res {
        match cmd {
            RemoteCmd::Status => self.status(),
            RemoteCmd::Health => {
                let d = self.get("/health")?;
                let scene = if d["scene_open"] == true { "열린 씬 있음" } else { "열린 씬 없음" };
                self.say(format!("응답해요 ({}, {scene}, {})", d["mode"].as_str().unwrap_or("?"), self.c.base()));
                Ok(())
            }
            RemoteCmd::Info => {
                let d = self.get("/v1/system/info")?;
                self.show(&d);
                Ok(())
            }
            RemoteCmd::Scenes { cmd } => self.scenes(cmd.unwrap_or(ScenesCmd::List)),
            RemoteCmd::Actors { cmd } => self.actors(cmd.unwrap_or(ActorsCmd::List)),
            RemoteCmd::Sources { cmd } => match cmd.unwrap_or(SourcesCmd::List) {
                SourcesCmd::List => {
                    let d = self.get("/v1/sources")?;
                    if !self.json {
                        let rows = arr(&d["sources"])
                            .iter()
                            .map(|s| {
                                vec![
                                    s["key"].as_str().unwrap_or("").into(),
                                    s["label"].as_str().unwrap_or("").into(),
                                    if s["enabled"] == true { "켜짐" } else { "꺼짐" }.into(),
                                    s["state"].as_str().unwrap_or("").into(),
                                    s["error"].as_str().or(s["detail"].as_str()).unwrap_or("").into(),
                                ]
                            })
                            .collect();
                        table(&["키", "소스", "설정", "상태", "내용"], rows);
                    }
                    Ok(())
                }
                SourcesCmd::Reconnect { key } => {
                    self.post(&format!("/v1/sources/{}/reconnect", percent_encode(&key)), json!({}), 30)?;
                    self.say(format!("{key} 소스를 다시 연결했어요."));
                    Ok(())
                }
            },
            RemoteCmd::Settings { cmd } => self.settings(cmd.unwrap_or(SettingsCmd::Get { section: None })),
            RemoteCmd::Output { cmd } => {
                let paused = matches!(cmd, OutputCmd::Pause);
                self.post("/v1/output/pause", json!({ "paused": paused }), 30)?;
                self.say(if paused { "VMC 출력을 멈췄어요." } else { "VMC 출력을 다시 보내요." });
                Ok(())
            }
            RemoteCmd::Record { cmd } => self.record(cmd.unwrap_or(RecordCmd::Status)),
            RemoteCmd::Takes { cmd } => self.takes(cmd.unwrap_or(TakesCmd::List)),
            RemoteCmd::Play { take, looping, speed } => {
                let mut body = json!({ "take": take_arg(&take), "loop": looping });
                if let Some(s) = speed {
                    body["speed"] = json!(s);
                }
                let d = self.post("/v1/playback/start", body, 65)?;
                self.say(format!("'{}' 재생을 시작했어요.", d["player"]["take"].as_str().unwrap_or(&take)));
                Ok(())
            }
            RemoteCmd::Stop => {
                let d = self.post("/v1/playback/stop", json!({}), 30)?;
                self.say(if d["stopped"] == true { "재생을 멈췄어요." } else { "재생 중인 테이크가 없어요." });
                Ok(())
            }
            RemoteCmd::Playback { cmd } => self.playback(cmd.unwrap_or(PlaybackCmd::Status)),
            RemoteCmd::Logs { since, limit, level, follow, clear } => {
                if clear {
                    self.call("DELETE", "/v1/logs", Vec::new(), None, 30)?;
                    self.say("화면 로그를 비웠어요.");
                    return Ok(());
                }
                let query = q(&[
                    ("since", since.map(|s| s.to_string())),
                    ("limit", limit.map(|s| s.to_string())),
                    ("level", level.clone()),
                ]);
                let d = self.call("GET", "/v1/logs", query, None, 30)?;
                if !self.json {
                    for l in arr(&d["lines"]) {
                        println!("{}", log_line(l));
                    }
                }
                if follow {
                    let min = level.unwrap_or_default();
                    return self.follow(Some("log"), None, |event, v| {
                        if event == "log" && level_ok(&v, &min) {
                            if self.json {
                                println!("{v}");
                            } else {
                                println!("{}", log_line(&v));
                            }
                        }
                    });
                }
                Ok(())
            }
            RemoteCmd::Events { topics, interval } => self.follow(topics.as_deref(), interval, |event, v| {
                println!("{event} {v}");
            }),
            RemoteCmd::Metrics => {
                let d = self.get("/v1/metrics")?;
                self.show(&d);
                Ok(())
            }
            RemoteCmd::Diag { cmd } => self.diag(cmd),
            RemoteCmd::Models => {
                let d = self.get("/v1/models")?;
                if !self.json {
                    for m in arr(&d["models"]) {
                        println!("{}", m.as_str().unwrap_or(""));
                    }
                }
                Ok(())
            }
            RemoteCmd::Request { method, path, body } => {
                if !path.starts_with('/') {
                    eprintln!("경로는 /로 시작해야 해요. 예: /v1/state");
                    return Err(1);
                }
                let body = body.map(|b| read_json_arg(&b)).transpose()?;
                let (path, query) = match path.split_once('?') {
                    Some((p, qs)) => (
                        p.to_string(),
                        qs.split('&')
                            .filter_map(|kv| kv.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
                            .collect(),
                    ),
                    None => (path, Vec::new()),
                };
                let env = self.raw(&method.to_ascii_uppercase(), &path, query, body, 300)?;
                println!("{}", pretty(&env));
                if env.get("ok") == Some(&Value::Bool(false)) { Err(1) } else { Ok(()) }
            }
            RemoteCmd::Openapi => {
                let doc = self.raw("GET", "/openapi.json", Vec::new(), None, 30)?;
                println!("{}", pretty(&doc));
                Ok(())
            }
            RemoteCmd::Mcp => Ok(()),
        }
    }

    fn follow(&self, topics: Option<&str>, interval: Option<u64>, mut f: impl FnMut(&str, Value)) -> Res {
        let query = q(&[("topics", topics.map(str::to_string)), ("interval_ms", interval.map(|i| i.to_string()))]);
        let mut failed = None;
        let r = self.c.stream("/v1/events", &query, |event, v| {
            if event == "error" {
                failed = Some(v);
                return false;
            }
            f(event, v);
            true
        });
        if let Err(e) = r {
            eprintln!("{}", e.message());
            return Err(2);
        }
        if let Some(env) = failed {
            return self.unwrap(env).map(|_| ());
        }
        eprintln!("앱이 이벤트 스트림을 닫았어요.");
        Ok(())
    }

    fn status(&self) -> Res {
        let health = self.raw("GET", "/health", Vec::new(), None, 10)?;
        let mode = health["data"]["mode"].as_str().unwrap_or("?").to_string();
        if health["data"]["scene_open"] != true {
            if self.json {
                println!("{}", pretty(&health));
            } else {
                println!("Orvit Protocol ({mode}): 열린 씬이 없어요. 'orvit scenes open <이름>'으로 열 수 있어요.");
            }
            return Ok(());
        }
        let s = self.get("/v1/state")?;
        if self.json {
            return Ok(());
        }
        match s["scene"].as_str() {
            Some(name) => println!("Orvit Protocol ({mode}) · 씬 '{name}'"),
            None => println!("Orvit Protocol ({mode}) · 이름 없는 빈 씬"),
        }
        let pps = s["pps"].as_f64().map(|p| format!(", 초당 {p:.0}개")).unwrap_or_default();
        println!(
            "출력: {} · 보낸 패킷 {}개{pps} · 송신 오류 {}",
            if s["output_paused"] == true { "멈춤" } else { "보내는 중" },
            s["datagrams"],
            s["send_errors"]
        );
        if let Some(e) = s["last_send_error"].as_str() {
            println!("  마지막 송신 오류: {e}");
        }
        if let Some(src) = s["sources"].as_object().filter(|m| !m.is_empty()) {
            println!("소스:");
            let rows = src
                .iter()
                .map(|(k, v)| {
                    vec![
                        k.clone(),
                        v["state"].as_str().unwrap_or("").into(),
                        v["error"].as_str().or(v["detail"].as_str()).unwrap_or("").into(),
                    ]
                })
                .collect();
            table(&["소스", "상태", "내용"], rows);
        }
        let actors = arr(&s["actors"]);
        if actors.is_empty() {
            println!("액터: 없음");
        } else {
            println!("액터:");
            let hz = |v: &Value| v.as_f64().map(|h| format!("{h:.0}")).unwrap_or_default();
            let rows = actors
                .iter()
                .map(|a| {
                    vec![
                        a["id"].to_string(),
                        a["name"].as_str().unwrap_or("").into(),
                        if a["enabled"] == true { "켜짐" } else { "꺼짐" }.into(),
                        hz(&a["body_hz"]),
                        hz(&a["face_hz"]),
                        format!("{}/{}", hz(&a["hand_hz"][0]), hz(&a["hand_hz"][1])),
                        a["frames_sent"].to_string(),
                        arr(&a["targets"]).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                    ]
                })
                .collect();
            table(&["ID", "이름", "켜짐", "바디Hz", "얼굴Hz", "손Hz L/R", "보낸 프레임", "대상"], rows);
        }
        let r = &s["recording"];
        if r["active"] == true {
            println!(
                "녹화: '{}' 녹화 중, {:.1}초, 프레임 {}",
                r["take"].as_str().unwrap_or(""),
                r["elapsed_s"].as_f64().unwrap_or(0.0),
                r["frames"]
            );
        } else {
            println!("녹화: 꺼짐");
        }
        let p = &s["player"];
        if p.is_object() {
            println!(
                "재생: '{}' {} {:.1}/{:.1}초{}",
                p["take"].as_str().unwrap_or(""),
                if p["playing"] == true { "재생 중" } else { "일시정지" },
                p["position_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                p["end_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                if p["looping"] == true { " (반복)" } else { "" }
            );
        } else {
            println!("재생: 없음");
        }
        Ok(())
    }

    fn scenes(&self, cmd: ScenesCmd) -> Res {
        let enc = |s: &str| percent_encode(s);
        match cmd {
            ScenesCmd::List => {
                let d = self.get("/v1/scenes")?;
                if !self.json {
                    let cur = d["current"].as_str();
                    let rows = arr(&d["scenes"])
                        .iter()
                        .map(|s| {
                            let name = s["name"].as_str().unwrap_or("");
                            vec![
                                if Some(name) == cur { "*" } else { "" }.into(),
                                name.into(),
                                arr(&s["actors"]).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                                arr(&s["ports"]).iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", "),
                                s["error"].as_str().unwrap_or("").into(),
                            ]
                        })
                        .collect();
                    table(&["", "씬", "액터", "포트", "오류"], rows);
                }
            }
            ScenesCmd::Current => {
                let d = self.get("/v1/scenes/current")?;
                self.show(&d);
            }
            ScenesCmd::Create { name } => {
                let d = self.post("/v1/scenes", json!({ "name": name }), 30)?;
                self.say(format!("'{}' 씬을 만들었어요.", d["name"].as_str().unwrap_or(&name)));
            }
            ScenesCmd::Open { name } => {
                self.post(&format!("/v1/scenes/{}/open", enc(&name)), json!({}), 60)?;
                self.say(format!("'{name}' 씬을 열었어요."));
            }
            ScenesCmd::Close => {
                let d = self.post("/v1/scenes/current/close", json!({}), 60)?;
                if d["closed"] != true {
                    self.say("열린 씬이 없어요.");
                } else if d["saved"].is_object() {
                    self.say(format!("씬을 닫았어요. 진행 중이던 녹화를 저장했어요: {}", d["saved"]["folder"].as_str().unwrap_or("")));
                } else {
                    self.say("씬을 닫았어요.");
                }
            }
            ScenesCmd::Rename { name, new_name } => {
                let d = self.post(&format!("/v1/scenes/{}/rename", enc(&name)), json!({ "new_name": new_name }), 30)?;
                self.say(format!("이름을 '{}'(으)로 바꿨어요.", d["name"].as_str().unwrap_or(&new_name)));
            }
            ScenesCmd::Duplicate { name } => {
                let d = self.post(&format!("/v1/scenes/{}/duplicate", enc(&name)), json!({}), 30)?;
                self.say(format!("'{}'(으)로 복사했어요.", d["name"].as_str().unwrap_or("")));
            }
            ScenesCmd::Delete { name } => {
                self.call("DELETE", &format!("/v1/scenes/{}", enc(&name)), Vec::new(), None, 30)?;
                self.say(format!("'{name}' 씬을 지웠어요."));
            }
        }
        Ok(())
    }

    fn actors(&self, cmd: ActorsCmd) -> Res {
        match cmd {
            ActorsCmd::List => {
                let d = self.get("/v1/actors")?;
                if !self.json {
                    let hz = |v: &Value| v.as_f64().map(|h| format!("{h:.0}")).unwrap_or_else(|| "-".into());
                    let id = |v: &Value| if v.is_null() { "-".to_string() } else { v.to_string() };
                    let rows = arr(&d["actors"])
                        .iter()
                        .map(|a| {
                            let body = &a["body"];
                            vec![
                                a["id"].to_string(),
                                a["name"].as_str().unwrap_or("").into(),
                                if a["enabled"] == true { "켜짐" } else { "꺼짐" }.into(),
                                if body.is_object() {
                                    format!("{}:{}", body["backend"].as_str().unwrap_or(""), body["id"])
                                } else {
                                    "-".into()
                                },
                                id(&a["face"]),
                                id(&a["fingers"]),
                                arr(&a["outputs"])
                                    .iter()
                                    .map(|o| format!("{}{}", o["host"].as_str().map(|h| format!("{h}:")).unwrap_or_default(), o["port"]))
                                    .collect::<Vec<_>>()
                                    .join(", "),
                                hz(&a["live"]["body_hz"]),
                                hz(&a["live"]["face_hz"]),
                            ]
                        })
                        .collect();
                    table(&["ID", "이름", "켜짐", "바디", "얼굴", "글러브", "출력", "바디Hz", "얼굴Hz"], rows);
                }
            }
            ActorsCmd::Get { id } => {
                let d = self.get(&format!("/v1/actors/{id}"))?;
                self.show(&d);
            }
            ActorsCmd::Set(a) => {
                let patch = self.actor_patch(&a)?;
                let d = self.call("PUT", &format!("/v1/actors/{}", a.id), Vec::new(), Some(patch), 30)?;
                if !self.json {
                    println!("{}번 액터를 {}.", a.id, if d["created"] == true { "만들었어요" } else { "고쳤어요" });
                    for w in arr(&d["warnings"]) {
                        eprintln!("{}", w.as_str().unwrap_or(""));
                    }
                    for i in arr(&d["issues"]) {
                        eprintln!("확인할 점: {}", i["message"].as_str().unwrap_or(""));
                    }
                }
            }
            ActorsCmd::Rm { id } => {
                self.call("DELETE", &format!("/v1/actors/{id}"), Vec::new(), None, 30)?;
                self.say(format!("{id}번 액터를 지웠어요."));
            }
        }
        Ok(())
    }

    fn actor_patch(&self, a: &ActorSet) -> Res<Value> {
        let bad = |m: String| {
            eprintln!("{m}");
            1
        };
        let opt_id = |v: &Option<String>, what: &str| -> Res<Option<Value>> {
            v.as_ref()
                .map(|s| match s.trim() {
                    "none" | "" => Ok(Value::Null),
                    t => t.parse::<u32>().map(|n| json!(n)).map_err(|_| bad(format!("--{what}는 숫자나 none이어야 해요."))),
                })
                .transpose()
        };
        let mut p = Map::new();
        if let Some(n) = &a.name {
            p.insert("name".into(), json!(n));
        }
        if let Some(e) = a.enabled {
            p.insert("enabled".into(), json!(e));
        }
        if let Some(b) = &a.body {
            let v = match b.trim() {
                "none" | "" => Value::Null,
                s => {
                    let mut it = s.splitn(3, ':');
                    let backend = it.next().unwrap_or("");
                    let id: u32 = it
                        .next()
                        .and_then(|x| x.parse().ok())
                        .ok_or_else(|| bad("--body는 chingmu:1 꼴이어야 해요.".into()))?;
                    let mut v = json!({ "backend": backend, "id": id });
                    if let Some(name) = it.next() {
                        v["name"] = json!(name);
                    }
                    v
                }
            };
            p.insert("body".into(), v);
        }
        if let Some(v) = opt_id(&a.face, "face")? {
            p.insert("face".into(), v);
        }
        if let Some(v) = opt_id(&a.fingers, "fingers")? {
            p.insert("fingers".into(), v);
        }
        if let Some(m) = &a.model {
            p.insert("finger_model".into(), json!(m));
        }
        if let Some(x) = a.finger_amp {
            p.insert("finger_amplify".into(), json!(x));
        }
        if let Some(t) = &a.thumb_amp {
            let v = match t.trim() {
                "none" | "" => Value::Null,
                s => json!(s.parse::<f32>().map_err(|_| bad("--thumb-amp는 숫자나 none이어야 해요.".into()))?),
            };
            p.insert("thumb_amplify".into(), v);
        }
        if let Some(x) = a.face_amp {
            p.insert("face_amplify".into(), json!(x));
        }
        if a.port.is_some() || a.host.is_some() {
            // 주 출력만 바꾸고 나머지 출력은 그대로 둔다
            let cur = self.c.call("GET", &format!("/v1/actors/{}", a.id), &[], None, Duration::from_secs(30));
            let mut outputs: Vec<Value> = match cur {
                Ok(env) if env["ok"] == true => arr(&env["data"]["outputs"]).to_vec(),
                Ok(_) => Vec::new(),
                Err(e) => {
                    eprintln!("{}", e.message());
                    return Err(2);
                }
            };
            if outputs.is_empty() {
                let Some(port) = a.port else {
                    return Err(bad("새 출력에는 --port가 필요해요.".into()));
                };
                outputs.push(json!({ "port": port }));
            }
            if let Some(port) = a.port {
                outputs[0]["port"] = json!(port);
            }
            if let Some(h) = &a.host {
                if h.trim().is_empty() {
                    if let Some(o) = outputs[0].as_object_mut() {
                        o.remove("host");
                    }
                } else {
                    outputs[0]["host"] = json!(h.trim());
                }
            }
            p.insert("outputs".into(), json!(outputs));
        }
        if a.allow_conflict {
            p.insert("allow_conflict".into(), json!(true));
        }
        Ok(Value::Object(p))
    }

    fn settings(&self, cmd: SettingsCmd) -> Res {
        match cmd {
            SettingsCmd::Get { section } => {
                let d = self.get("/v1/settings")?;
                if self.json {
                    return Ok(());
                }
                match section {
                    Some(s) => match d["settings"].get(&s) {
                        Some(v) => println!("{}", pretty(v)),
                        None => {
                            let keys: Vec<&String> = d["settings"].as_object().map(|m| m.keys().collect()).unwrap_or_default();
                            eprintln!("'{s}' 항목은 없어요. 있는 항목: {}", keys.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(", "));
                            return Err(1);
                        }
                    },
                    None => println!("{}", pretty(&d["settings"])),
                }
                println!("revision: {}", d["revision"].as_str().unwrap_or(""));
            }
            SettingsCmd::Set { patch, revision } => {
                let patch = read_json_arg(&patch)?;
                let mut body = json!({ "patch": patch });
                if let Some(r) = revision {
                    body["revision"] = json!(r);
                }
                let d = self.call("PATCH", "/v1/settings", Vec::new(), Some(body), 30)?;
                self.say(format!("설정을 바꿨어요. revision: {}", d["revision"].as_str().unwrap_or("")));
            }
        }
        Ok(())
    }

    fn record(&self, cmd: RecordCmd) -> Res {
        match cmd {
            RecordCmd::Status => {
                let d = self.get("/v1/recording")?;
                if self.json {
                    return Ok(());
                }
                let r = &d["recording"];
                if r["active"] == true {
                    println!(
                        "'{}' 녹화 중, {:.1}초, 프레임 {}",
                        r["take"].as_str().unwrap_or(""),
                        r["elapsed_s"].as_f64().unwrap_or(0.0),
                        r["frames"]
                    );
                } else {
                    println!("녹화하고 있지 않아요.");
                }
                if let Some(e) = r["last_error"].as_str() {
                    println!("마지막 오류: {e}");
                }
                if d["last"].is_object() {
                    println!("마지막 저장: {} (파일 {}개)", d["last"]["folder"].as_str().unwrap_or(""), d["last"]["files"]);
                }
                println!("녹화 폴더: {}", d["dir"].as_str().unwrap_or(""));
            }
            RecordCmd::Start { name, actors, fps } => {
                let mut body = json!({ "actors": actors });
                if let Some(n) = name {
                    body["name"] = json!(n);
                }
                if let Some(f) = fps {
                    body["fps"] = json!(f);
                }
                let d = self.post("/v1/recording/start", body, 30)?;
                self.say(format!("'{}' 녹화를 시작했어요.", d["recording"]["take"].as_str().unwrap_or("")));
            }
            RecordCmd::Stop => {
                let d = self.post("/v1/recording/stop", json!({}), 65)?;
                if !self.json {
                    let s = &d["saved"];
                    println!("녹화를 저장했어요: {} (파일 {}개)", s["folder"].as_str().unwrap_or(""), s["files"]);
                    for e in arr(&s["errors"]) {
                        eprintln!("오류: {}", e.as_str().unwrap_or(""));
                    }
                }
            }
        }
        Ok(())
    }

    fn takes(&self, cmd: TakesCmd) -> Res {
        match cmd {
            TakesCmd::List => {
                let d = self.get("/v1/takes")?;
                if !self.json {
                    let kind = |k: &str| match k {
                        "multi" => "멀티트랙",
                        "single" => "단일",
                        "recovered" => "복구됨",
                        _ => "",
                    };
                    let rows = arr(&d["takes"])
                        .iter()
                        .map(|t| {
                            vec![
                                t["name"].as_str().unwrap_or("").into(),
                                kind(t["kind"].as_str().unwrap_or("")).into(),
                                arr(&t["tracks"]).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                                t["duration_ms"].as_f64().filter(|d| *d > 0.0).map(|d| format!("{:.1}초", d / 1000.0)).unwrap_or_default(),
                                t["modified"].as_u64().map(local_time).unwrap_or_default(),
                            ]
                        })
                        .collect();
                    table(&["테이크", "종류", "트랙", "길이", "수정"], rows);
                    println!("폴더: {}", d["root"].as_str().unwrap_or(""));
                }
            }
            TakesCmd::Export { take, format, character, mesh_path } => {
                let mut body = json!({ "take": take_arg(&take), "format": format });
                if let Some(c) = character {
                    // 앱의 작업 폴더가 다를 수 있어서 절대 경로로 보낸다
                    body["character"] = json!(std::path::absolute(&c).map(|p| p.display().to_string()).unwrap_or(c));
                }
                if let Some(m) = mesh_path {
                    body["mesh_path"] = json!(m);
                }
                let d = self.post("/v1/takes/export", body, 305)?;
                if !self.json {
                    for f in arr(&d["files"]) {
                        println!("{}", f.as_str().unwrap_or(""));
                    }
                    for n in arr(&d["notes"]) {
                        println!("  {}", n.as_str().unwrap_or(""));
                    }
                    for e in arr(&d["errors"]) {
                        eprintln!("오류: {}", e.as_str().unwrap_or(""));
                    }
                }
            }
        }
        Ok(())
    }

    fn playback(&self, cmd: PlaybackCmd) -> Res {
        let (path, body) = match cmd {
            PlaybackCmd::Status => {
                let d = self.get("/v1/playback")?;
                if !self.json {
                    if d["player"].is_object() {
                        print_value(&d["player"], 0);
                    } else {
                        println!("재생 중인 테이크가 없어요.");
                    }
                }
                return Ok(());
            }
            PlaybackCmd::Pause => ("pause", json!({})),
            PlaybackCmd::Resume => ("resume", json!({})),
            PlaybackCmd::Seek { ms } => ("seek", json!({ "ms": ms })),
            PlaybackCmd::Speed { speed } => ("speed", json!({ "speed": speed })),
            PlaybackCmd::Loop { on, from, to } => {
                let mut b = json!({ "on": on });
                if let (Some(a), Some(z)) = (from, to) {
                    b["start_ms"] = json!(a);
                    b["end_ms"] = json!(z);
                }
                ("loop", b)
            }
            PlaybackCmd::Mute { track, muted } => ("mute", json!({ "track": track, "muted": muted })),
        };
        let d = self.post(&format!("/v1/playback/{path}"), body, 30)?;
        if !self.json {
            let p = &d["player"];
            println!(
                "{} {:.1}/{:.1}초, 속도 {}{}",
                if p["playing"] == true { "재생 중" } else { "일시정지" },
                p["position_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                p["end_ms"].as_f64().unwrap_or(0.0) / 1000.0,
                p["speed"],
                if p["looping"] == true { ", 반복" } else { "" }
            );
        }
        Ok(())
    }

    fn diag(&self, cmd: DiagCmd) -> Res {
        match cmd {
            DiagCmd::Summary => {
                let d = self.get("/v1/diag/summary")?;
                self.show(&d);
            }
            DiagCmd::SelfTest => {
                let d = self.post("/v1/diag/self-test", json!({}), 65)?;
                if !self.json {
                    for i in arr(&d["items"]) {
                        let mark = if i["skipped"] == true {
                            "건너뜀"
                        } else if i["ok"] == true {
                            "통과"
                        } else {
                            "실패"
                        };
                        println!("[{mark}] {}: {}", i["id"].as_str().unwrap_or(""), i["detail"].as_str().unwrap_or(""));
                        if let Some(h) = i["hint"].as_str() {
                            println!("        -> {h}");
                        }
                    }
                    println!("통과 {}, 실패 {}, 건너뜀 {}", d["passed"], d["failed"], d["skipped"]);
                }
                if d["failed"].as_u64().unwrap_or(0) > 0 {
                    return Err(1);
                }
            }
            DiagCmd::Capture { port, seconds } => {
                if !self.json {
                    eprintln!("UDP {port}에서 {seconds}초 동안 받아요...");
                }
                let d = self.post("/v1/diag/vmc-capture", json!({ "port": port, "seconds": seconds }), seconds as u64 + 35)?;
                if !self.json {
                    println!(
                        "패킷 {}개 (초당 {:.0}), 최대 {} B, 잘못된 패킷 {}, 프레임 간격 {:.1} ms (최대 {:.1})",
                        d["datagrams"],
                        d["pps"].as_f64().unwrap_or(0.0),
                        d["max_datagram"],
                        d["malformed"],
                        d["frame_gap_ms"].as_f64().unwrap_or(0.0),
                        d["frame_gap_max_ms"].as_f64().unwrap_or(0.0)
                    );
                    println!(
                        "본 {}개, 블렌드쉐이프 {}개, 트래커 {}개",
                        d["bones"].as_object().map(|m| m.len()).unwrap_or(0),
                        d["blends"].as_object().map(|m| m.len()).unwrap_or(0),
                        d["trackers"].as_object().map(|m| m.len()).unwrap_or(0)
                    );
                    if let Some(a) = d["addresses"].as_object() {
                        for (k, v) in a {
                            println!("  {k}: {v}");
                        }
                    }
                }
            }
            DiagCmd::LogFile { tail, grep, previous } => {
                let query = q(&[
                    ("tail", tail.map(|t| t.to_string())),
                    ("grep", grep),
                    ("previous", previous.then(|| "true".to_string())),
                ]);
                let d = self.call("GET", "/v1/diag/logs", query, None, 30)?;
                if !self.json {
                    for l in arr(&d["lines"]) {
                        println!("{}", l.as_str().unwrap_or(""));
                    }
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------
// 출력 도우미
// ---------------------------------------------------------------------------------------

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// 이 셸에서 보이는 파일이면 절대 경로로 바꾼다. 아니면 테이크 이름으로 보낸다.
fn take_arg(s: &str) -> String {
    let p = std::path::Path::new(s);
    if p.exists() { std::path::absolute(p).map(|a| a.display().to_string()).unwrap_or_else(|_| s.into()) } else { s.into() }
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

/// JSON 문자열, `@파일`, `-`(표준 입력)
fn read_json_arg(s: &str) -> Res<Value> {
    let text = if s == "-" {
        let mut t = String::new();
        std::io::stdin().read_to_string(&mut t).map_err(|e| {
            eprintln!("표준 입력을 읽지 못했어요: {e}");
            1
        })?;
        t
    } else if let Some(f) = s.strip_prefix('@') {
        std::fs::read_to_string(f).map_err(|e| {
            eprintln!("{f} 파일을 읽지 못했어요: {e}");
            1
        })?
    } else {
        s.to_string()
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
        eprintln!("JSON을 읽지 못했어요: {e}");
        1
    })
}

fn level_ok(line: &Value, min: &str) -> bool {
    let rank = |l: &str| ["trace", "debug", "info", "warn", "error"].iter().position(|x| *x == l).unwrap_or(0);
    min.is_empty() || rank(line["level"].as_str().unwrap_or("")) >= rank(&min.to_ascii_lowercase())
}

fn log_line(l: &Value) -> String {
    format!(
        "{} {:<5} {}: {}",
        l["at"].as_u64().map(local_time).unwrap_or_default(),
        l["level"].as_str().unwrap_or("").to_ascii_uppercase(),
        l["target"].as_str().unwrap_or(""),
        l["message"].as_str().unwrap_or("")
    )
}

/// 로컬 시각 "MM-DD HH:MM:SS". 시간대 오프셋만 반영한다(서머타임 무시).
fn local_time(unix: u64) -> String {
    let t = unix as i64 + utc_offset_secs();
    let (days, rem) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    // 1970-01-01부터 날짜 계산 (Howard Hinnant의 civil_from_days)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(windows)]
fn utc_offset_secs() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tz: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    unsafe { GetTimeZoneInformation(&mut tz) };
    -(tz.Bias as i64) * 60
}

#[cfg(not(windows))]
fn utc_offset_secs() -> i64 {
    0
}

/// 터미널 칸 수. 한글과 한자는 두 칸.
fn cols(s: &str) -> usize {
    s.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFF00..=0xFF60 => 2,
            _ => 1,
        })
        .sum()
}

fn table(headers: &[&str], rows: Vec<Vec<String>>) {
    if rows.is_empty() {
        println!("  (없음)");
        return;
    }
    let mut w: Vec<usize> = headers.iter().map(|h| cols(h)).collect();
    for r in &rows {
        for (i, c) in r.iter().enumerate() {
            w[i] = w[i].max(cols(c));
        }
    }
    let line = |cells: Vec<&str>| {
        let parts: Vec<String> =
            cells.iter().enumerate().map(|(i, c)| format!("{c}{}", " ".repeat(w[i].saturating_sub(cols(c))))).collect();
        println!("  {}", parts.join("  ").trim_end());
    };
    line(headers.to_vec());
    line(w.iter().map(|n| "-".repeat(*n)).collect::<Vec<_>>().iter().map(String::as_str).collect());
    for r in &rows {
        line(r.iter().map(String::as_str).collect());
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => "-".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn print_value(v: &Value, indent: usize) {
    let pad = "  ".repeat(indent);
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                match x {
                    Value::Object(o) if o.is_empty() => println!("{pad}{k}: {{}}"),
                    Value::Array(a) if a.is_empty() => println!("{pad}{k}: []"),
                    Value::Array(a) if a.iter().all(|i| !i.is_object() && !i.is_array()) => {
                        println!("{pad}{k}: {}", a.iter().map(scalar).collect::<Vec<_>>().join(", "))
                    }
                    Value::Object(_) | Value::Array(_) => {
                        println!("{pad}{k}:");
                        print_value(x, indent + 1);
                    }
                    _ => println!("{pad}{k}: {}", scalar(x)),
                }
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                if x.is_object() || x.is_array() {
                    println!("{pad}[{i}]");
                    print_value(x, indent + 1);
                } else {
                    println!("{pad}- {}", scalar(x));
                }
            }
        }
        other => println!("{pad}{}", scalar(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, Parser};

    #[derive(Parser)]
    struct T {
        #[command(flatten)]
        opts: RemoteOpts,
        #[command(subcommand)]
        cmd: RemoteCmd,
    }

    fn parse(args: &[&str]) -> T {
        T::try_parse_from(std::iter::once("orvit").chain(args.iter().copied())).unwrap()
    }

    #[test]
    fn parses_remote_commands() {
        T::command().debug_assert();
        assert!(matches!(parse(&["status"]).cmd, RemoteCmd::Status));
        let t = parse(&["scenes", "open", "라이브 방송", "--json"]);
        assert!(t.opts.json);
        assert!(matches!(t.cmd, RemoteCmd::Scenes { cmd: Some(ScenesCmd::Open { ref name }) } if name == "라이브 방송"));
        let t = parse(&["record", "start", "--actors", "0,2", "--fps", "120", "--url", "http://127.0.0.1:1"]);
        assert_eq!(t.opts.url.as_deref(), Some("http://127.0.0.1:1"));
        match t.cmd {
            RemoteCmd::Record { cmd: Some(RecordCmd::Start { actors, fps, .. }) } => {
                assert_eq!(actors, vec![0, 2]);
                assert_eq!(fps, Some(120.0));
            }
            _ => panic!(),
        }
        match parse(&["actors", "set", "3", "--enabled", "off", "--body", "chingmu:1", "--port", "39541"]).cmd {
            RemoteCmd::Actors { cmd: Some(ActorsCmd::Set(a)) } => {
                assert_eq!((a.id, a.enabled, a.port), (3, Some(false), Some(39541)));
                assert_eq!(a.body.as_deref(), Some("chingmu:1"));
            }
            _ => panic!(),
        }
        assert!(matches!(parse(&["play", "take1", "--loop"]).cmd, RemoteCmd::Play { looping: true, .. }));
        assert!(matches!(parse(&["playback", "loop", "on", "--from", "100", "--to", "900"]).cmd, RemoteCmd::Playback { .. }));
        assert!(matches!(parse(&["logs", "-f", "--level", "warn"]).cmd, RemoteCmd::Logs { follow: true, .. }));
        assert!(matches!(parse(&["mcp"]).cmd, RemoteCmd::Mcp));
        assert!(T::try_parse_from(["orvit", "actors", "set", "1", "--enabled", "maybe"]).is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(cols("abc"), 3);
        assert_eq!(cols("라이브"), 6);
        assert!(level_ok(&json!({"level":"error"}), "warn"));
        assert!(!level_ok(&json!({"level":"info"}), "warn"));
        assert!(level_ok(&json!({"level":"info"}), ""));
        // 시간대와 상관없이 형식만 확인
        assert_eq!(local_time(0).len(), "01-01 00:00:00".len());
    }
}
