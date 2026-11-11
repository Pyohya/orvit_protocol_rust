#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod account;
mod agents;
mod api;
mod cli_path;
mod gui;
mod logging;
mod monitor;
mod net;
mod paths;
mod runtime;
mod scenes;
mod testsignal;
mod update;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clap::{Parser, Subcommand};

use crate::api::Host;
use crate::paths::AppPaths;
use crate::runtime::Runtime;

#[derive(Parser)]
#[command(name = "orvit", version, about = "Orvit Protocol: motion capture → VMC")]
struct Cli {
    /// Folder for settings, scenes, recordings and logs.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Debug-level logging.
    #[arg(long, short, global = true)]
    verbose: bool,
    #[command(flatten)]
    remote: api::cli::RemoteOpts,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run without a window (Ctrl+C to stop).
    Headless {
        /// Scene to open (defaults to the last one).
        #[arg(long)]
        scene: Option<String>,
    },
    /// Import settings and scenes from the previous Electron app's data folder.
    Import { dir: PathBuf },
    /// Export the body track of a take (.orv) as BVH.
    ExportBvh {
        take: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        fps: Option<f64>,
    },
    /// Export a take (.orv) as binary FBX: bones only, or applied to a character FBX.
    ExportFbx {
        take: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        /// Resample at this rate (default: one key per recorded frame).
        #[arg(long)]
        fps: Option<f64>,
        /// The character FBX the take was recorded with; its skeleton and blendshapes get the animation.
        #[arg(long)]
        character: Option<PathBuf>,
    },
    /// Export the face track of a take (.orv) as a Unity .anim clip.
    ExportAnim {
        take: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        /// Face mesh path relative to the Animator, e.g. Body/Face.
        #[arg(long, default_value = "")]
        mesh_path: String,
    },
    /// Print what arrives on a VMC port.
    Monitor {
        #[arg(default_value_t = 39540)]
        port: u16,
    },
    /// Send a synthetic waving avatar to a VMC receiver.
    TestSignal {
        #[arg(long, default_value = "127.0.0.1:39539")]
        to: SocketAddr,
        #[arg(long, default_value_t = 60.0)]
        fps: f32,
    },
    /// 코드 에이전트(Claude Code, Codex, Cursor ...)에 Orvit MCP 서버를 등록. 이름 없이 실행하면 목록
    Connect {
        /// claude-code, claude-desktop, codex, cursor, vscode, windsurf, gemini ...
        client: Option<String>,
    },
    /// 코드 에이전트에서 Orvit MCP 서버를 뺌
    Disconnect { client: String },
    /// 새 버전이 있는지 지금 확인
    Update,
    /// 실행 중인 앱을 로컬 API로 제어 (status, scenes, record, mcp ...)
    #[command(flatten)]
    Remote(api::cli::RemoteCmd),
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    #[cfg(windows)]
    unsafe {
        if cli.cmd.is_some() {
            // Release builds are GUI-subsystem; reattach so CLI output shows up.
            windows_sys::Win32::System::Console::AttachConsole(
                windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
            );
        }
        // 1 ms timer resolution for the fixed-rate loops (ChingMu polling, recording,
        // playback). Windows defaults to ~15.6 ms.
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }

    // Only the commands that run the engine touch the data folder; the standalone tools
    // (export, monitor, test signal) leave no files behind.
    let app = || {
        let paths = AppPaths::resolve(cli.data_dir.clone());
        let logs = logging::init(&paths.logs, cli.verbose);
        logging::log_panics();
        tracing::info!("Orvit Protocol {} 시작, 데이터 폴더: {}", env!("CARGO_PKG_VERSION"), paths.data.display());
        (paths, logs)
    };

    if matches!(
        cli.cmd,
        Some(
            Cmd::ExportBvh { .. }
                | Cmd::ExportFbx { .. }
                | Cmd::ExportAnim { .. }
                | Cmd::Monitor { .. }
                | Cmd::TestSignal { .. }
        )
    ) {
        logging::init_console(cli.verbose);
    }

    let result = match cli.cmd {
        None => {
            let (paths, logs) = app();
            if !single_instance(&paths.data) {
                tracing::info!("이미 실행 중이라 이 창은 띄우지 않아요");
                if !focus_running_window() {
                    already_running_box();
                }
                return Ok(());
            }
            gui::run(paths, logs)
        }
        Some(Cmd::Headless { ref scene }) => {
            let (paths, logs) = app();
            if !single_instance(&paths.data) {
                anyhow::bail!("이 데이터 폴더로 Orvit Protocol이 이미 실행 중이에요. 먼저 그쪽을 끝내 주세요.");
            }
            headless(paths, logs, scene.clone())
        }
        Some(Cmd::Remote(cmd)) => {
            let quiet = cli.remote.json || matches!(cmd, api::cli::RemoteCmd::Mcp);
            let code = api::cli::run(cmd, &cli.remote, cli.data_dir.clone());
            if !quiet {
                print_update_notice(&cli.data_dir);
            }
            std::process::exit(code)
        }
        Some(Cmd::Connect { ref client }) => {
            let paths = AppPaths::resolve(cli.data_dir.clone());
            match client {
                None => {
                    println!("연결할 수 있는 코드 에이전트 (orvit connect <이름>)
");
                    for c in agents::list(&paths) {
                        let state = match (c.installed, c.connected) {
                            (_, true) if c.outdated => "연결됨 (다른 경로, 다시 연결 필요)",
                            (_, true) => "연결됨",
                            (true, false) => "설치됨",
                            (false, false) => "설치 안 됨",
                        };
                        println!("  {:<15} {:<16} {state}", c.id, c.name);
                    }
                    Ok(())
                }
                Some(id) => match agents::connect(id, &paths) {
                    Ok(c) => {
                        println!("{}에 연결했어요. {}", c.name, c.restart_hint);
                        Ok(())
                    }
                    Err(e) => anyhow::bail!(e),
                },
            }
        }
        Some(Cmd::Disconnect { ref client }) => {
            let paths = AppPaths::resolve(cli.data_dir.clone());
            match agents::disconnect(client, &paths) {
                Ok(c) => {
                    println!("{}에서 Orvit을 뺐어요.", c.name);
                    Ok(())
                }
                Err(e) => anyhow::bail!(e),
            }
        }
        Some(Cmd::Update) => {
            let paths = AppPaths::resolve(cli.data_dir.clone());
            let s = update::Updater::new(&paths.data, &paths.settings).check();
            match (&s.latest, &s.error) {
                (_, Some(e)) => anyhow::bail!("확인하지 못했어요: {e}"),
                (Some(r), None) if s.available => {
                    println!("새 버전이 있어요: {} -> {}", s.current, r.version);
                    println!("{}", r.download_url.as_deref().unwrap_or(&r.url));
                }
                _ => println!("최신 버전이에요 ({})", s.current),
            }
            Ok(())
        }
        Some(Cmd::Import { ref dir }) => {
            let dir = dir.clone();
            let (paths, _logs) = app();
            let mut rt = Runtime::new(paths)?;
            let notes = rt.import_legacy(&dir);
            for n in notes {
                println!("참고: {n}");
            }
            println!("{}에서 설정과 씬 {}개를 가져왔어요", dir.display(), rt.paths.list_scenes().len());
            rt.shutdown();
            Ok(())
        }
        Some(Cmd::ExportBvh { take, out, fps }) => {
            let t = orvit_core::recording::OrvTake::load(&take)?;
            let out = out.unwrap_or_else(|| take.with_extension("bvh"));
            let frames = orvit_core::recording::bvh::export(&t, fps, &out)?;
            println!("BVH로 내보냈어요: {} ({frames} 프레임)", out.display());
            Ok(())
        }
        Some(Cmd::ExportFbx { take, out, fps, character }) => {
            use orvit_core::recording::fbx;
            let out = out.unwrap_or_else(|| fbx::default_out(&take, character.is_some()));
            let report = fbx::export_file(&take, &fbx::FbxOptions { fps, character }, &out)?;
            println!("FBX로 내보냈어요: {} ({} 프레임, 본 {}개)", out.display(), report.frames, report.bones);
            for w in report.warnings {
                println!("  {w}");
            }
            Ok(())
        }
        Some(Cmd::ExportAnim { take, out, mesh_path }) => {
            use orvit_core::recording::anim;
            let out = out.unwrap_or_else(|| anim::default_out(&take));
            let report = anim::export_file(&take, &anim::AnimOptions { mesh_path }, &out)?;
            println!("Unity .anim으로 내보냈어요: {} ({} 프레임, 표정 {}개)", out.display(), report.frames, report.channels);
            for w in report.warnings {
                println!("  {w}");
            }
            Ok(())
        }
        Some(Cmd::Monitor { port }) => {
            let m = monitor::Monitor::start(port);
            let stop = ctrlc_flag();
            println!("UDP {port}에서 받는 중이에요. 멈추려면 Ctrl+C를 누르세요");
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(1));
                let s = m.stats.lock().clone();
                if let Some(e) = &s.error {
                    anyhow::bail!("{e}");
                }
                println!(
                    "{:>6.1} pkt/s  패킷 {:>8}  최대 {:>5} B  프레임 간격 {:>5.1} ms (최대 {:>5.1})  본 {}  블렌드 {}  트래커 {}  깨진 패킷 {}",
                    s.pps,
                    s.datagrams,
                    s.max_datagram,
                    s.frame_gap_ms,
                    s.frame_gap_max_ms,
                    s.bones.len(),
                    s.blends.len(),
                    s.trackers.len(),
                    s.malformed
                );
            }
            Ok(())
        }
        Some(Cmd::TestSignal { to, fps }) => {
            let _sig = testsignal::TestSignal::start(to, fps)?;
            println!("{to}로 테스트 신호를 {fps} fps로 보내는 중이에요. 멈추려면 Ctrl+C를 누르세요");
            let stop = ctrlc_flag();
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
            }
            Ok(())
        }
    };

    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::Media::timeEndPeriod(1);
    }
    logging::flush();
    result
}

/// 같은 데이터 폴더로 엔진을 둘 띄우면 같은 포트로 프레임이 두 번씩 나가고 입력 포트도 서로 뺏는다.
/// 먼저 뜬 쪽이 있으면 false. 뮤텍스는 프로세스가 끝날 때까지 쥐고 있는다
#[cfg(windows)]
fn single_instance(data: &std::path::Path) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let full = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    // FNV-1a
    let key = full.to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let name: Vec<u16> = format!("Local\\OrvitProtocol-{key:016x}").encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        !handle.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

#[cfg(not(windows))]
fn single_instance(_data: &std::path::Path) -> bool {
    true
}

/// 이미 떠 있는 창을 앞으로. 창이 없으면(headless이거나 끝나는 중) false
#[cfg(windows)]
fn focus_running_window() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let title: Vec<u16> = "Orvit Protocol".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
        true
    }
}

#[cfg(not(windows))]
fn focus_running_window() -> bool {
    false
}

fn already_running_box() {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Info)
        .set_title("Orvit Protocol")
        .set_description(
            "Orvit Protocol이 이미 실행 중이에요.\n\n창이 안 보이면 방금 닫은 프로그램이 녹화를 저장하는 중일 수 있어요. 잠시 뒤에 다시 실행해 주세요.",
        )
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

/// Codex CLI처럼 명령 끝에 한 줄. 앱이 저장해 둔 확인 결과만 본다.
fn print_update_notice(data_dir: &Option<PathBuf>) {
    let data = data_dir.clone().unwrap_or_else(|| AppPaths::resolve(None).data);
    if let Some(line) = update::cli_notice(&data) {
        eprintln!("
{line}");
    }
}

fn ctrlc_flag() -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let f = flag.clone();
    let _ = ctrlc::set_handler(move || f.store(true, Ordering::Relaxed));
    flag
}

fn headless(paths: AppPaths, logs: orvit_core::logbuf::LogBuffer, scene: Option<String>) -> anyhow::Result<()> {
    // 창과 같은 규칙: 로그인하고 이 PC에 라이선스를 등록해야 씬을 연다. 열린 씬은 멈추지 않는다
    let account = account::Accounts::open(&paths);
    let rt = match account.require() {
        Ok(()) => {
            let mut rt = Runtime::new(paths.clone())?;
            if let Some(s) = scene {
                // 이름을 잘못 적었으면 빈 씬으로 도는 대신 여기서 끝낸다
                if let Err(e) = rt.open_scene(&s) {
                    rt.shutdown();
                    return Err(e);
                }
            }
            Some(rt)
        }
        Err(e) if scene.is_some() => anyhow::bail!(
            "씬을 열 수 없어요: {e}\norvit.exe를 실행해서 로그인하고 라이선스를 등록한 뒤 다시 해 주세요."
        ),
        Err(e) => {
            tracing::warn!("씬을 열지 않고 시작해요: {e} (orvit.exe에서 로그인하고 라이선스를 등록해 주세요)");
            None
        }
    };
    // 켜 둔 동안 임대를 새로 받는다
    account.spawn(|_| {});
    let stop = ctrlc_flag();
    tracing::info!(
        "창 없이 실행 중이에요 (씬: {}). 멈추려면 Ctrl+C를 누르세요",
        rt.as_ref().and_then(|rt| rt.scene_name()).unwrap_or("없음")
    );
    // 로컬 API로 씬을 닫고 다시 열 수 있어서 런타임은 호스트가 갖는다
    let api_cfg = match &rt {
        Some(rt) => rt.settings().api.clone(),
        None => orvit_core::config::load_json::<orvit_core::config::Settings>(&paths.settings).unwrap_or_default().api,
    };
    let host = Arc::new(api::HeadlessHost::licensed(paths, logs, rt, account));
    let server = api::ApiServer::start(host.clone(), &api_cfg);
    let mut tick = 0u32;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(250));
        let mut g = host.runtime();
        let Some(rt) = g.as_mut() else { continue };
        rt.tick();
        tick += 1;
        if tick % 20 == 0 {
            let t = rt.telemetry();
            let t = t.read();
            let actors: Vec<String> =
                t.actors.iter().map(|a| format!("{}[몸 {:.0}Hz 얼굴 {:.0}Hz]", a.name, a.body_hz, a.face_hz)).collect();
            tracing::info!("보낸 패킷 {}개, 오류 {}개; {}", t.datagrams, t.send_errors, actors.join(" "));
        }
    }
    server.stop();
    match host.runtime().take() {
        Some(rt) => rt.shutdown(),
        None => orvit_sources::chingmu::shutdown_dll(),
    }
    Ok(())
}
