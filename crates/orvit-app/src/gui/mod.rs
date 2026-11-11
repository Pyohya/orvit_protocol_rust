//! The desktop window: a Tauri webview showing the React UI in `ui/`. The UI calls the
//! commands below and receives a `telemetry` event about 20 times a second while a scene
//! is open. The runtime (engine, sources, output) only exists while a scene is open.

mod account;
mod connect;
mod curves;
pub(crate) mod dto;
mod remote;
pub(crate) mod takes;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use orvit_core::config::{Scene, Settings};
use orvit_core::logbuf::{Level, LogBuffer};
use orvit_core::recording::fx::FxSettings;
use orvit_core::recording::{LoopRange, PlayerCmd};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};

use self::dto::*;
use crate::account::Accounts;
use crate::monitor::Monitor;
use crate::paths::AppPaths;
use crate::runtime::Runtime;
use crate::scenes;
use crate::testsignal::TestSignal;

type Res<T> = Result<T, String>;

struct AppState {
    paths: AppPaths,
    logs: LogBuffer,
    account: std::sync::Arc<Accounts>,
    rt: Mutex<Option<Runtime>>,
    /// The take being played, for the player's name in telemetry.
    playing: Mutex<Option<PathBuf>>,
    monitor: Mutex<Option<(Monitor, Instant)>>,
    test: Mutex<Option<TestSignal>>,
}

impl AppState {
    fn with_rt<T>(&self, f: impl FnOnce(&mut Runtime) -> T) -> Res<T> {
        self.rt.lock().as_mut().map(f).ok_or_else(|| "열린 씬이 없습니다.".to_string())
    }
}

pub fn run(paths: AppPaths, logs: LogBuffer) -> anyhow::Result<()> {
    let logs_dir = paths.logs.clone();
    let account = Accounts::open(&paths);
    let state = AppState {
        paths,
        logs,
        account,
        rt: Mutex::new(None),
        playing: Mutex::new(None),
        monitor: Mutex::new(None),
        test: Mutex::new(None),
    };
    let app = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            app_info,
            local_ips,
            list_models,
            open_path,
            pick_folder,
            pick_file,
            account::account_get,
            account::account_sign_up,
            account::account_sign_in,
            account::account_verify_email,
            account::account_resend_code,
            account::account_cancel_verify,
            account::account_sign_out,
            account::account_licenses,
            account::account_activate,
            account::account_activate_owned,
            account::account_deactivate,
            account::account_release,
            account::account_refresh,
            scenes_list,
            scene_last,
            scene_create,
            scene_rename,
            scene_duplicate,
            scene_delete,
            scene_open,
            scene_close,
            scene_switch,
            workspace_get,
            settings_set,
            scene_set,
            import_legacy,
            source_reconnect,
            output_set_paused,
            recording_start,
            recording_stop,
            takes_list,
            take_play,
            player_cmd,
            playback_stop,
            export_bvh,
            export_fbx,
            export_anim,
            curves::take_curves,
            logs_since,
            logs_clear,
            monitor_start,
            monitor_stop,
            monitor_reset,
            monitor_stats,
            test_signal_start,
            test_signal_stop,
            test_signal_running,
            remote::api_status,
            connect::update_status,
            connect::update_check,
            connect::update_skip,
            connect::api_token,
            connect::api_token_rotate,
            connect::agents_list,
            connect::agent_connect,
            connect::agent_disconnect,
            connect::cli_path_status,
            connect::cli_path_set,
        ])
        .setup(|app| {
            // Tauri panics on a setup error and then waits forever with no window, so
            // failures are handled here instead.
            let settled = watchdog(app.state::<AppState>().paths.logs.clone());
            let res = start(app);
            let _ = settled.send(());
            if let Err(e) = res {
                tracing::error!("시작하지 못해 종료해요: {e}");
                error_box(&e.to_string(), &app.state::<AppState>().paths.logs);
                app.handle().exit(1);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .inspect_err(|e| error_box(&e.to_string(), &logs_dir))?;
    let mut code = 0;
    app.run(move |app, event| match event {
        // Tauri ends the process with 0 whatever code exit() was given
        tauri::RunEvent::ExitRequested { code: Some(c), .. } => code = c,
        tauri::RunEvent::Exit => {
            let state = app.state::<AppState>();
            if let Some(rt) = state.rt.lock().take() {
                rt.close();
            }
            // The ChingMu DLL's thread can only be stopped once, so it waits for exit.
            orvit_sources::chingmu::shutdown_dll();
            crate::logging::flush();
            if code != 0 {
                std::process::exit(code);
            }
        }
        _ => {}
    });
    Ok(())
}

const WEBVIEW_HINT: &str =
    "화면(WebView2)을 띄우지 못했어요. Microsoft Edge WebView2 런타임을 설치하거나 복구한 뒤 다시 실행해 주세요.";

/// Opens the window, then the threads and the local API. Nothing holds a port until the
/// window is really up.
fn start(app: &mut tauri::App) -> anyhow::Result<()> {
    if let Err(e) = tauri::webview_version() {
        anyhow::bail!("{WEBVIEW_HINT}\n원인: WebView2 런타임을 찾지 못했어요 ({e})");
    }
    let logs = app.state::<AppState>().logs.clone();
    let seq = logs.last_seq();
    let win = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title("Orvit Protocol")
        .inner_size(1440.0, 900.0)
        .min_inner_size(1100.0, 680.0)
        .decorations(false)
        .shadow(true)
        .center()
        .build()?;
    // On the main thread Tauri creates the webview inside build() but only logs a
    // failure and still returns Ok, so check that the window exists.
    if win.inner_size().is_err() {
        let why = logs.since(seq).into_iter().rev().find(|l| l.level == Level::Error).map(|l| l.message);
        anyhow::bail!("{WEBVIEW_HINT}\n원인: {}", why.as_deref().unwrap_or("창을 만들지 못했어요"));
    }
    let handle = app.handle().clone();
    std::thread::Builder::new().name("orvit-ui-feed".into()).spawn(move || feed(handle))?;
    remote::start(app.handle());
    connect::start(app.handle());
    account::start(app.handle());
    Ok(())
}

/// WebView2 can also hang while starting, leaving a blank borderless window that can't be
/// closed. If [`start`] hasn't returned by then, show the error and quit. No port is open
/// yet at that point.
fn watchdog(logs_dir: PathBuf) -> crossbeam_channel::Sender<()> {
    let (tx, rx) = crossbeam_channel::bounded::<()>(1);
    let _ = std::thread::Builder::new().name("orvit-start-watchdog".into()).spawn(move || {
        if let Err(crossbeam_channel::RecvTimeoutError::Timeout) = rx.recv_timeout(Duration::from_secs(30)) {
            tracing::error!("WebView2가 30초 안에 시작하지 않아 종료해요");
            error_box(&format!("{WEBVIEW_HINT}\n원인: WebView2가 30초 안에 시작하지 않았어요."), &logs_dir);
            crate::logging::flush();
            std::process::exit(1);
        }
    });
    tx
}

/// Native error box for when there is no window to show the error in.
fn error_box(detail: &str, logs_dir: &Path) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Orvit Protocol")
        .set_description(format!(
            "Orvit Protocol을 시작하지 못해서 종료해요.\n\n{detail}\n\n로그 폴더: {}",
            logs_dir.display()
        ))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// What to do about a main window that has been gone for `gone`.
#[derive(Debug, PartialEq)]
enum Orphan {
    Wait,
    /// Ask Tauri to exit the normal way.
    AskExit,
    /// The event loop didn't do it: stop the engine ourselves and end the process.
    Force,
}

fn orphan_step(gone: Duration, asked: bool) -> Orphan {
    if gone >= Duration::from_secs(20) {
        Orphan::Force
    } else if gone >= Duration::from_secs(3) && !asked {
        Orphan::AskExit
    } else {
        Orphan::Wait
    }
}

/// Ticks the runtime (debounced saves, player cleanup) and pushes telemetry to the UI.
fn feed(app: tauri::AppHandle) {
    let mut last: Option<(Instant, u64)> = None;
    let mut pps = 0.0f32;
    let mut gone: Option<Instant> = None;
    let mut asked = false;
    loop {
        std::thread::sleep(Duration::from_millis(50));
        let state = app.state::<AppState>();
        // No window but still running: the engine would keep the ports with nothing to
        // stop it, and the next start would only say "already running".
        if app.get_webview_window("main").is_some() {
            gone = None;
        } else {
            match orphan_step(gone.get_or_insert_with(Instant::now).elapsed(), asked) {
                Orphan::Wait => {}
                Orphan::AskExit => {
                    asked = true;
                    app.exit(0);
                }
                Orphan::Force => {
                    tracing::warn!("창이 닫혔는데 프로그램이 끝나지 않아서 직접 정리하고 종료해요");
                    // waits here if the normal exit is still saving a take
                    if let Some(rt) = state.rt.lock().take() {
                        rt.close();
                    }
                    orvit_sources::chingmu::shutdown_dll();
                    crate::logging::flush();
                    std::process::exit(0);
                }
            }
            continue;
        }
        let snapshot = {
            let mut rt = state.rt.lock();
            rt.as_mut().map(|rt| {
                rt.tick();
                let player = rt.player().map(|p| p.status());
                (rt.telemetry(), player)
            })
        };
        let Some((tel, player)) = snapshot else {
            last = None;
            continue;
        };
        let tel = tel.read().clone();
        let now = Instant::now();
        match last {
            Some((at, count)) if now.duration_since(at) >= Duration::from_millis(250) => {
                pps = tel.datagrams.saturating_sub(count) as f32 / now.duration_since(at).as_secs_f32();
                last = Some((now, tel.datagrams));
            }
            None => last = Some((now, tel.datagrams)),
            _ => {}
        }
        let playing = state.playing.lock().clone();
        let player = player.zip(playing).map(|(s, p)| PlayerDto::new(s, &p));
        let _ = app.emit("telemetry", TelemetryDto::new(&tel, pps, player));
    }
}

// ---------------------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------------------

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    data_dir: String,
    scenes_dir: String,
    logs_dir: String,
    portable: bool,
}

#[tauri::command]
fn app_info(s: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        data_dir: s.paths.data.display().to_string(),
        scenes_dir: s.paths.scenes.display().to_string(),
        logs_dir: s.paths.logs.display().to_string(),
        portable: s.paths.portable,
    }
}

#[tauri::command]
fn local_ips() -> Vec<String> {
    orvit_sources::udp::local_ipv4().iter().map(|i| i.to_string()).collect()
}

#[tauri::command]
fn list_models(s: State<'_, AppState>) -> Vec<String> {
    s.paths.list_models()
}

#[tauri::command]
fn open_path(path: String) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
}

#[tauri::command]
async fn pick_folder() -> Option<String> {
    rfd::FileDialog::new().pick_folder().map(|p| p.display().to_string())
}

#[tauri::command]
async fn pick_file(name: String, extensions: Vec<String>) -> Option<String> {
    rfd::FileDialog::new().add_filter(name, &extensions).pick_file().map(|p| p.display().to_string())
}

// ---------------------------------------------------------------------------------------
// Scenes (hub)
// ---------------------------------------------------------------------------------------

#[tauri::command]
fn scenes_list(s: State<'_, AppState>) -> Vec<SceneDto> {
    scenes::list(&s.paths)
        .into_iter()
        .map(|x| SceneDto {
            name: x.name,
            actors: x.actors,
            ports: x.ports,
            modified: x.modified.map(secs),
            error: x.error,
        })
        .collect()
}

#[tauri::command]
fn scene_last(s: State<'_, AppState>) -> Option<String> {
    scenes::last_opened(&s.paths)
}

#[tauri::command]
fn scene_create(s: State<'_, AppState>, name: String) -> Res<String> {
    scenes::create(&s.paths, &name)
}

#[tauri::command]
fn scene_rename(s: State<'_, AppState>, old: String, new: String) -> Res<String> {
    scenes::rename(&s.paths, &old, &new)
}

#[tauri::command]
fn scene_duplicate(s: State<'_, AppState>, name: String) -> Res<String> {
    scenes::duplicate(&s.paths, &name)
}

#[tauri::command]
fn scene_delete(s: State<'_, AppState>, name: String) -> Res<()> {
    scenes::delete(&s.paths, &name)
}

/// Sign-in and a valid licence lease, checked offline (see `account`). Only opening a
/// scene is gated; a scene that is already open never stops.
fn require_license(s: &AppState) -> Res<()> {
    s.account.require()
}

/// Starts the runtime with `name` open. Closes whatever was open first.
#[tauri::command]
async fn scene_open(s: State<'_, AppState>, name: String) -> Res<()> {
    require_license(&s)?;
    if let Some(old) = s.rt.lock().take() {
        old.close();
    }
    let rt = Runtime::open(s.paths.clone(), &name).map_err(|e| e.to_string())?;
    *s.rt.lock() = Some(rt);
    Ok(())
}

/// Stops the runtime and frees its ports. Returns what an unfinished recording saved.
#[tauri::command]
async fn scene_close(s: State<'_, AppState>) -> Res<Option<SavedDto>> {
    let rt = s.rt.lock().take();
    *s.playing.lock() = None;
    Ok(rt.and_then(Runtime::close).map(saved))
}

#[tauri::command]
fn scene_switch(s: State<'_, AppState>, name: String) -> Res<()> {
    s.with_rt(|rt| rt.open_scene(&name))?.map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Workspace {
    scene_name: Option<String>,
    settings: Settings,
    scene: Scene,
    issues: Vec<IssueDto>,
    recordings_dir: String,
}

fn issues(scene: &Scene) -> Vec<IssueDto> {
    scene.issues().into_iter().map(|i| IssueDto { actor: i.actor, message: i.message }).collect()
}

#[tauri::command]
fn workspace_get(s: State<'_, AppState>) -> Res<Workspace> {
    s.with_rt(|rt| Workspace {
        scene_name: rt.scene_name().map(str::to_string),
        settings: rt.settings().clone(),
        scene: rt.scene().clone(),
        issues: issues(rt.scene()),
        recordings_dir: rt.recordings_root().display().to_string(),
    })
}

#[tauri::command]
fn settings_set(s: State<'_, AppState>, api: State<'_, crate::api::ApiServer>, settings: Settings) -> Res<()> {
    api.sync(&settings.api);
    s.with_rt(|rt| rt.update_settings(settings))
}

#[tauri::command]
fn scene_set(s: State<'_, AppState>, scene: Scene) -> Res<Vec<IssueDto>> {
    s.with_rt(|rt| {
        rt.update_scene(scene);
        issues(rt.scene())
    })
}

#[tauri::command]
async fn import_legacy(s: State<'_, AppState>, dir: String) -> Res<Vec<String>> {
    s.with_rt(|rt| rt.import_legacy(std::path::Path::new(&dir)))
}

// ---------------------------------------------------------------------------------------
// Live control
// ---------------------------------------------------------------------------------------

#[tauri::command]
fn source_reconnect(s: State<'_, AppState>, key: String) -> Res<()> {
    s.with_rt(|rt| rt.reconnect(&key))
}

#[tauri::command]
fn output_set_paused(s: State<'_, AppState>, paused: bool) -> Res<()> {
    s.with_rt(|rt| rt.set_paused(paused))
}

#[tauri::command]
fn recording_start(s: State<'_, AppState>, name: String, actors: Vec<u32>, fps: f32) -> Res<()> {
    s.with_rt(|rt| rt.start_recording(name, actors, fps))?.map_err(|e| e.to_string())
}

fn saved(r: orvit_core::recording::session::SessionResult) -> SavedDto {
    SavedDto { folder: r.folder.display().to_string(), files: r.files.len(), errors: r.errors }
}

#[tauri::command]
async fn recording_stop(s: State<'_, AppState>) -> Res<Option<SavedDto>> {
    // Wait outside the runtime lock: saving a long take takes a while, and the screen
    // and every other command need the runtime meanwhile.
    let rx = s.with_rt(|rt| rt.begin_stop_recording())?;
    let res = crate::runtime::wait_saved(&rx);
    if let Some(r) = &res {
        let _ = s.with_rt(|rt| rt.last_recording = Some(r.clone()));
    }
    Ok(res.map(saved))
}

#[tauri::command]
fn takes_list(s: State<'_, AppState>) -> Res<Vec<TakeDto>> {
    let root = s.with_rt(|rt| rt.recordings_root())?;
    Ok(takes::scan(&root))
}

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum PlayerCmdDto {
    Play,
    Pause,
    Seek { ms: f64 },
    Speed { speed: f32 },
    Loop { on: bool },
    LoopRange { range: Option<(f64, f64)> },
    Fx { fx: FxSettings },
    Mute { track: usize, muted: bool },
}

#[tauri::command]
async fn take_play(s: State<'_, AppState>, path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    s.with_rt(|rt| rt.play(&p))?.map_err(|e| e.to_string())?;
    *s.playing.lock() = Some(p);
    Ok(())
}

#[tauri::command]
fn player_cmd(s: State<'_, AppState>, cmd: PlayerCmdDto) -> Res<()> {
    let cmd = match cmd {
        PlayerCmdDto::Play => PlayerCmd::Play,
        PlayerCmdDto::Pause => PlayerCmd::Pause,
        PlayerCmdDto::Seek { ms } => PlayerCmd::Seek(ms),
        PlayerCmdDto::Speed { speed } => PlayerCmd::Speed(speed),
        PlayerCmdDto::Loop { on } => PlayerCmd::Loop(on),
        PlayerCmdDto::LoopRange { range } => {
            PlayerCmd::LoopRange(range.map(|(a, b)| LoopRange { start_ms: a, end_ms: b }))
        }
        PlayerCmdDto::Fx { fx } => PlayerCmd::Fx(fx),
        PlayerCmdDto::Mute { track, muted } => PlayerCmd::Mute { track, muted },
    };
    s.with_rt(|rt| rt.player_cmd(cmd))
}

#[tauri::command]
fn playback_stop(s: State<'_, AppState>) -> Res<()> {
    *s.playing.lock() = None;
    s.with_rt(|rt| rt.stop_playback())
}

#[tauri::command]
async fn export_bvh(path: String) -> Vec<Result<String, String>> {
    takes::export_bvh(std::path::Path::new(&path))
}

/// `character`: the character FBX to apply the take to; `None` writes bones only.
#[tauri::command]
async fn export_fbx(path: String, character: Option<String>) -> Vec<Result<takes::ExportDone, String>> {
    takes::export_fbx(std::path::Path::new(&path), character.as_deref().map(std::path::Path::new))
}

#[tauri::command]
async fn export_anim(path: String, mesh_path: Option<String>) -> Vec<Result<takes::ExportDone, String>> {
    takes::export_anim(std::path::Path::new(&path), mesh_path.as_deref().unwrap_or(""))
}

// ---------------------------------------------------------------------------------------
// Logs
// ---------------------------------------------------------------------------------------

#[tauri::command]
fn logs_since(s: State<'_, AppState>, seq: u64) -> Vec<LogDto> {
    s.logs
        .since(seq)
        .into_iter()
        .map(|l| LogDto {
            seq: l.seq,
            at: secs(l.at),
            level: match l.level {
                Level::Error => "error",
                Level::Warn => "warn",
                Level::Info => "info",
                Level::Debug => "debug",
                Level::Trace => "trace",
            },
            target: l.target,
            message: l.message,
        })
        .collect()
}

#[tauri::command]
fn logs_clear(s: State<'_, AppState>) {
    s.logs.clear();
}

// ---------------------------------------------------------------------------------------
// Monitor and test signal
// ---------------------------------------------------------------------------------------

#[tauri::command]
fn monitor_start(s: State<'_, AppState>, port: u16) {
    *s.monitor.lock() = Some((Monitor::start(port), Instant::now()));
}

#[tauri::command]
fn monitor_stop(s: State<'_, AppState>) {
    s.monitor.lock().take();
}

#[tauri::command]
fn monitor_reset(s: State<'_, AppState>) {
    if let Some((m, started)) = s.monitor.lock().as_mut() {
        m.reset();
        *started = Instant::now();
    }
}

#[tauri::command]
fn monitor_stats(s: State<'_, AppState>) -> Option<MonitorDto> {
    s.monitor.lock().as_ref().map(|(m, started)| MonitorDto::new(m.stats.lock().clone(), *started))
}

#[tauri::command]
fn test_signal_start(s: State<'_, AppState>, to: String) -> Res<()> {
    let addr: SocketAddr =
        to.trim().parse().map_err(|_| "주소는 IP:포트 형식으로 적어 주세요. 예: 127.0.0.1:39539".to_string())?;
    *s.test.lock() = Some(TestSignal::start(addr, 60.0).map_err(|e| e.to_string())?);
    Ok(())
}

#[tauri::command]
fn test_signal_stop(s: State<'_, AppState>) {
    s.test.lock().take();
}

#[tauri::command]
fn test_signal_running(s: State<'_, AppState>) -> bool {
    s.test.lock().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_without_its_window_ends_itself() {
        let s = Duration::from_secs;
        assert_eq!(orphan_step(s(1), false), Orphan::Wait);
        assert_eq!(orphan_step(s(3), false), Orphan::AskExit);
        // asked already: give the normal exit time (it may be saving a take)
        assert_eq!(orphan_step(s(10), true), Orphan::Wait);
        assert_eq!(orphan_step(s(20), true), Orphan::Force);
        assert_eq!(orphan_step(s(60), false), Orphan::Force);
    }
}
