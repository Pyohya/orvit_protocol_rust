//! Logging: console + rolling file + in-memory ring for the UI.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use orvit_core::logbuf::{Level, LogBuffer};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

struct RingLayer {
    buf: LogBuffer,
    /// Last line and how many times it came again, see [`Repeats`].
    last: Mutex<Repeats<(Level, String, String)>>,
}

/// Collapses a line that repeats back to back. A dead WebView makes Tauri log the same
/// error 20 times a second; left alone that pushes everything else out of the log view
/// and grows the file by megabytes an hour.
struct Repeats<T> {
    last: Option<T>,
    again: u64,
}

impl<T> Default for Repeats<T> {
    fn default() -> Self {
        Self { last: None, again: 0 }
    }
}

impl<T: PartialEq> Repeats<T> {
    /// `None`: same as the line before, don't write it. `Some(n)`: write it; `n` copies of
    /// the previous line were held back and want a note first.
    fn see(&mut self, line: T) -> Option<u64> {
        if self.last.as_ref() == Some(&line) {
            self.again += 1;
            return None;
        }
        self.last = Some(line);
        Some(std::mem::take(&mut self.again))
    }
}

fn repeat_note(n: u64) -> String {
    format!("(바로 위 줄이 {n}번 더 나왔어요)")
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
    fields: String,
    /// Original target of records bridged from the `log` crate (wgpu, winit, ...).
    log_target: Option<String>,
}

impl MessageVisitor {
    fn field(&mut self, name: &str, value: String) {
        match name {
            "message" => self.message = value,
            "log.target" => self.log_target = Some(value),
            // The rest of the bridge's metadata (module path, file, line) is noise in the UI.
            n if n.starts_with("log.") => {}
            n => {
                if !self.fields.is_empty() {
                    self.fields.push(' ');
                }
                self.fields.push_str(&format!("{n}={value}"));
            }
        }
    }
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.field(field.name(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.field(field.name(), value.to_string());
    }
}

/// Graphics and windowing crates log driver chatter (Vulkan layers, adapters) at warn
/// level. It belongs in the log file, not in the operator's log view.
fn is_backend_noise(target: &str, level: Level) -> bool {
    level != Level::Error
        && ["wgpu", "naga", "eframe", "egui", "winit", "glutin", "sctk"].iter().any(|p| target.starts_with(p))
}

impl<S: tracing::Subscriber> Layer<S> for RingLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let level = match *meta.level() {
            tracing::Level::ERROR => Level::Error,
            tracing::Level::WARN => Level::Warn,
            tracing::Level::INFO => Level::Info,
            tracing::Level::DEBUG => Level::Debug,
            tracing::Level::TRACE => Level::Trace,
        };
        let mut v = MessageVisitor::default();
        event.record(&mut v);
        let full_target = v.log_target.as_deref().unwrap_or(meta.target());
        if is_backend_noise(full_target, level) {
            return;
        }
        let msg = if v.fields.is_empty() { v.message } else { format!("{} ({})", v.message, v.fields) };
        let target = full_target.split("::").next().unwrap_or("");
        let held = self.last.lock().unwrap_or_else(|e| e.into_inner()).see((level, target.to_string(), msg.clone()));
        match held {
            None => return,
            Some(0) => {}
            Some(n) => self.buf.push(Level::Info, "", repeat_note(n)),
        }
        self.buf.push(level, target, msg);
    }
}

const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;

fn open_log_file(dir: &Path) -> Option<LogFile> {
    let path = dir.join("orvit.log");
    let file = OpenOptions::new().create(true).append(true).open(&path).ok()?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    Some(LogFile { file, size, path, old: dir.join("orvit.log.1"), repeats: Repeats::default() })
}

/// `orvit.log`, moved to `orvit.log.1` when it passes [`MAX_LOG_BYTES`]. Checked on every
/// write, not only at startup: the app can stay up for days.
struct LogFile {
    file: std::fs::File,
    size: u64,
    path: std::path::PathBuf,
    old: std::path::PathBuf,
    repeats: Repeats<Vec<u8>>,
}

impl LogFile {
    /// One formatted event per call.
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // compare without the timestamp in front
        let body = buf.iter().position(|&b| b == b' ').map_or(buf, |i| &buf[i..]);
        match self.repeats.see(body.to_vec()) {
            None => return Ok(buf.len()),
            Some(0) => {}
            Some(n) => self.append(format!("    {}\n", repeat_note(n)).as_bytes())?,
        }
        self.append(buf)?;
        Ok(buf.len())
    }

    fn append(&mut self, buf: &[u8]) -> std::io::Result<()> {
        if self.size + buf.len() as u64 > MAX_LOG_BYTES {
            let _ = std::fs::rename(&self.path, &self.old);
            if let Ok(f) = OpenOptions::new().create(true).append(true).open(&self.path) {
                self.file = f;
                self.size = 0;
            }
        }
        self.file.write_all(buf)?;
        self.size += buf.len() as u64;
        Ok(())
    }
}

/// A log sink that is written on its own thread.
///
/// The engine thread logs. Writing from it would tie every output to the speed of the
/// sink: a console window in select mode, a pipe nobody reads or a disk that stalls for a
/// few seconds froze all VMC output for as long. Lines that don't fit in the queue are
/// dropped and counted.
struct Background {
    tx: crossbeam_channel::Sender<Vec<u8>>,
    /// Lines handed over and not written yet.
    pending: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
}

const QUEUE: usize = 8192;

impl Background {
    fn spawn(name: &str, mut sink: impl FnMut(&[u8]) + Send + 'static) -> Self {
        let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(QUEUE);
        let pending = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let (p, d) = (pending.clone(), dropped.clone());
        let _ = std::thread::Builder::new().name(name.into()).spawn(move || {
            for line in rx {
                let lost = d.swap(0, Ordering::Relaxed);
                if lost > 0 {
                    sink(format!("    (로그 {lost}줄은 쓰지 못하고 버렸어요)\n").as_bytes());
                }
                sink(&line);
                p.fetch_sub(1, Ordering::Release);
            }
        });
        Self { tx, pending, dropped }
    }

    /// Waits (briefly) until everything handed over is written. For the end of the process.
    fn drain(&self, limit: Duration) {
        let until = Instant::now() + limit;
        while self.pending.load(Ordering::Acquire) > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Write for &Background {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.pending.fetch_add(1, Ordering::Release);
        if self.tx.try_send(buf.to_vec()).is_err() {
            self.pending.fetch_sub(1, Ordering::Release);
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

static SINKS: std::sync::OnceLock<Vec<&'static Background>> = std::sync::OnceLock::new();

/// Gives the writer threads a moment to finish. Call before the process ends.
pub fn flush() {
    for s in SINKS.get().into_iter().flatten() {
        s.drain(Duration::from_secs(1));
    }
}

/// Panics go to stderr, which a windowed build doesn't have. Put them in the log too,
/// with the place they happened.
pub fn log_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("내부 오류(panic): {info}");
        // a panic on the main thread ends the process right after
        flush();
        default(info);
    }));
}

pub fn init(log_dir: &Path, verbose: bool) -> LogBuffer {
    let buf = LogBuffer::new(5000);
    let default = if verbose { "debug" } else { "info" };
    let filter = || EnvFilter::try_from_env("ORVIT_LOG").unwrap_or_else(|_| EnvFilter::new(default));

    let mut sinks = Vec::new();
    let file_layer = open_log_file(log_dir).map(|mut f| {
        let w: &'static Background = Box::leak(Box::new(Background::spawn("orvit-log-file", move |line| {
            let _ = f.write(line);
        })));
        sinks.push(w);
        tracing_subscriber::fmt::layer().with_ansi(false).with_writer(move || w).with_filter(filter())
    });
    let console: &'static Background = Box::leak(Box::new(Background::spawn("orvit-log-console", |line| {
        let _ = std::io::stdout().write_all(line);
    })));
    sinks.push(console);
    let _ = SINKS.set(sinks);
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_target(false).with_writer(move || console).with_filter(filter()))
        .with(file_layer)
        .with(RingLayer { buf: buf.clone(), last: Mutex::default() }.with_filter(filter()))
        .try_init();
    buf
}

/// Console-only logging for the standalone tools.
pub fn init_console(verbose: bool) {
    let filter =
        EnvFilter::try_from_env("ORVIT_LOG").unwrap_or_else(|_| EnvFilter::new(if verbose { "debug" } else { "info" }));
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_target(false).with_filter(filter))
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_file_rolls_over_while_running() {
        let dir = std::env::temp_dir().join(format!("orvit-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("orvit.log"));
        let mut f = open_log_file(&dir).unwrap();
        for i in 0..(MAX_LOG_BYTES / 1024 + 10) {
            let line = format!("t {i:<1021}\n");
            f.write(line.as_bytes()).unwrap();
        }
        let now = std::fs::metadata(dir.join("orvit.log")).unwrap().len();
        let old = std::fs::metadata(dir.join("orvit.log.1")).unwrap().len();
        assert!(now <= 11 * 1024, "{now}");
        assert!(old > MAX_LOG_BYTES - 2048 && old <= MAX_LOG_BYTES, "{old}");
        drop(f);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A sink that never finishes a write must not hold up whoever logs.
    #[test]
    fn a_stuck_sink_does_not_block_the_caller() {
        let (hold, wait) = crossbeam_channel::bounded::<()>(0);
        let bg = Background::spawn("test-log", move |_| {
            let _ = wait.recv();
        });
        let t0 = Instant::now();
        for i in 0..(QUEUE * 3) {
            (&bg).write_all(format!("line {i}\n").as_bytes()).unwrap();
        }
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?} for {} lines", t0.elapsed(), QUEUE * 3);
        assert!(bg.dropped.load(Ordering::Relaxed) >= QUEUE, "what doesn't fit is dropped, not waited for");
        drop(hold);
    }

    /// Lines come out in order and `flush` waits for them.
    #[test]
    fn background_lines_arrive_in_order() {
        let out = Arc::new(Mutex::new(Vec::new()));
        let o = out.clone();
        let bg = Background::spawn("test-log", move |l| o.lock().unwrap().push(l.to_vec()));
        for i in 0..500 {
            (&bg).write_all(format!("{i}").as_bytes()).unwrap();
        }
        bg.drain(Duration::from_secs(2));
        let got: Vec<String> = out.lock().unwrap().iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
        assert_eq!(got, (0..500).map(|i| i.to_string()).collect::<Vec<_>>());
    }

    #[test]
    fn a_line_repeating_back_to_back_is_written_once() {
        let dir = std::env::temp_dir().join(format!("orvit-log-rep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("orvit.log"));
        let mut f = open_log_file(&dir).unwrap();
        f.write(b"12:00:00.000 INFO start\n").unwrap();
        for i in 0..500 {
            f.write(format!("12:00:{:02}.{i:03} ERROR WebView2 error: gone\n", i / 20).as_bytes()).unwrap();
        }
        f.write(b"12:01:00.000 INFO next\n").unwrap();
        drop(f);
        let text = std::fs::read_to_string(dir.join("orvit.log")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 4, "{text}");
        assert!(lines[1].ends_with("ERROR WebView2 error: gone"));
        assert!(lines[2].contains("499"), "{}", lines[2]);
        assert!(lines[3].ends_with("INFO next"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn backend_warnings_stay_out_of_the_ui_log() {
        assert!(is_backend_noise("wgpu_hal::vulkan::instance", Level::Warn));
        assert!(is_backend_noise("naga::front", Level::Info));
        assert!(!is_backend_noise("wgpu_core::device", Level::Error));
        assert!(!is_backend_noise("orvit_core::engine", Level::Warn));
    }
}
