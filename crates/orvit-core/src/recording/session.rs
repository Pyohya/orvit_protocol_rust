//! Recording session: the engine samples actor state at a fixed rate and hands frames to
//! a writer thread, so disk stalls never delay live output.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crossbeam_channel::{Receiver, Sender, bounded};
use parking_lot::Mutex;

use super::orv::{ManifestTrack, OrvError, OrvHeader, OrvWriter, TakeManifest};

/// Tests make saving slow with this, the way a long take is.
#[cfg(test)]
pub(crate) static FINALIZE_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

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
    /// The first thing that went wrong while writing (disk full, file at its size limit),
    /// for the screen: the recording itself carries on for the other actors.
    pub error: Arc<Mutex<Option<String>>>,
    join: Option<JoinHandle<SessionResult>>,
}

impl WriterThread {
    pub fn spawn(folder: PathBuf, scene: String) -> Self {
        Self::spawn_limited(folder, scene, super::orv::MAX_TAKE_BYTES)
    }

    /// `limit`: size at which a take file is full.
    pub(crate) fn spawn_limited(folder: PathBuf, scene: String, limit: u64) -> Self {
        // Generous queue: a 60 fps take of 8 actors is ~500 messages per second.
        let (tx, rx) = bounded::<WriterMsg>(8192);
        let error = Arc::new(Mutex::new(None));
        let first = error.clone();
        let join = std::thread::Builder::new()
            .name("orvit-rec-writer".into())
            .spawn(move || writer_loop(rx, folder, scene, limit, first))
            .expect("spawn writer thread");
        Self { tx, error, join: Some(join) }
    }

    /// Waits for the writer to finalize everything.
    pub fn join(mut self) -> SessionResult {
        self.join.take().unwrap().join().unwrap_or_else(|_| SessionResult {
            folder: PathBuf::new(),
            manifest: None,
            files: vec![],
            errors: vec!["녹화 저장 스레드가 비정상 종료했어요".into()],
        })
    }
}

struct Slot {
    writer: Option<OrvWriter>,
    file: String,
    performer_id: i64,
    name: String,
    port: Option<u16>,
    /// The file reached its size limit; later frames are dropped, what is there is kept.
    full: bool,
}

fn writer_loop(
    rx: Receiver<WriterMsg>,
    folder: PathBuf,
    scene: String,
    limit: u64,
    first_error: Arc<Mutex<Option<String>>>,
) -> SessionResult {
    let mut slots: Vec<Option<Slot>> = Vec::new();
    let mut errors = Vec::new();
    let mut fail = |msg: String| {
        tracing::error!("녹화 오류: {msg}");
        first_error.lock().get_or_insert_with(|| msg.clone());
        errors.push(msg);
    };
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
                    Ok(mut w) => {
                        w.set_limit(limit);
                        Some(w)
                    }
                    Err(e) => {
                        fail(format!("{}: {e}", path.display()));
                        None
                    }
                };
                slots[slot] = Some(Slot { writer, file, performer_id, name, port, full: false });
            }
            Some(WriterMsg::Frame { slot, t_ms, mask, body, face, fingers, props }) => {
                if let Some(Some(s)) = slots.get_mut(slot)
                    && !s.full
                    && let Some(w) = s.writer.as_mut()
                    && let Err(e) = w.push(t_ms, mask, &body, &face, &fingers, &props)
                {
                    if matches!(e, OrvError::TooLarge) {
                        // what is written so far is intact; finish it as a normal take
                        s.full = true;
                        fail(format!("{}: {e}. 여기까지만 저장해요", s.file));
                    } else {
                        // disk full or gone: leave the .raw for recovery
                        fail(format!("{}: {e}", s.file));
                        s.writer = None;
                    }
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

    #[cfg(test)]
    std::thread::sleep(Duration::from_millis(FINALIZE_DELAY_MS.load(std::sync::atomic::Ordering::Relaxed)));

    let mut files = Vec::new();
    let mut tracks = Vec::new();
    for s in slots.into_iter().flatten() {
        let Some(w) = s.writer else { continue };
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
            Err(e) => fail(format!("{}: {e}", s.file)),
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
                fail(e.to_string());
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

    /// A take that reaches the format's size limit keeps everything recorded up to it
    /// as a normal take.
    #[test]
    fn a_full_take_is_still_saved() {
        use crate::recording::orv::{OrvHeader, OrvTake, TRACK_BODY, TrackInfo};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("long");
        std::fs::create_dir_all(&folder).unwrap();
        let w = WriterThread::spawn_limited(folder.clone(), "scene".into(), 4000);
        let header = OrvHeader {
            version: 1,
            fps: 60.0,
            tracks: TrackInfo { bone_names: vec!["Hips".into()], ..Default::default() },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 1,
            performer_name: Some("Kim".into()),
            recorded_at: String::new(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        };
        w.tx.send(WriterMsg::Open { slot: 0, path: folder.join("Kim_1.orv"), header: Box::new(header), port: None })
            .unwrap();
        for i in 0..500 {
            let frame = WriterMsg::Frame {
                slot: 0,
                t_ms: i as f64 * 16.0,
                mask: TRACK_BODY,
                body: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
                face: vec![],
                fingers: vec![],
                props: vec![],
            };
            w.tx.send(frame).unwrap();
        }
        w.tx.send(WriterMsg::Finish { duration_ms: 8000.0 }).unwrap();
        let seen = w.error.clone();
        let res = w.join();
        assert!(seen.lock().as_deref().is_some_and(|e| e.contains("Kim_1.orv")), "shown while recording");
        assert_eq!(res.files.len(), 1, "the take up to the limit is kept: {:?}", res.errors);
        assert!(res.manifest.is_some());
        assert_eq!(res.errors.len(), 1, "{:?}", res.errors);
        let take = OrvTake::load(&res.files[0]).unwrap();
        assert!(take.len() > 50 && take.len() < 500, "{} frames", take.len());
        assert!(!take.recovered);
        assert!(!folder.join("Kim_1.orv.raw").exists());
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        // 2026-10-29T12:34:56Z
        assert_eq!(civil(1_793_277_296), (2026, 10, 29, 12, 34, 56));
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
    }
}
