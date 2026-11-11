//! `.orv` take files, byte-compatible with the previous app.
//!
//! ```text
//! "ORV\x01"                      magic
//! u32 BE                         header length (fixed, padded)
//! JSON header, NUL padded        rewritten in place on finalize
//! frames...                      f64 BE timestamp ms, u8 track mask, f32 BE values
//! u32 BE × totalFrames           frame offsets (absolute)
//! ```
//!
//! A finished file is the whole raw stream gzipped. Track masks: body 1, face 2,
//! fingers 4, props 8. Body, finger and prop entries are 7 floats (px py pz qx qy qz qw),
//! face entries 1 float.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAGIC: [u8; 4] = [0x4f, 0x52, 0x56, 0x01];
pub const TRACK_BODY: u8 = 0x01;
pub const TRACK_FACE: u8 = 0x02;
pub const TRACK_FINGERS: u8 = 0x04;
pub const TRACK_PROPS: u8 = 0x08;
const MAX_HEADER_LEN: u32 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackInfo {
    pub bone_names: Vec<String>,
    pub blendshape_names: Vec<String>,
    pub finger_bone_names: Vec<String>,
    pub prop_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrvHeader {
    pub version: u32,
    pub fps: f64,
    pub tracks: TrackInfo,
    pub total_frames: u64,
    pub duration_ms: f64,
    pub performer_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub performer_name: Option<String>,
    pub recorded_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_index_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_end_offset: Option<u64>,
}

impl OrvHeader {
    fn floats_for(&self, mask: u8) -> usize {
        let t = &self.tracks;
        let mut n = 0;
        if mask & TRACK_BODY != 0 {
            n += t.bone_names.len() * 7;
        }
        if mask & TRACK_FACE != 0 {
            n += t.blendshape_names.len();
        }
        if mask & TRACK_FINGERS != 0 {
            n += t.finger_bone_names.len() * 7;
        }
        if mask & TRACK_PROPS != 0 {
            n += t.prop_names.len() * 7;
        }
        n
    }
}

/// One frame's values, split by track. Slices are empty for tracks not in the mask.
#[derive(Debug, Clone, Copy)]
pub struct FrameRef<'a> {
    pub t_ms: f64,
    pub mask: u8,
    pub body: &'a [f32],
    pub face: &'a [f32],
    pub fingers: &'a [f32],
    pub props: &'a [f32],
}

#[derive(Debug, Clone, Copy)]
struct FrameRec {
    t_ms: f64,
    mask: u8,
    start: usize,
}

/// A take loaded into memory.
#[derive(Debug, Clone)]
pub struct OrvTake {
    pub header: OrvHeader,
    frames: Vec<FrameRec>,
    data: Vec<f32>,
    /// True when the file was not finalized and frames were recovered by scanning.
    pub recovered: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum OrvError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error(".orv 파일이 아니에요")]
    BadMagic,
    #[error("헤더가 깨졌어요: {0}")]
    Header(String),
    #[error("녹화가 형식 한도(4 GB)를 넘었어요")]
    TooLarge,
}

impl OrvTake {
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn frame(&self, i: usize) -> FrameRef<'_> {
        let r = self.frames[i];
        let t = &self.header.tracks;
        let mut at = r.start;
        let mut take = |bit: u8, n: usize| -> &[f32] {
            if r.mask & bit != 0 {
                let s = &self.data[at..at + n];
                at += n;
                s
            } else {
                &[]
            }
        };
        let body = take(TRACK_BODY, t.bone_names.len() * 7);
        let face = take(TRACK_FACE, t.blendshape_names.len());
        let fingers = take(TRACK_FINGERS, t.finger_bone_names.len() * 7);
        let props = take(TRACK_PROPS, t.prop_names.len() * 7);
        FrameRef { t_ms: r.t_ms, mask: r.mask, body, face, fingers, props }
    }

    pub fn first_ms(&self) -> f64 {
        self.frames.first().map(|f| f.t_ms).unwrap_or(0.0)
    }

    pub fn last_ms(&self) -> f64 {
        self.frames.last().map(|f| f.t_ms).unwrap_or(0.0)
    }

    /// Index of the last frame with timestamp ≤ `t_ms`.
    pub fn index_at(&self, t_ms: f64) -> Option<usize> {
        let n = self.frames.partition_point(|f| f.t_ms <= t_ms);
        n.checked_sub(1)
    }

    pub fn load(path: &Path) -> Result<Self, OrvError> {
        let mut bytes = Vec::new();
        match File::open(path) {
            Ok(mut f) => {
                f.read_to_end(&mut bytes)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // An interrupted finalize leaves `<take>.orv.raw` behind.
                let raw = raw_path(path);
                File::open(&raw)?.read_to_end(&mut bytes)?;
            }
            Err(e) => return Err(e.into()),
        }
        if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut out = Vec::with_capacity(bytes.len() * 4);
            match flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut out) {
                Ok(_) => bytes = out,
                Err(e) => {
                    let raw = raw_path(path);
                    if raw.exists() {
                        bytes.clear();
                        File::open(&raw)?.read_to_end(&mut bytes)?;
                    } else {
                        return Err(e.into());
                    }
                }
            }
        }
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, OrvError> {
        if bytes.len() < 8 || bytes[..4] != MAGIC {
            return Err(OrvError::BadMagic);
        }
        let hlen = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
        if hlen == 0 || hlen > MAX_HEADER_LEN || 8 + hlen as usize > bytes.len() {
            return Err(OrvError::Header(format!("헤더 길이 {hlen}")));
        }
        let hbytes = &bytes[8..8 + hlen as usize];
        let end = hbytes.iter().position(|&b| b == 0).unwrap_or(hbytes.len());
        let text = std::str::from_utf8(&hbytes[..end]).map_err(|e| OrvError::Header(e.to_string()))?;
        let header: OrvHeader = serde_json::from_str(text).map_err(|e| OrvError::Header(e.to_string()))?;

        let data_start = 8 + hlen as usize;
        let data_end = match header.frame_index_offset.or(header.data_end_offset) {
            Some(o) if header.total_frames > 0 && (o as usize) <= bytes.len() && o as usize >= data_start => o as usize,
            _ => bytes.len(),
        };
        let recovered = header.total_frames == 0 || data_end == bytes.len();

        // Scan sequentially; every frame's size follows from its mask, so the index is
        // only a convenience and a truncated tail is simply dropped.
        let mut frames = Vec::new();
        let mut data = Vec::new();
        let mut pos = data_start;
        while pos + 9 <= data_end {
            let t_ms = f64::from_be_bytes(bytes[pos..pos + 8].try_into().unwrap());
            let mask = bytes[pos + 8];
            if mask & !0x0f != 0 || !t_ms.is_finite() {
                break;
            }
            let n = header.floats_for(mask);
            let body_end = pos + 9 + n * 4;
            if body_end > data_end {
                break;
            }
            let start = data.len();
            for c in bytes[pos + 9..body_end].chunks_exact(4) {
                data.push(f32::from_be_bytes(c.try_into().unwrap()));
            }
            frames.push(FrameRec { t_ms, mask, start });
            pos = body_end;
        }
        Ok(Self { header, frames, data, recovered })
    }
}

fn raw_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".raw");
    PathBuf::from(p)
}

/// Streams frames to disk. Call [`OrvWriter::finalize`] to write the index and compress.
pub struct OrvWriter {
    path: PathBuf,
    raw: PathBuf,
    file: BufWriter<File>,
    header: OrvHeader,
    header_len: u32,
    pos: u64,
    offsets: Vec<u32>,
    first_ms: Option<f64>,
    last_ms: f64,
    scratch: Vec<u8>,
    /// Frames must start at or below this offset.
    limit: u64,
}

/// Frame offsets in the index are u32.
pub const MAX_TAKE_BYTES: u64 = u32::MAX as u64;

impl OrvWriter {
    /// Creates `<path>.raw` and writes the header. The final `.orv` appears on finalize.
    pub fn create(path: &Path, mut header: OrvHeader) -> Result<Self, OrvError> {
        let raw = raw_path(path);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        header.total_frames = 0;
        header.duration_ms = 0.0;
        header.frame_index_offset = None;
        header.data_end_offset = None;

        // Reserve room for the largest values finalize can write.
        let mut widest = header.clone();
        widest.total_frames = 9_999_999_999;
        widest.duration_ms = 9_999_999_999.0;
        widest.frame_index_offset = Some(9_999_999_999);
        widest.data_end_offset = Some(9_999_999_999);
        let header_len = serde_json::to_vec(&widest).unwrap().len() as u32 + 16;

        let mut file = BufWriter::with_capacity(64 * 1024, File::create(&raw)?);
        file.write_all(&MAGIC)?;
        file.write_all(&header_len.to_be_bytes())?;
        let mut hbuf = serde_json::to_vec(&header).unwrap();
        hbuf.resize(header_len as usize, 0);
        file.write_all(&hbuf)?;
        let pos = 8 + header_len as u64;
        Ok(Self {
            path: path.to_path_buf(),
            raw,
            file,
            header,
            header_len,
            pos,
            offsets: Vec::new(),
            first_ms: None,
            last_ms: 0.0,
            scratch: Vec::with_capacity(4096),
            limit: MAX_TAKE_BYTES,
        })
    }

    /// Lowers the size limit (tests; the format's own limit is [`MAX_TAKE_BYTES`]).
    pub fn set_limit(&mut self, bytes: u64) {
        self.limit = bytes.min(MAX_TAKE_BYTES);
    }

    pub fn header(&self) -> &OrvHeader {
        &self.header
    }

    pub fn frames(&self) -> usize {
        self.offsets.len()
    }

    /// Appends a frame. Slices must match the header's track sizes for every bit in `mask`.
    pub fn push(
        &mut self,
        t_ms: f64,
        mask: u8,
        body: &[f32],
        face: &[f32],
        fingers: &[f32],
        props: &[f32],
    ) -> Result<(), OrvError> {
        let t = &self.header.tracks;
        debug_assert!(mask & TRACK_BODY == 0 || body.len() == t.bone_names.len() * 7);
        debug_assert!(mask & TRACK_FACE == 0 || face.len() == t.blendshape_names.len());
        debug_assert!(mask & TRACK_FINGERS == 0 || fingers.len() == t.finger_bone_names.len() * 7);
        debug_assert!(mask & TRACK_PROPS == 0 || props.len() == t.prop_names.len() * 7);
        if self.pos > self.limit {
            return Err(OrvError::TooLarge);
        }
        self.scratch.clear();
        self.scratch.extend_from_slice(&t_ms.to_be_bytes());
        self.scratch.push(mask);
        for (bit, vals) in [(TRACK_BODY, body), (TRACK_FACE, face), (TRACK_FINGERS, fingers), (TRACK_PROPS, props)] {
            if mask & bit != 0 {
                for v in vals {
                    self.scratch.extend_from_slice(&v.to_be_bytes());
                }
            }
        }
        self.file.write_all(&self.scratch)?;
        self.offsets.push(self.pos as u32);
        self.pos += self.scratch.len() as u64;
        self.first_ms.get_or_insert(t_ms);
        self.last_ms = t_ms;
        Ok(())
    }

    /// Pushes buffered bytes to the OS so a crash loses at most this much.
    pub fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }

    /// Writes the index, rewrites the header, then gzips `<path>.raw` into `<path>`.
    pub fn finalize(mut self) -> Result<PathBuf, OrvError> {
        let index_at = self.pos;
        for o in &self.offsets {
            self.file.write_all(&o.to_be_bytes())?;
        }
        self.file.flush()?;
        let mut file = self.file.into_inner().map_err(|e| e.into_error())?;

        self.header.total_frames = self.offsets.len() as u64;
        self.header.duration_ms = self.last_ms - self.first_ms.unwrap_or(self.last_ms);
        self.header.frame_index_offset = Some(index_at);
        self.header.data_end_offset = Some(index_at);
        let mut hbuf = serde_json::to_vec(&self.header).unwrap();
        hbuf.resize(self.header_len as usize, 0);
        file.seek(SeekFrom::Start(8))?;
        file.write_all(&hbuf)?;
        file.sync_all()?;
        drop(file);

        let tmp = self.path.with_extension("orv.gztmp");
        {
            let mut src = File::open(&self.raw)?;
            let dst = File::create(&tmp)?;
            let mut gz = flate2::write::GzEncoder::new(BufWriter::new(dst), flate2::Compression::new(6));
            io::copy(&mut src, &mut gz)?;
            let w = gz.finish()?;
            w.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        }
        fs::rename(&tmp, &self.path)?;
        let _ = fs::remove_file(&self.raw);
        Ok(self.path)
    }
}

/// Multi-actor take manifest (`.orvs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TakeManifest {
    pub scene: String,
    pub recorded_at: String,
    pub duration_ms: f64,
    pub tracks: Vec<ManifestTrack>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ManifestTrack {
    pub performer_id: i64,
    pub name: String,
    /// Relative to the manifest's folder.
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vmc_port: Option<u16>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> OrvHeader {
        OrvHeader {
            version: 1,
            fps: 60.0,
            tracks: TrackInfo {
                bone_names: vec!["Hips".into(), "Spine".into()],
                blendshape_names: vec!["jawOpen".into()],
                finger_bone_names: vec![],
                prop_names: vec!["Sword".into()],
            },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 2,
            performer_name: Some("A".into()),
            recorded_at: "2026-10-29T00:00:00Z".into(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        }
    }

    #[test]
    fn write_finalize_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("take.orv");
        let mut w = OrvWriter::create(&path, header()).unwrap();
        let body: Vec<f32> = (0..14).map(|i| i as f32).collect();
        for i in 0..100 {
            let mask = if i % 2 == 0 { TRACK_BODY | TRACK_FACE } else { TRACK_BODY | TRACK_PROPS };
            w.push(i as f64 * 16.6, mask, &body, &[0.5], &[], &[1.0; 7]).unwrap();
        }
        let out = w.finalize().unwrap();
        assert!(!dir.path().join("take.orv.raw").exists());

        let take = OrvTake::load(&out).unwrap();
        assert!(!take.recovered);
        assert_eq!(take.len(), 100);
        assert_eq!(take.header.total_frames, 100);
        assert!((take.header.duration_ms - 99.0 * 16.6).abs() < 1e-6);
        let f = take.frame(3);
        assert_eq!(f.body[13], 13.0);
        assert_eq!(f.props.len(), 7);
        assert!(f.face.is_empty());
        assert_eq!(take.index_at(17.0), Some(1));
        assert_eq!(take.index_at(-1.0), None);
    }

    #[test]
    fn crashed_take_is_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash.orv");
        let mut w = OrvWriter::create(&path, header()).unwrap();
        let body = [0.0f32; 14];
        for i in 0..10 {
            w.push(i as f64, TRACK_BODY, &body, &[], &[], &[]).unwrap();
        }
        w.flush().unwrap();
        // Simulate a crash: drop without finalize, then append half a frame.
        drop(w);
        let raw = dir.path().join("crash.orv.raw");
        let mut f = fs::OpenOptions::new().append(true).open(&raw).unwrap();
        f.write_all(&[0, 1, 2, 3, 4]).unwrap();
        drop(f);

        let take = OrvTake::load(&path).unwrap();
        assert!(take.recovered);
        assert_eq!(take.len(), 10);
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(OrvTake::parse(b"nope"), Err(OrvError::BadMagic)));
        let mut b = MAGIC.to_vec();
        b.extend_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(OrvTake::parse(&b), Err(OrvError::Header(_))));
    }

    #[test]
    fn header_matches_legacy_keys() {
        let text = serde_json::to_string(&header()).unwrap();
        for key in [
            "\"boneNames\"",
            "\"blendshapeNames\"",
            "\"fingerBoneNames\"",
            "\"propNames\"",
            "\"totalFrames\"",
            "\"durationMs\"",
            "\"performerId\"",
            "\"recordedAt\"",
        ] {
            assert!(text.contains(key), "{key}");
        }
    }
}
