//! Unity AnimationClip (.anim) export of a take's face track.
//!
//! Recorded expression names and values go in unchanged as blendshape curves: no
//! retargeting, scaling, clamping or smoothing. Keys sit on the recorded timestamps.

use std::fmt::Write as _;
use std::path::Path;

use super::orv::{OrvError, OrvTake};

#[derive(Debug, Clone, Default)]
pub struct AnimOptions {
    /// Path of the face mesh relative to the Animator, `/`-separated. Empty binds to the
    /// Animator's own object.
    pub mesh_path: String,
}

#[derive(Debug, Clone, Default)]
pub struct AnimReport {
    pub frames: usize,
    pub channels: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum AnimError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("녹화를 읽지 못했어요: {0}")]
    Take(#[from] OrvError),
    #[error("{0}")]
    Invalid(String),
}

fn invalid(msg: impl Into<String>) -> AnimError {
    AnimError::Invalid(msg.into())
}

pub fn export_file(source: &Path, opts: &AnimOptions, out: &Path) -> Result<AnimReport, AnimError> {
    if super::same_path(source, out) {
        return Err(invalid("녹화 원본과 다른 저장 경로를 골라 주세요"));
    }
    check_mesh_path(&opts.mesh_path)?;
    let take = OrvTake::load(source)?;
    let (text, report) = to_string(&take, &clip_name(source), opts)?;
    std::fs::write(out, text)?;
    Ok(report)
}

/// Next to the take: `Kim_1_face_raw.anim`.
pub fn default_out(take: &Path) -> std::path::PathBuf {
    super::sibling(take, "_face_raw.anim")
}

/// `take.orv` (or `take.orv.raw`) -> `take_Face_Raw`.
pub fn clip_name(source: &Path) -> String {
    format!("{}_Face_Raw", super::take_stem(source))
}

fn check_mesh_path(p: &str) -> Result<(), AnimError> {
    let bad = p.len() > 1024
        || p.contains(['\\', '\r', '\n', '\0'])
        || p.starts_with('/')
        || p.ends_with('/')
        || p.split('/').any(|s| s == "." || s == "..");
    if bad {
        return Err(invalid("Unity 메시 경로는 Animator 기준 상대 경로로 넣어 주세요. 구분자는 / 예요"));
    }
    Ok(())
}

fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

pub fn to_string(take: &OrvTake, clip_name: &str, opts: &AnimOptions) -> Result<(String, AnimReport), AnimError> {
    check_mesh_path(&opts.mesh_path)?;
    let names = &take.header.tracks.blendshape_names;
    let frames: Vec<usize> = (0..take.len()).filter(|&i| !take.frame(i).face.is_empty()).collect();
    if names.is_empty() || frames.is_empty() {
        return Err(invalid("얼굴 표정이 들어 있는 녹화를 골라 주세요"));
    }
    if !take.recovered && take.len() as u64 != take.header.total_frames {
        return Err(invalid("녹화 프레임 일부가 빠져 있어요"));
    }
    let mut unique = std::collections::HashSet::new();
    if names.iter().any(|n| n.is_empty() || n.contains(['\r', '\n', '\0']) || !unique.insert(n.as_str())) {
        return Err(invalid("녹화 표정 이름이 비어 있거나 겹쳐서 Unity 커브를 만들 수 없어요"));
    }

    // Seconds from the take's first frame, so the clip lines up with an FBX of the same take.
    let origin = take.first_ms() / 1000.0;
    let mut times: Vec<f64> = Vec::with_capacity(frames.len());
    let mut values: Vec<Vec<f32>> = vec![Vec::with_capacity(frames.len()); names.len()];
    for &i in &frames {
        let f = take.frame(i);
        let t = f.t_ms / 1000.0 - origin;
        if times.last().is_some_and(|&last| t <= last) {
            return Err(invalid("녹화 프레임 시간이 앞으로 가지 않는 구간이 있어요"));
        }
        times.push(t);
        for (c, name) in names.iter().enumerate() {
            let v = f.face[c];
            if !v.is_finite() {
                return Err(invalid(format!("올바르지 않은 표정값이 있어서 .anim으로도 저장할 수 없어요: {name}")));
            }
            values[c].push(v);
        }
    }

    let mut curves = String::new();
    for (c, name) in names.iter().enumerate() {
        let data = &values[c];
        let slope = |i: Option<usize>| match i {
            Some(i) if i + 1 < times.len() => (data[i + 1] as f64 - data[i] as f64) / (times[i + 1] - times[i]),
            _ => 0.0,
        };
        curves.push_str("  - curve:\n      serializedVersion: 2\n      m_Curve:\n");
        for (i, t) in times.iter().enumerate() {
            let _ = write!(
                curves,
                "      - serializedVersion: 3\n        time: {t}\n        value: {}\n        inSlope: {}\n        outSlope: {}\n        tangentMode: 69\n        weightedMode: 0\n        inWeight: 0.33333334\n        outWeight: 0.33333334\n",
                data[i],
                slope(i.checked_sub(1)),
                slope(Some(i)),
            );
        }
        let _ = write!(
            curves,
            "      m_PreInfinity: 2\n      m_PostInfinity: 2\n      m_RotationOrder: 4\n    attribute: {}\n    path: {}\n    classID: 137\n    script: {{fileID: 0}}\n",
            quote(&format!("blendShape.{name}")),
            quote(&opts.mesh_path),
        );
    }

    let fps = Some(take.header.fps).filter(|f| f.is_finite() && *f > 0.0).unwrap_or(60.0);
    let stop = times.last().copied().unwrap_or(0.0);
    let mut out = String::with_capacity(curves.len() * 2 + 4096);
    let _ = write!(
        out,
        "%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!74 &7400000\nAnimationClip:\n  m_ObjectHideFlags: 0\n  m_CorrespondingSourceObject: {{fileID: 0}}\n  m_PrefabInstance: {{fileID: 0}}\n  m_PrefabAsset: {{fileID: 0}}\n  m_Name: {}\n  serializedVersion: 6\n  m_Legacy: 0\n  m_Compressed: 0\n  m_UseHighQualityCurve: 1\n  m_RotationCurves: []\n  m_CompressedRotationCurves: []\n  m_EulerCurves: []\n  m_PositionCurves: []\n  m_ScaleCurves: []\n  m_FloatCurves:\n",
        quote(clip_name)
    );
    out.push_str(&curves);
    let _ = write!(
        out,
        "  m_PPtrCurves: []\n  m_SampleRate: {fps}\n  m_WrapMode: 0\n  m_Bounds:\n    m_Center: {{x: 0, y: 0, z: 0}}\n    m_Extent: {{x: 0, y: 0, z: 0}}\n  m_ClipBindingConstant:\n    genericBindings: []\n    pptrCurveMapping: []\n  m_AnimationClipSettings:\n    serializedVersion: 2\n    m_AdditiveReferencePoseClip: {{fileID: 0}}\n    m_AdditiveReferencePoseTime: 0\n    m_StartTime: 0\n    m_StopTime: {stop}\n    m_OrientationOffsetY: 0\n    m_Level: 0\n    m_CycleOffset: 0\n    m_HasAdditiveReferencePose: 0\n    m_LoopTime: 0\n    m_LoopBlend: 0\n    m_LoopBlendOrientation: 0\n    m_LoopBlendPositionY: 0\n    m_LoopBlendPositionXZ: 0\n    m_KeepOriginalOrientation: 1\n    m_KeepOriginalPositionY: 1\n    m_KeepOriginalPositionXZ: 1\n    m_HeightFromFeet: 0\n    m_Mirror: 0\n  m_EditorCurves:\n"
    );
    out.push_str(&curves);
    out.push_str(
        "  m_EulerEditorCurves: []\n  m_HasGenericRootTransform: 0\n  m_HasMotionFloatCurves: 0\n  m_Events: []\n",
    );
    let report = AnimReport {
        frames: times.len(),
        channels: names.len(),
        warnings: vec![
            "표정 이름과 값을 녹화된 그대로 저장했어요. 0~100 배율 변환도 하지 않았어요".into(),
            "Unity에서 Animator 기준 메시 경로와 실제 블렌드셰이프 이름이 같아야 재생돼요. 몸 모션은 이 파일에 들어가지 않아요"
                .into(),
        ],
    };
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::orv::{OrvHeader, OrvWriter, TRACK_FACE, TrackInfo};

    const NAMES: [&str; 2] = ["eye.Blink.L", "Custom:口 \"open\""];
    const TIMES: [f64; 3] = [1000.0, 1017.0, 1050.0];

    fn record(dir: &Path, rows: &[[f32; 2]]) -> std::path::PathBuf {
        let header = OrvHeader {
            version: 1,
            fps: 60.0,
            tracks: TrackInfo { blendshape_names: NAMES.iter().map(|s| s.to_string()).collect(), ..Default::default() },
            total_frames: 0,
            duration_ms: 0.0,
            performer_id: 1,
            performer_name: None,
            recorded_at: String::new(),
            meta: None,
            frame_index_offset: None,
            data_end_offset: None,
        };
        let mut w = OrvWriter::create(&dir.join("take.orv"), header).unwrap();
        for (i, row) in rows.iter().enumerate() {
            w.push(TIMES[i], TRACK_FACE, &[], row, &[], &[]).unwrap();
        }
        w.finalize().unwrap()
    }

    struct Curve {
        attribute: String,
        path: String,
        class: String,
        keys: Vec<[f64; 4]>,
    }

    fn section<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
        let a = text.find(start).unwrap() + start.len();
        let b = a + text[a..].find(end).unwrap();
        &text[a..b]
    }

    fn curves(block: &str) -> Vec<Curve> {
        block
            .split("  - curve:\n")
            .filter(|c| !c.trim().is_empty())
            .map(|c| {
                let field = |k: &str| {
                    c.lines().find_map(|l| l.strip_prefix(&format!("    {k}: "))).unwrap().to_string()
                };
                let nums = |k: &str| -> Vec<f64> {
                    c.lines().filter_map(|l| l.strip_prefix(&format!("        {k}: "))).map(|v| v.parse().unwrap()).collect()
                };
                let (t, v, i, o) = (nums("time"), nums("value"), nums("inSlope"), nums("outSlope"));
                Curve {
                    attribute: field("attribute"),
                    path: field("path"),
                    class: field("classID"),
                    keys: (0..t.len()).map(|k| [t[k], v[k], i[k], o[k]]).collect(),
                }
            })
            .collect()
    }

    #[test]
    fn keeps_labels_values_timing_and_mesh_path() {
        let dir = tempfile::tempdir().unwrap();
        let samples = [[-0.25f32, 25.0], [0.5, 73.25], [1.5, 150.0]];
        let input = record(dir.path(), &samples);
        let source = std::fs::read(&input).unwrap();
        let output = dir.path().join("take.anim");
        let opts = AnimOptions { mesh_path: "Avatar Variant/Face.002".into() };
        let report = export_file(&input, &opts, &output).unwrap();
        assert_eq!(report.channels, 2);
        assert_eq!(report.frames, 3);

        let text = std::fs::read_to_string(&output).unwrap();
        assert!(text.starts_with("%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!74 &7400000\n"));
        assert!(text.contains("  m_Name: \"take_Face_Raw\"\n"));
        let float = section(&text, "  m_FloatCurves:\n", "  m_PPtrCurves: []");
        let editor = section(&text, "  m_EditorCurves:\n", "  m_EulerEditorCurves: []");
        assert_eq!(float, editor);
        let list = curves(float);
        assert_eq!(list.len(), 2);
        for (c, curve) in list.iter().enumerate() {
            assert_eq!(curve.attribute, serde_json::to_string(&format!("blendShape.{}", NAMES[c])).unwrap());
            assert_eq!(curve.path, "\"Avatar Variant/Face.002\"");
            assert_eq!(curve.class, "137");
            assert_eq!(curve.keys.len(), 3);
            for (k, key) in curve.keys.iter().enumerate() {
                assert_eq!(key[1], samples[k][c] as f64);
                assert!((key[0] - (TIMES[k] - TIMES[0]) / 1000.0).abs() < 1e-10);
            }
            let out0 = (samples[1][c] - samples[0][c]) as f64 / 0.017;
            assert!((curve.keys[0][3] - out0).abs() < 1e-8);
            assert_eq!(curve.keys[1][2], curve.keys[0][3]);
            assert_eq!(curve.keys[0][2], 0.0);
            assert_eq!(curve.keys[2][3], 0.0);
        }
        assert!(text.contains("  m_SampleRate: 60\n"));
        assert!(text.contains("    m_StopTime: 0.05"));

        // Source untouched; bad requests leave the earlier output alone.
        assert_eq!(std::fs::read(&input).unwrap(), source);
        let saved = std::fs::read(&output).unwrap();
        assert!(export_file(&input, &AnimOptions::default(), &input).is_err());
        let up = AnimOptions { mesh_path: "../Face".into() };
        assert!(export_file(&input, &up, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), saved);
        record(dir.path(), &[[0.0, 0.0], [f32::NAN, 0.0], [1.0, 1.0]]);
        assert!(export_file(&input, &AnimOptions::default(), &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), saved);
    }

    #[test]
    fn clip_names() {
        assert_eq!(clip_name(Path::new("a/Kim_1.orv")), "Kim_1_Face_Raw");
        assert_eq!(clip_name(Path::new("Kim_1.ORV.raw")), "Kim_1_Face_Raw");
    }
}
