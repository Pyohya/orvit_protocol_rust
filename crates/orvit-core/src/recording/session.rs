//! Recording session: the engine samples actor state at a fixed rate and hands frames to
//! a writer thread, so disk stalls never delay live output.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crossbeam_channel::{Receiver, Sender, bounded};

use super::orv::{ManifestTrack, OrvHeader, OrvWriter, TakeManifest};

pub enum WriterMsg {
    Open { slot: usize, path: PathBuf, header: Box<OrvHeader>, port: Option<u16> },
    Frame { slot: usize, t_ms: f64, mask: u8, body: Vec<f32>, face: Vec<f32>, fingers: Vec<f32>, props: Vec<f32> },
    Finish { duration_ms: f64 },
}

#[derive(Debug, Clone)]
pub struct SessionResult {
    pub folder: PathBuf,
    pub manifest: Option<PathBuf>,
    pub files: Vec<PathBuf>,
    pub errors: Vec<String>,
}

pub struct WriterThread {
    pub tx: Sender<WriterMsg>,
    join: Option<JoinHandle<SessionResult>>,
}

impl WriterThread {
    pub fn spawn(folder: PathBuf, scene: String) -> Self {
        // Generous queue: a 60 fps take of 8 actors is ~500 messages per second.
        let (tx, rx) = bounded::<WriterMsg>(8192);
        let join = std::thread::Builder::new()
            .name("orvit-rec-writer".into())
            .spawn(move || writer_loop(rx, folder, scene))
            .expect("spawn writer thread");
        Self { tx, join: Some(join) }
    }

    /// Waits for the writer to finalize everything.
    pub fn join(mut self) -> SessionResult {
        self.join.take().unwrap().join().unwrap_or_else(|_| SessionResult {
            folder: PathBuf::new(),
            manifest: None,
            files: vec![],
            errors: vec!["recording writer panicked".into()],
        })
    }
}

struct Slot {
    writer: Option<OrvWriter>,
    file: String,
    performer_id: i64,
    name: String,
    port: Option<u16>,
    failed: bool,
}

fn writer_loop(rx: Receiver<WriterMsg>, folder: PathBuf, scene: String) -> SessionResult {
    let mut slots: Vec<Option<Slot>> = Vec::new();
    let mut errors = Vec::new();
    let mut last_flush = Instant::now();
    let mut duration = 0.0;
    let recorded_at = iso_now();

    loop {
        let msg = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(m) => Some(m),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        };
        match msg {
            Some(WriterMsg::Open { slot, path, header, port }) => {
                if slots.len() <= slot {
                    slots.resize_with(slot + 1, || None);
                }
                let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                let performer_id = header.performer_id;
                let name = header.performer_name.clone().unwrap_or_default();
                let writer = match OrvWriter::create(&path, *header) {
                    Ok(w) => Some(w),
                    Err(e) => {
                        errors.push(format!("{}: {e}", path.display()));
                        None
                    }
                };
                let failed = writer.is_none();
                slots[slot] = Some(Slot { writer, file, performer_id, name, port, failed });
            }
            Some(WriterMsg::Frame { slot, t_ms, mask, body, face, fingers, props }) => {
                if let Some(Some(s)) = slots.get_mut(slot)
                    && let Some(w) = s.writer.as_mut()
                    && let Err(e) = w.push(t_ms, mask, &body, &face, &fingers, &props)
                {
                    errors.push(format!("{}: {e}", s.file));
                    s.writer = None;
                    s.failed = true;
                }
            }
            Some(WriterMsg::Finish { duration_ms }) => {
                duration = duration_ms;
                break;
            }
            None => {}
        }
        if last_flush.elapsed() >= Duration::from_secs(1) {
            last_flush = Instant::now();
            for s in slots.iter_mut().flatten() {
                if let Some(w) = s.writer.as_mut() {
                    let _ = w.flush();
                }
            }
        }
    }

    let mut files = Vec::new();
    let mut tracks = Vec::new();
    for s in slots.into_iter().flatten() {
        let Some(w) = s.writer else {
            if s.failed {
                continue;
            }
            continue;
        };
        if w.frames() == 0 {
            // Nothing arrived for this actor; don't leave an empty take behind.
            let raw = folder.join(format!("{}.raw", s.file));
            drop(w);
            let _ = std::fs::remove_file(raw);
            continue;
        }
        match w.finalize() {
            Ok(p) => {
                files.push(p);
                tracks.push(ManifestTrack {
                    performer_id: s.performer_id,
                    name: s.name,
                    file: s.file,
                    vmc_port: s.port,
                });
            }
            Err(e) => errors.push(format!("{}: {e}", s.file)),
        }
    }

    let manifest = if tracks.is_empty() {
        None
    } else {
        let m = TakeManifest { scene, recorded_at, duration_ms: duration, tracks };
        let stem = folder.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "take".into());
        let path = folder.join(format!("{stem}.orvs"));
        match crate::config::save_json(&path, &m) {
            Ok(()) => Some(path),
            Err(e) => {
                errors.push(e.to_string());
                None
            }
        }
    };
    SessionResult { folder, manifest, files, errors }
}

/// RFC 3339 UTC timestamp without pulling in a date crate.
pub fn iso_now() -> String {
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil(secs);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// Local-time-free stamp for folder names: `20261029-153012`.
pub fn stamp_now() -> String {
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil(secs);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

fn civil(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32)
}

/// Picks a folder name under `root` that doesn't exist yet.
pub fn unique_take_folder(root: &Path, name: &str) -> PathBuf {
    let base = crate::config::sanitize_file_stem(name);
    let mut p = root.join(&base);
    let mut n = 2;
    while p.exists() {
        p = root.join(format!("{base}-{n}"));
        n += 1;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        // 2026-10-29T12:34:56Z
        assert_eq!(civil(1_793_277_296), (2026, 10, 29, 12, 34, 56));
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
    }
}
