//! Binds recorded expression tracks to a character's existing blendshape channels.
//! Never invents a facial rig.

use std::collections::HashSet;

use orvit_vmc::arkit;

use super::binary::Prop;
use super::scene::Scene;
use super::{Issue, issue};

pub(super) struct FaceBinding {
    /// Recorded track index -> BlendShapeChannel ids (one per mesh).
    pub tracks: Vec<(usize, Vec<i64>)>,
    /// Recorded names with no channel in the file.
    pub missing: Vec<String>,
    pub meshes: usize,
}

/// ARKit spellings (`eyeBlink_L`, `EyeBlinkLeft`) compare as the canonical name.
fn key(name: &str) -> String {
    arkit::resolve(name).map(|i| arkit::ARKIT_52[i].to_string()).unwrap_or_else(|| name.to_string())
}

pub(super) fn bind(names: &[String], scene: &Scene, issues: &mut Vec<Issue>) -> FaceBinding {
    let mut channels: Vec<_> =
        scene.objects.values().filter(|o| o.class == "Deformer" && o.kind == "BlendShapeChannel").collect();
    channels.sort_by_key(|o| o.id);
    let keyed: Vec<(String, &_)> = channels.iter().map(|c| (key(&c.name), *c)).collect();

    let mut out = FaceBinding { tracks: Vec::new(), missing: Vec::new(), meshes: 0 };
    let mut seen = HashSet::new();
    let mut meshes = HashSet::new();
    for (i, name) in names.iter().enumerate() {
        let k = key(name);
        if !seen.insert(k.clone()) {
            issues.push(issue("FACE_SOURCE_DUPLICATE", format!("여러 녹화 표정이 같은 이름으로 이어져요: {k}")));
            continue;
        }
        let matches: Vec<_> = keyed.iter().filter(|(ck, _)| *ck == k).map(|(_, c)| *c).collect();
        if matches.is_empty() {
            out.missing.push(name.clone());
            continue;
        }
        let mut used = HashSet::new();
        let mut targets = Vec::new();
        for ch in matches {
            let blends: Vec<i64> = scene.parents(ch.id).filter(|&p| scene.is(p, "Deformer", "BlendShape")).collect();
            let geos: Vec<i64> =
                blends.iter().flat_map(|&b| scene.parents(b)).filter(|&g| scene.is(g, "Geometry", "Mesh")).collect();
            let models: Vec<i64> =
                geos.iter().flat_map(|&g| scene.parents(g)).filter(|&m| scene.is(m, "Model", "Mesh")).collect();
            let shapes = scene.sources(ch.id).filter(|&s| scene.is(s, "Geometry", "Shape")).count();
            // One target shape, full at 100%. Blender writes one 100 per shape vertex
            // instead of one per target, so accept any all-100 list (or none, the default).
            let full = match ch.node.child("FullWeights").map(|n| n.prop(0)) {
                None => true,
                Some(Some(Prop::Array(a))) => {
                    a.to_f64().is_ok_and(|w| !w.is_empty() && w.iter().all(|w| (w - 100.0).abs() < 1e-6))
                }
                Some(_) => false,
            };
            if shapes != 1 || !full {
                issues.push(issue(
                    "FACE_SHAPE_UNSUPPORTED",
                    format!("표정 {}: 100%에서 완성되는 블렌드셰이프 하나만 지원해요", ch.name),
                ));
                continue;
            }
            if blends.len() != 1 || geos.len() != 1 || models.len() != 1 {
                issues.push(issue("FACE_MESH_INVALID", format!("표정이 붙은 메시를 확인할 수 없어요: {}", ch.name)));
                continue;
            }
            if !used.insert(geos[0]) {
                issues.push(issue("FACE_CHANNEL_DUPLICATE", format!("같은 메시에 같은 표정이 여러 개 있어요: {}", ch.name)));
                continue;
            }
            meshes.insert(models[0]);
            targets.push(ch.id);
        }
        if !targets.is_empty() {
            out.tracks.push((i, targets));
        }
    }
    out.meshes = meshes.len();
    out
}
