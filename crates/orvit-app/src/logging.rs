//! Logging: console + rolling file + in-memory ring for the UI.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use orvit_core::logbuf::{Level, LogBuffer};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

struct RingLayer {
    buf: LogBuffer,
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
        self.buf.push(level, target, msg);
    }
}

/// Keeps the newest log under ~8 MB by rotating to `.1` at startup.
fn open_log_file(dir: &Path) -> Option<std::fs::File> {
    let path = dir.join("orvit.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 8 * 1024 * 1024) {
        let _ = std::fs::rename(&path, dir.join("orvit.log.1"));
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

struct FileWriter(Mutex<std::fs::File>);

impl Write for &FileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap().flush()
    }
}

pub fn init(log_dir: &Path, verbose: bool) -> LogBuffer {
    let buf = LogBuffer::new(5000);
    let default = if verbose { "debug" } else { "info" };
    let filter = || EnvFilter::try_from_env("ORVIT_LOG").unwrap_or_else(|_| EnvFilter::new(default));

    let file_layer = open_log_file(log_dir).map(|f| {
        let w: &'static FileWriter = Box::leak(Box::new(FileWriter(Mutex::new(f))));
        tracing_subscriber::fmt::layer().with_ansi(false).with_writer(move || w).with_filter(filter())
    });
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_target(false).with_filter(filter()))
        .with(file_layer)
        .with(RingLayer { buf: buf.clone() }.with_filter(filter()))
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
    fn backend_warnings_stay_out_of_the_ui_log() {
        assert!(is_backend_noise("wgpu_hal::vulkan::instance", Level::Warn));
        assert!(is_backend_noise("naga::front", Level::Info));
        assert!(!is_backend_noise("wgpu_core::device", Level::Error));
        assert!(!is_backend_noise("orvit_core::engine", Level::Warn));
    }
}
