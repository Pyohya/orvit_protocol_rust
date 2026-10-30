//! Character mode: write the take onto the skeleton of the character FBX it was recorded
//! with, keeping the rest of that file byte for byte.
//!
//! The take must come from the same rig (the source streamed that character). Bones are
//! matched by name, parents must agree, and the recorded bone offsets have to equal the
//! file's rest offsets up to an axis permutation and one unit factor (2% tolerance), which
//! also tells us how the source's axes map onto the file's.

use std::collections::HashSet;

use glam::{DMat3, DQuat, DVec3};

use super::binary::{self, Document, Node, Prop};
use super::generate::{self, CurveSet, Ids};
use super::scene::{self, Scene};
use super::{FbxError, Issue, Joint, Keys, Skeleton, data, euler_curves, face, fbx_rot, issue, sample, spans};
use crate::recording::orv::OrvTake;
use crate::skeleton::infer_human_bone;

const ANIM_TYPES: [&str; 4] = ["AnimationStack", "AnimationLayer", "AnimationCurveNode", "AnimationCurve"];

struct Fit {
    m: DMat3,
    basis: DQuat,
    scale: f64,
    error: f64,
}

/// Returns the file bytes, bones animated and face curves written.
pub(super) fn apply(
    take: &OrvTake,
    keys: &Keys,
    skel: &Skeleton,
    mut doc: Document,
    warnings: &mut Vec<String>,
) -> Result<(Vec<u8>, usize, usize), FbxError> {
    let scene = Scene::new(&doc);
    let mut issues = Vec::new();
    let names = &take.header.tracks.blendshape_names;
    let face = face::bind(names, &scene, &mut issues);
    for n in &skel.skipped {
        issues.push(issue("UNSUPPORTED_RECORDED_BONE", format!("휴머노이드 본이 아니라 적용할 수 없는 녹화 본이에요: {n}")));
    }
    let matched = match_bones(&skel.joints, &scene, take.header.meta.as_ref(), &mut issues);
    if !issues.is_empty() {
        return Err(FbxError::Mismatch(issues));
    }
    let limbs = scene.models("LimbNode").count();
    let model_name = |id: Option<i64>| id.and_then(|i| scene.get(i)).map(|o| o.name.clone()).unwrap_or_else(|| "없음".into());

    let mut rot_sets = Vec::new();
    let mut pos_sets = Vec::new();
    if !skel.joints.is_empty() {
        let ids: Vec<i64> = matched.iter().map(|m| m.unwrap()).collect();
        for (j, joint) in skel.joints.iter().enumerate() {
            let Some(p) = joint.parent else { continue };
            let actual = scene.model_parent(ids[j]);
            if actual != Some(ids[p]) {
                issues.push(issue(
                    "PARENT_MISMATCH",
                    format!(
                        "부모 본이 달라요: {} (녹화 {}, FBX {})",
                        model_name(Some(ids[j])),
                        model_name(Some(ids[p])),
                        model_name(actual)
                    ),
                ));
            }
        }
        if !issues.is_empty() {
            return Err(FbxError::Mismatch(issues));
        }

        let clip = sample(take, keys, &skel.joints)?;
        let node = |j: usize| scene.get(ids[j]).unwrap().node;
        // Pose-independent: local offsets of the child bones.
        let pairs: Vec<(DVec3, DVec3)> = (0..skel.joints.len())
            .filter(|&j| skel.joints[j].parent.is_some())
            .map(|j| (clip.pos[j][0], scene::vec3(node(j), "Lcl Translation", DVec3::ZERO)))
            .filter(|(s, t)| s.length() > 1e-8 && t.length() > 1e-8)
            .collect();
        if pairs.len() < 5 {
            return Err(FbxError::Mismatch(vec![issue(
                "INSUFFICIENT_OFFSETS",
                "캐릭터 FBX의 축과 단위를 맞춰 볼 몸 본이 부족해요 (5개 이상 필요)".into(),
            )]));
        }
        let fit = match fit(&pairs) {
            Some(f) if f.error.is_finite() && f.error <= 0.02 => f,
            other => {
                let e = other.map(|f| f.error).unwrap_or(1.0) * 100.0;
                return Err(FbxError::Mismatch(vec![issue(
                    "RIG_OFFSETS_MISMATCH",
                    format!(
                        "녹화한 리그가 캐릭터 FBX와 달라요 (본 위치 오차 {e:.1}%). 이 캐릭터로 리타겟해서 녹화한 테이크인지 확인해 주세요"
                    ),
                )]));
            }
        };
        let unit = scene.global_number("UnitScaleFactor").unwrap_or(1.0);
        if !unit.is_finite() || unit <= 0.0 {
            return Err(FbxError::Mismatch(vec![issue("INVALID_UNIT", "캐릭터 FBX의 단위 값이 올바르지 않아요".into())]));
        }

        // Hips is written in the space of its parents, which must be identity.
        let mut seen = HashSet::from([ids[0]]);
        let mut cur = scene.model_parent(ids[0]);
        while let Some(a) = cur {
            if !seen.insert(a) {
                return Err(FbxError::Mismatch(vec![issue("HIERARCHY_CYCLE", "캐릭터 FBX의 본 계층이 순환해요".into())]));
            }
            let n = scene.get(a).unwrap().node;
            let t = scene::vec3(n, "Lcl Translation", DVec3::ZERO);
            let s = scene::vec3(n, "Lcl Scaling", DVec3::ONE);
            if t.length() > 1e-6 || s.distance(DVec3::ONE) > 1e-5 {
                return Err(FbxError::Mismatch(vec![issue(
                    "ROOT_TRANSFORM",
                    "캐릭터 FBX의 Armature 위치와 스케일을 먼저 적용(Apply Transform)해 주세요".into(),
                )]));
            }
            cur = scene.model_parent(a);
        }

        let inv_basis = fit.basis.inverse();
        for (j, joint) in skel.joints.iter().enumerate() {
            let n = node(j);
            let order = scene::number(n, "RotationOrder").unwrap_or(0.0);
            if !(0.0..=5.0).contains(&order) || order.fract() != 0.0 {
                issues.push(issue("ROTATION_ORDER", format!("지원하지 않는 회전 순서예요: {}", model_name(Some(ids[j])))));
                continue;
            }
            let rest = scene::vec3(n, "Lcl Translation", DVec3::ZERO);
            let pre_inv = fbx_rot(scene::vec3(n, "PreRotation", DVec3::ZERO), 0).inverse();
            let post = fbx_rot(scene::vec3(n, "PostRotation", DVec3::ZERO), 0);
            let initial = clip.pos[j][0];
            let root = joint.parent.is_none();
            // Root moves in real distance; children keep the file's rest offset plus the
            // recorded change, scaled into the file's units.
            let pos: Vec<DVec3> = clip.pos[j]
                .iter()
                .map(|&p| if root { fit.m * p / unit } else { fit.m * (p - initial) * fit.scale + rest })
                .collect();
            // Lcl Rotation = Pre^-1 * Q * Post.
            let rot: Vec<DQuat> =
                clip.rot[j].iter().map(|&q| (pre_inv * (fit.basis * q * inv_basis) * post).normalize()).collect();
            let [rx, ry, rz] = euler_curves(&rot, order as u8);
            rot_sets.push(CurveSet {
                target: ids[j],
                property: "Lcl Rotation",
                node_name: "R",
                channels: vec![("X", rx), ("Y", ry), ("Z", rz)],
            });
            let axis = |k: usize| pos.iter().map(|v| v[k] as f32).collect::<Vec<_>>();
            pos_sets.push(CurveSet {
                target: ids[j],
                property: "Lcl Translation",
                node_name: "T",
                channels: vec![("X", axis(0)), ("Y", axis(1)), ("Z", axis(2))],
            });
        }
        if !issues.is_empty() {
            return Err(FbxError::Mismatch(issues));
        }
        warnings.push(format!(
            "캐릭터 FBX 본 {limbs}개 중 {}개에 모션을 넣었어요. 나머지 본은 기준 자세 그대로예요",
            skel.joints.len()
        ));
        let factor = fit.scale * unit;
        if (factor - 1.0).abs() > 0.01 {
            warnings.push(format!(
                "자식 본 위치를 {}배로 맞췄어요. 골반 이동은 실제 거리로 저장했어요",
                fmt_sig(factor)
            ));
        }
    }

    // Face: one curve node per channel, so each mesh gets its own (importers expect that).
    let mut face_sets = Vec::new();
    if !face.tracks.is_empty() {
        match spans(take, keys, |f| !f.face.is_empty()) {
            None => warnings.push("얼굴 프레임이 없어서 표정은 넣지 않았어요".into()),
            Some(sp) => {
                for (track, channels) in &face.tracks {
                    let name = &names[*track];
                    let read = |i: usize| -> Result<f64, FbxError> {
                        let v = take.frame(i).face[*track];
                        if !v.is_finite() {
                            return Err(data(format!("얼굴 프레임 값이 올바르지 않아요: {name}")));
                        }
                        if !(0.0..=1.0).contains(&v) {
                            return Err(data(format!(
                                "표정값이 0~1 범위를 벗어났어요: {name}. Unity .anim으로는 값 그대로 저장할 수 있어요"
                            )));
                        }
                        Ok(v as f64)
                    };
                    let mut values = Vec::with_capacity(sp.len());
                    for &(a, b, w) in &sp {
                        let va = read(a)?;
                        let v = if a == b || w <= 0.0 { va } else { va + (read(b)? - va) * w };
                        values.push((v * 100.0) as f32);
                    }
                    for &ch in channels {
                        face_sets.push(CurveSet {
                            target: ch,
                            property: "DeformPercent",
                            node_name: "DeformPercent",
                            channels: vec![("DeformPercent", values.clone())],
                        });
                    }
                }
            }
        }
    }
    let bound = face.tracks.len();
    if !names.is_empty() {
        if bound > 0 && !face_sets.is_empty() {
            warnings.push(format!("표정 {bound}개를 메시 {}개의 블렌드셰이프에 연결했어요", face.meshes));
        }
        if bound == 0 {
            if skel.joints.is_empty() {
                return Err(data("캐릭터 FBX에 녹화 표정과 같은 이름의 블렌드셰이프가 없어요"));
            }
            warnings.push(
                "캐릭터 FBX에 녹화 표정과 같은 이름의 블렌드셰이프가 없어서 얼굴은 넣지 않았어요. Unity .anim으로 따로 내보낼 수 있어요"
                    .into(),
            );
        } else if !face.missing.is_empty() {
            let shown: Vec<&str> = face.missing.iter().take(5).map(|s| s.as_str()).collect();
            let more = face.missing.len().saturating_sub(shown.len());
            let tail = if more > 0 { format!(" 외 {more}개") } else { String::new() };
            warnings.push(format!(
                "캐릭터 FBX에 없는 표정 {}개는 넣지 않았어요: {}{tail}",
                face.missing.len(),
                shown.join(", ")
            ));
        }
    }

    let max_id = scene.objects.keys().copied().max().unwrap_or(0);
    let bones = rot_sets.len();
    let face_curves = face_sets.len();
    let mut sets = rot_sets;
    sets.extend(pos_sets);
    sets.extend(face_sets);
    let anim = generate::animation(&keys.ktime, &sets, &mut Ids::after(max_id));
    merge(&mut doc, anim, keys)?;
    Ok((binary::write(&doc).map_err(|e| data(e.0))?, bones, face_curves))
}

fn fmt_sig(v: f64) -> String {
    let s = format!("{v:.5}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Matches each joint to a LimbNode: by the vendor name saved in old takes
/// (`meta.skeletonSourceNames`), otherwise by the same name inference the sources use.
fn match_bones(
    joints: &[Joint],
    scene: &Scene,
    meta: Option<&serde_json::Value>,
    issues: &mut Vec<Issue>,
) -> Vec<Option<i64>> {
    let mut limbs: Vec<_> = scene.models("LimbNode").collect();
    limbs.sort_by_key(|o| o.id);
    let sources = meta.and_then(|m| m.get("skeletonSourceNames")).and_then(|v| v.as_object());
    let mut used = HashSet::new();
    joints
        .iter()
        .map(|j| {
            let found: Result<i64, Issue> = if let Some(src) = sources {
                match src.get(&j.name).and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                    None => Err(issue("SOURCE_NAME_MISSING", format!("녹화에 원래 본 이름이 없어요: {}", j.name))),
                    Some(orig) => {
                        let m: Vec<i64> = limbs.iter().filter(|o| o.name == orig).map(|o| o.id).collect();
                        match m.len() {
                            0 => Err(issue("BONE_MISSING", format!("캐릭터 FBX에 본이 없어요: {orig} ({})", j.name))),
                            1 => Ok(m[0]),
                            n => Err(issue("BONE_DUPLICATE", format!("캐릭터 FBX에 같은 이름의 본이 {n}개 있어요: {orig}"))),
                        }
                    }
                }
            } else {
                let mut m: Vec<(usize, i64, &str)> = limbs
                    .iter()
                    .filter(|o| infer_human_bone(&o.name) == Some(j.bone))
                    .map(|o| (scene.depth(o.id), o.id, o.name.as_str()))
                    .collect();
                m.sort();
                match m.as_slice() {
                    [] => Err(issue("BONE_MISSING", format!("캐릭터 FBX에서 {}에 해당하는 본을 찾지 못했어요", j.name))),
                    [a, b, ..] if a.0 == b.0 => Err(issue(
                        "BONE_DUPLICATE",
                        format!("캐릭터 FBX에 {}로 볼 수 있는 본이 여러 개 있어요: {}, {}", j.name, a.2, b.2),
                    )),
                    [a, ..] => Ok(a.1),
                }
            };
            match found {
                Ok(id) if !used.insert(id) => {
                    issues.push(issue(
                        "SOURCE_NAME_DUPLICATE",
                        format!("여러 녹화 본이 같은 캐릭터 본을 가리켜요: {}", j.name),
                    ));
                    None
                }
                Ok(id) => Some(id),
                Err(i) => {
                    issues.push(i);
                    None
                }
            }
        })
        .collect()
}

/// Best signed axis permutation (proper rotations only) and scale taking recorded offsets
/// onto the file's offsets.
fn fit(pairs: &[(DVec3, DVec3)]) -> Option<Fit> {
    const PERMS: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let target_sq: f64 = pairs.iter().map(|(_, t)| t.length_squared()).sum();
    let mut best: Option<Fit> = None;
    for perm in PERMS {
        for signs in 0..8u8 {
            // Row i of the matrix picks source axis perm[i] with a sign.
            let mut cols = [[0.0f64; 3]; 3];
            for (i, &axis) in perm.iter().enumerate() {
                cols[axis][i] = if signs & (1 << i) != 0 { -1.0 } else { 1.0 };
            }
            let m = DMat3::from_cols_array_2d(&cols);
            if m.determinant() < 0.0 {
                continue;
            }
            let moved: Vec<DVec3> = pairs.iter().map(|(s, _)| m * *s).collect();
            let denom: f64 = moved.iter().map(|v| v.length_squared()).sum();
            let scale = moved.iter().zip(pairs).map(|(v, (_, t))| v.dot(*t)).sum::<f64>() / denom;
            if scale.is_nan() || scale <= 0.0 {
                continue;
            }
            let err = moved.iter().zip(pairs).map(|(v, (_, t))| (*v * scale).distance_squared(*t)).sum::<f64>();
            let error = (err / target_sq).sqrt();
            if best.as_ref().is_none_or(|b| error < b.error) {
                best = Some(Fit { m, basis: DQuat::from_mat3(&m), scale, error });
            }
        }
    }
    best
}

/// Swaps the file's animation for ours and drops its takes.
fn merge(doc: &mut Document, anim: generate::Anim, keys: &Keys) -> Result<(), FbxError> {
    let is_anim = |n: &Node| n.name.starts_with("Animation");
    let objects = doc.node_mut("Objects").ok_or_else(|| FbxError::Character("Objects 노드가 없어요".into()))?;
    let removed: HashSet<i64> =
        objects.children.iter().filter(|n| is_anim(n)).filter_map(|n| n.prop(0).and_then(Prop::as_i64)).collect();
    objects.children.retain(|n| !is_anim(n));
    objects.children.extend(anim.objects);

    let dead = |n: &Node| {
        n.name == "C" && [1, 2].iter().any(|&k| n.prop(k).and_then(Prop::as_i64).is_some_and(|id| removed.contains(&id)))
    };
    match doc.node_mut("Connections") {
        Some(c) => {
            c.children.retain(|n| !dead(n));
            c.children.extend(anim.connections);
        }
        None => doc.nodes.push(Node::block("Connections", vec![], anim.connections)),
    }

    if let Some(defs) = doc.node_mut("Definitions") {
        let counts = [1, 1, anim.curve_nodes, anim.curves];
        for (name, count) in ANIM_TYPES.iter().zip(counts) {
            let existing = defs.children.iter_mut().find(|n| {
                n.name == "ObjectType" && n.prop(0).and_then(Prop::as_bytes) == Some(name.as_bytes())
            });
            match existing {
                // Keep the file's PropertyTemplate, only the count changes.
                Some(n) => match n.child_mut("Count") {
                    Some(c) => c.props = vec![Prop::I32(count as i32)],
                    None => n.children.insert(0, Node::new("Count", vec![Prop::I32(count as i32)])),
                },
                None => defs.children.push(generate::object_type(name, count)),
            }
        }
        let total: i64 = defs
            .children
            .iter()
            .filter(|n| n.name == "ObjectType")
            .filter_map(|n| n.child("Count")?.prop(0)?.as_i64())
            .sum();
        if let Some(c) = defs.child_mut("Count") {
            c.props = vec![Prop::I32(total as i32)];
        }
    }

    let fps = keys.fps;
    let stop = keys.ktime.last().copied().unwrap_or(0);
    if let Some(p70) = doc.node_mut("GlobalSettings").and_then(|g| g.child_mut("Properties70")) {
        let timing = generate::timing(fps, stop);
        let names: Vec<Vec<u8>> =
            timing.iter().filter_map(|n| n.prop(0).and_then(Prop::as_bytes).map(|b| b.to_vec())).collect();
        p70.children.retain(|n| !n.prop(0).and_then(Prop::as_bytes).is_some_and(|b| names.iter().any(|x| x == b)));
        p70.children.extend(timing);
    }
    doc.nodes.retain(|n| n.name != "Takes");
    Ok(())
}
