use glam::{DMat3, DQuat, DVec3, EulerRot, Quat};
use orvit_vmc::arkit::ARKIT_52;

use super::binary::{self, Array, Document, Node, Prop};
use super::scene::Scene;
use super::*;
use crate::recording::orv::{OrvHeader, OrvWriter, TRACK_BODY, TRACK_FACE, TRACK_FINGERS, TrackInfo};

const BODY: [(&str, [f32; 3]); 10] = [
    ("Hips", [0.0, 0.95, 0.0]),
    ("Spine", [0.0, 0.1, 0.01]),
    ("Chest", [0.0, 0.15, -0.01]),
    ("Neck", [0.0, 0.2, 0.0]),
    ("Head", [0.0, 0.1, 0.02]),
    ("LeftShoulder", [-0.05, 0.15, 0.0]),
    ("LeftUpperArm", [-0.1, 0.0, 0.0]),
    ("LeftLowerArm", [-0.25, 0.0, 0.01]),
    ("LeftUpperLeg", [-0.09, -0.05, 0.0]),
    ("LeftLowerLeg", [0.0, -0.42, 0.01]),
];
const FINGER: (&str, [f32; 3]) = ("LeftIndexProximal", [-0.08, 0.0, 0.02]);
const FRAMES: usize = 31;

/// Recorded (Unity space) rotation of a bone at a frame.
fn rot(name: &str, i: usize) -> Quat {
    let i = i as f32;
    match name {
        "Hips" => Quat::from_rotation_y(i * 0.05),
        "Spine" => Quat::from_rotation_y(i * 0.1),
        "Head" => Quat::from_rotation_z(i * 0.25),
        "LeftUpperArm" => Quat::from_euler(EulerRot::XYZ, 0.3, -0.4, i * 0.05),
        "LeftIndexProximal" => Quat::from_rotation_z(0.2 + i * 0.01),
        _ => Quat::from_rotation_x(0.1),
    }
}

fn pos(name: &str, offset: [f32; 3], i: usize) -> [f32; 3] {
    if name == "Hips" { [offset[0] + i as f32 * 0.01, offset[1], offset[2]] } else { offset }
}

fn rh(q: Quat) -> DQuat {
    DQuat::from_xyzw(-q.x as f64, -q.y as f64, q.z as f64, q.w as f64)
}

fn jaw(i: usize) -> f32 {
    i as f32 / 40.0
}

/// 30 fps take. Frame 0 carries only the face, so body tracks start one frame late.
fn take(dir: &Path, face: bool) -> OrvTake {
    let header = OrvHeader {
        version: 1,
        fps: 30.0,
        tracks: TrackInfo {
            bone_names: BODY.iter().map(|(n, _)| n.to_string()).collect(),
            blendshape_names: if face { ARKIT_52.iter().map(|s| s.to_string()).collect() } else { vec![] },
            finger_bone_names: vec![FINGER.0.to_string()],
            prop_names: vec![],
        },
        total_frames: 0,
        duration_ms: 0.0,
        performer_id: 0,
        performer_name: None,
        recorded_at: String::new(),
        meta: None,
        frame_index_offset: None,
        data_end_offset: None,
    };
    let path = dir.join("take.orv");
    let mut w = OrvWriter::create(&path, header).unwrap();
    let jaw_slot = ARKIT_52.iter().position(|n| *n == "jawOpen").unwrap();
    let blink_slot = ARKIT_52.iter().position(|n| *n == "eyeBlinkLeft").unwrap();
    for i in 0..FRAMES {
        let mut body = Vec::new();
        for (n, o) in BODY {
            let q = rot(n, i);
            body.extend_from_slice(&pos(n, o, i));
            body.extend_from_slice(&[q.x, q.y, q.z, q.w]);
        }
        let q = rot(FINGER.0, i);
        let fingers = [FINGER.1[0], FINGER.1[1], FINGER.1[2], q.x, q.y, q.z, q.w];
        let mut values = [0.0f32; 52];
        values[jaw_slot] = jaw(i);
        values[blink_slot] = 0.5;
        let mut mask = if i == 0 { 0 } else { TRACK_BODY | TRACK_FINGERS };
        if face {
            mask |= TRACK_FACE;
        }
        if mask != 0 {
            w.push(i as f64 * 1000.0 / 30.0, mask, &body, &values, &fingers, &[]).unwrap();
        }
    }
    OrvTake::load(&w.finalize().unwrap()).unwrap()
}

fn model_id(doc: &Document, name: &str) -> i64 {
    let sc = Scene::new(doc);
    sc.objects.values().find(|o| o.class == "Model" && o.name == name).unwrap().id
}

fn curve(doc: &Document, target: i64, prop: &str, ch: &str) -> Vec<f64> {
    let sc = Scene::new(doc);
    let node = sc
        .conns
        .iter()
        .find(|c| c.to == target && c.prop.as_deref() == Some(prop))
        .unwrap_or_else(|| panic!("no {prop} on {target}"))
        .from;
    let want = format!("d|{ch}");
    let id = sc.conns.iter().find(|c| c.to == node && c.prop.as_deref() == Some(want.as_str())).unwrap().from;
    match sc.get(id).unwrap().node.child("KeyValueFloat").unwrap().prop(0) {
        Some(Prop::Array(a)) => a.to_f64().unwrap(),
        _ => panic!("no key values"),
    }
}

fn count(doc: &Document, class: &str) -> usize {
    doc.node("Objects").unwrap().children.iter().filter(|n| n.name == class).count()
}

fn definitions_consistent(doc: &Document) {
    let defs = doc.node("Definitions").unwrap();
    let mut sum = 0;
    for t in defs.children.iter().filter(|n| n.name == "ObjectType") {
        let name = t.prop(0).unwrap().as_str().unwrap().into_owned();
        let n = t.child("Count").unwrap().prop(0).unwrap().as_i64().unwrap();
        if name.starts_with("Animation") || doc.node("FileId").is_some() && name != "GlobalSettings" {
            assert_eq!(n as usize, count(doc, &name), "{name}");
        }
        sum += n;
    }
    assert_eq!(defs.child("Count").unwrap().prop(0).unwrap().as_i64().unwrap(), sum);
}

#[test]
fn euler_orders_roundtrip() {
    let angles = [DVec3::new(30.0, -50.0, 120.0), DVec3::new(-170.0, 10.0, 5.0), DVec3::new(0.0, 89.0, -45.0)];
    for order in 0..6u8 {
        for a in angles {
            let q = fbx_rot(a, order);
            let back = fbx_rot(fbx_euler(q, order), order);
            assert!(q.dot(back).abs() > 1.0 - 1e-9, "order {order} {a}");
        }
    }
    // Curves stay continuous through a full turn about any axis and still give the
    // sampled rotations back.
    for order in 0..6u8 {
        for axis in [DVec3::X, DVec3::Y, DVec3::Z, DVec3::new(0.3, 1.0, -0.2).normalize()] {
            let qs: Vec<DQuat> = (0..80)
                .map(|i| DQuat::from_axis_angle(axis, i as f64 * 0.1) * DQuat::from_rotation_x(0.2))
                .collect();
            let c = euler_curves(&qs, order);
            for (i, q) in qs.iter().enumerate() {
                let e = DVec3::new(c[0][i] as f64, c[1][i] as f64, c[2][i] as f64);
                assert!(fbx_rot(e, order).dot(*q).abs() > 0.99999, "order {order} key {i}");
                // Oblique axes pass near gimbal lock, where Euler angles legitimately swing.
                if i > 0 && axis.abs().max_element() == 1.0 {
                    for ch in &c {
                        assert!((ch[i] - ch[i - 1]).abs() < 45.0, "order {order} axis {axis} key {i}");
                    }
                }
            }
        }
    }
    // Order 0 is X first, then Y, then Z in the parent frame.
    let q = fbx_rot(DVec3::new(90.0, 0.0, 90.0), 0);
    let v = q * DVec3::Y;
    assert!((v - DVec3::Z).length() < 1e-9, "{v}");
}

#[test]
fn bones_only_writes_a_readable_skeleton() {
    let dir = tempfile::tempdir().unwrap();
    let t = take(dir.path(), true);
    let (bytes, report) = to_bytes(&t, &FbxOptions::default()).unwrap();
    let doc = binary::parse(&bytes).unwrap();
    assert_eq!(doc.version, 7400);
    let top: Vec<&str> = doc.nodes.iter().map(|n| n.name.as_str()).collect();
    for name in ["FBXHeaderExtension", "FileId", "GlobalSettings", "Documents", "Definitions", "Objects", "Connections"] {
        assert!(top.contains(&name), "{name}");
    }

    let n = BODY.len() + 1;
    assert_eq!(report.bones, n);
    assert_eq!(report.frames, FRAMES);
    assert!(report.warnings.iter().any(|w| w.contains("얼굴")));
    assert_eq!(count(&doc, "Model"), n);
    assert_eq!(count(&doc, "NodeAttribute"), n);
    assert_eq!(count(&doc, "AnimationStack"), 1);
    assert_eq!(count(&doc, "AnimationLayer"), 1);
    assert_eq!(count(&doc, "AnimationCurveNode"), n * 2);
    assert_eq!(count(&doc, "AnimationCurve"), n * 6);
    assert_eq!(doc.node("Connections").unwrap().children.len(), 2 * n + 2 + 2 * n * 5);
    definitions_consistent(&doc);

    for c in doc.node("Objects").unwrap().children.iter().filter(|c| c.name == "AnimationCurve") {
        let Some(Prop::Array(kt)) = c.child("KeyTime").unwrap().prop(0) else { panic!() };
        let Some(Prop::Array(kv)) = c.child("KeyValueFloat").unwrap().prop(0) else { panic!() };
        let kt = kt.to_i64().unwrap();
        assert_eq!(kt.len(), FRAMES);
        assert_eq!(kv.to_f64().unwrap().len(), FRAMES);
        assert_eq!(kt[0], 0);
        assert!(kt.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(kt[30], (KTIME_PER_SEC).round() as i64);
    }

    // Hierarchy follows the humanoid parents of what was recorded.
    let sc = Scene::new(&doc);
    let parent = |name: &str| sc.model_parent(model_id(&doc, name)).and_then(|p| sc.get(p)).map(|o| o.name.clone());
    assert_eq!(parent("Hips"), None);
    assert_eq!(parent("LeftShoulder").as_deref(), Some("Chest"));
    assert_eq!(parent("Neck").as_deref(), Some("Chest"));
    assert_eq!(parent("LeftIndexProximal").as_deref(), Some("LeftLowerArm"));

    // Offsets: cm, Z flipped, taken from the first frame that has the body.
    let chest = sc.get(model_id(&doc, "Chest")).unwrap().node;
    assert!((scene::vec3(chest, "Lcl Translation", DVec3::ZERO) - DVec3::new(0.0, 15.0, 1.0)).length() < 1e-4);
    let tx = curve(&doc, model_id(&doc, "Chest"), "Lcl Translation", "Z");
    assert!((tx[0] - 1.0).abs() < 1e-4);

    // Rotations: Unity Y turn by a -> right-handed Y turn by -a.
    let spine_y = curve(&doc, model_id(&doc, "Spine"), "Lcl Rotation", "Y");
    for (k, v) in spine_y.iter().enumerate() {
        let expect = -(k.max(1) as f64 * 0.1).to_degrees();
        assert!((v - expect).abs() < 1e-3, "key {k}: {v} vs {expect}");
    }
    // Head spins past 360 degrees without jumps.
    let head_z = curve(&doc, model_id(&doc, "Head"), "Lcl Rotation", "Z");
    assert!(head_z.windows(2).all(|w| (w[1] - w[0]).abs() < 30.0));
    assert!((head_z[30] - (30.0f64 * 0.25).to_degrees()).abs() < 1e-2);
    // Multi-axis rotation reproduces the recorded one under Euler XYZ.
    let arm = model_id(&doc, "LeftUpperArm");
    let e = DVec3::new(curve(&doc, arm, "Lcl Rotation", "X")[7], curve(&doc, arm, "Lcl Rotation", "Y")[7], curve(&doc, arm, "Lcl Rotation", "Z")[7]);
    assert!(fbx_rot(e, 0).dot(rh(rot("LeftUpperArm", 7))).abs() > 0.99999);
}

#[test]
fn resampling_uses_the_requested_rate() {
    let dir = tempfile::tempdir().unwrap();
    let t = take(dir.path(), true);
    let (bytes, report) = to_bytes(&t, &FbxOptions { fps: Some(60.0), character: None }).unwrap();
    // Body starts at frame 1 (33.3 ms) but the clip spans the whole take.
    assert_eq!(report.frames, 61);
    let doc = binary::parse(&bytes).unwrap();
    let spine_y = curve(&doc, model_id(&doc, "Spine"), "Lcl Rotation", "Y");
    // Halfway between frames 10 and 11.
    assert!((spine_y[21] + (10.5f64 * 0.1).to_degrees()).abs() < 1e-3, "{}", spine_y[21]);
    let gs = doc.node("GlobalSettings").unwrap();
    assert_eq!(scene::number(gs, "CustomFrameRate"), Some(60.0));
}

#[test]
fn face_only_take_needs_a_character() {
    let dir = tempfile::tempdir().unwrap();
    let header = OrvHeader {
        version: 1,
        fps: 30.0,
        tracks: TrackInfo { blendshape_names: vec!["jawOpen".into()], ..Default::default() },
        total_frames: 0,
        duration_ms: 0.0,
        performer_id: 0,
        performer_name: None,
        recorded_at: String::new(),
        meta: None,
        frame_index_offset: None,
        data_end_offset: None,
    };
    let mut w = OrvWriter::create(&dir.path().join("f.orv"), header).unwrap();
    w.push(0.0, TRACK_FACE, &[], &[0.5], &[], &[]).unwrap();
    let t = OrvTake::load(&w.finalize().unwrap()).unwrap();
    assert!(matches!(to_bytes(&t, &FbxOptions::default()), Err(FbxError::Data(_))));
}

// Character fixture

/// File axes = recorded axes permuted (x, y, z) -> (z, x, y), metres in a cm scene.
fn file_basis() -> DMat3 {
    DMat3::from_cols(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 0.0, 1.0), DVec3::new(1.0, 0.0, 0.0))
}

const FILE_SCALE: f64 = 0.01;

const NAMES: [(&str, &str); 11] = [
    ("Hips", "Hips"),
    ("Spine", "Spine"),
    ("Chest", "Chest"),
    ("Neck", "Neck"),
    ("Head", "Head"),
    ("LeftShoulder", "Shoulder.L"),
    ("LeftUpperArm", "Upper_arm.L"),
    ("LeftLowerArm", "Lower_arm.L"),
    ("LeftUpperLeg", "Upper_leg.L"),
    ("LeftLowerLeg", "Lower_leg.L"),
    ("LeftIndexProximal", "Index Proximal.L"),
];

fn p(name: &str, ty: &str, values: Vec<Prop>) -> Node {
    super::generate::p(name, ty, "", "A", values)
}

fn v3(v: DVec3) -> Vec<Prop> {
    vec![Prop::F64(v.x), Prop::F64(v.y), Prop::F64(v.z)]
}

fn model(id: i64, name: &str, kind: &str, props: Vec<Node>) -> Node {
    Node::block(
        "Model",
        vec![Prop::I64(id), Prop::object_name(name, "Model"), Prop::str(kind)],
        vec![Node::new("Version", vec![Prop::I32(232)]), Node::block("Properties70", vec![], props)],
    )
}

fn obj(class: &str, id: i64, name: &str, sub: &str, kind: &str, children: Vec<Node>) -> Node {
    Node::block(class, vec![Prop::I64(id), Prop::object_name(name, sub), Prop::str(kind)], children)
}

fn c(from: i64, to: i64) -> Node {
    super::generate::oo(from, to)
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Good,
    WrongOffsets,
    NoHead,
    NeckOnSpine,
}

/// A character rig matching the take (unless `variant` breaks it), with a face mesh,
/// stale animation and a Takes section.
fn character(variant: Variant) -> Document {
    let id = |h: &str| 100 + NAMES.iter().position(|(n, _)| *n == h).unwrap() as i64;
    let recorded = |h: &str| {
        let o = if h == FINGER.0 { FINGER.1 } else { BODY.iter().find(|(n, _)| *n == h).unwrap().1 };
        DVec3::new(o[0] as f64, o[1] as f64, -o[2] as f64) * 100.0
    };
    let parent = |h: &str| -> i64 {
        match h {
            "Hips" => 10,
            "Spine" | "LeftUpperLeg" => id("Hips"),
            "Chest" => id("Spine"),
            "Neck" if variant == Variant::NeckOnSpine => id("Spine"),
            "Neck" | "LeftShoulder" => id("Chest"),
            "Head" => id("Neck"),
            "LeftUpperArm" => id("LeftShoulder"),
            "LeftLowerArm" => id("LeftUpperArm"),
            "LeftLowerLeg" => id("LeftUpperLeg"),
            _ => id("LeftLowerArm"),
        }
    };
    let mut objects = vec![model(10, "Armature", "Null", vec![])];
    let mut conns = vec![c(10, 0)];
    for (h, name) in NAMES {
        if variant == Variant::NoHead && h == "Head" {
            continue;
        }
        let mut t = file_basis() * recorded(h) * FILE_SCALE;
        if h == "Hips" {
            t = DVec3::new(0.0, 0.9, 0.0);
        }
        if variant == Variant::WrongOffsets && (h == "Chest" || h == "LeftLowerLeg") {
            t *= 3.0;
        }
        let mut props = vec![p("Lcl Translation", "Lcl Translation", v3(t))];
        if h == "Hips" {
            props.push(p("PreRotation", "Vector3D", v3(DVec3::new(-90.0, 0.0, 0.0))));
        }
        if h == "Spine" {
            props.push(super::generate::p("RotationOrder", "enum", "", "", vec![Prop::I32(4)]));
        }
        objects.push(model(id(h), name, "LimbNode", props));
        conns.push(c(id(h), parent(h)));
    }
    objects.push(model(60, "Upper_arm_twist.L", "LimbNode", vec![]));
    conns.push(c(60, id("LeftUpperArm")));

    // Face mesh with two shapes.
    let verts: Vec<f64> = (0..900).map(|i| (i as f64 * 0.37).sin()).collect();
    objects.push(model(70, "Body", "Mesh", vec![]));
    objects.push(obj(
        "Geometry",
        71,
        "Body",
        "Geometry",
        "Mesh",
        vec![Node::new("Vertices", vec![Prop::Array(Array::from_f64(&verts))])],
    ));
    objects.push(obj("Deformer", 72, "Face", "Deformer", "BlendShape", vec![]));
    for (k, (name, shape)) in [("jawOpen", 75), ("eyeBlink_L", 76)].into_iter().enumerate() {
        let ch = 73 + k as i64;
        objects.push(obj(
            "Deformer",
            ch,
            name,
            "SubDeformer",
            "BlendShapeChannel",
            vec![Node::new("FullWeights", vec![Prop::Array(Array::from_f64(&[100.0]))])],
        ));
        objects.push(obj("Geometry", shape, name, "Geometry", "Shape", vec![]));
        conns.push(c(ch, 72));
        conns.push(c(shape, ch));
    }
    conns.extend([c(70, 0), c(71, 70), c(72, 71)]);

    // Stale animation that must disappear.
    objects.push(obj("AnimationStack", 900, "Old", "AnimStack", "", vec![]));
    objects.push(obj("AnimationCurveNode", 901, "R", "AnimCurveNode", "", vec![]));
    conns.push(c(900, 0));
    conns.push(Node::new("C", vec![Prop::str("OP"), Prop::I64(901), Prop::I64(id("Hips")), Prop::str("Lcl Rotation")]));

    let template = Node::block("PropertyTemplate", vec![Prop::str("FbxAnimStack")], vec![]);
    Document {
        version: 7500,
        footer_id: [7; 16],
        nodes: vec![
            Node::block(
                "GlobalSettings",
                vec![],
                vec![Node::block(
                    "Properties70",
                    vec![],
                    vec![
                        super::generate::p("UnitScaleFactor", "double", "Number", "", vec![Prop::F64(1.0)]),
                        super::generate::p("TimeMode", "enum", "", "", vec![Prop::I32(6)]),
                        super::generate::p("CustomFrameRate", "double", "Number", "", vec![Prop::F64(24.0)]),
                    ],
                )],
            ),
            Node::block(
                "Definitions",
                vec![],
                vec![
                    Node::new("Count", vec![Prop::I32(3)]),
                    Node::block("ObjectType", vec![Prop::str("Model")], vec![Node::new("Count", vec![Prop::I32(1)])]),
                    Node::block(
                        "ObjectType",
                        vec![Prop::str("AnimationStack")],
                        vec![Node::new("Count", vec![Prop::I32(1)]), template],
                    ),
                    Node::block("ObjectType", vec![Prop::str("AnimationCurveNode")], vec![Node::new("Count", vec![Prop::I32(1)])]),
                ],
            ),
            Node::block("Objects", vec![], objects),
            Node::block("Connections", vec![], conns),
            Node::block("Takes", vec![], vec![Node::new("Current", vec![Prop::str("Old")])]),
        ],
    }
}

fn apply(dir: &Path, variant: Variant) -> Result<(Document, Document, FbxReport), FbxError> {
    let t = take(dir, true);
    let src = character(variant);
    let path = dir.join("character.fbx");
    std::fs::write(&path, binary::write(&src).unwrap()).unwrap();
    let opts = FbxOptions { fps: None, character: Some(path) };
    let (bytes, report) = to_bytes(&t, &opts)?;
    Ok((src, binary::parse(&bytes).unwrap(), report))
}

#[test]
fn character_mode_writes_onto_the_rig() {
    let dir = tempfile::tempdir().unwrap();
    let (src, out, report) = apply(dir.path(), Variant::Good).unwrap();
    assert_eq!(out.version, 7500);
    assert_eq!(out.footer_id, [7; 16]);
    assert!(out.node("Takes").is_none());
    assert_eq!(report.bones, NAMES.len());
    assert_eq!(report.face_channels, 2);
    assert!(report.warnings.iter().any(|w| w.contains("넣지 않았어요")), "{:?}", report.warnings);

    // The mesh is carried over byte for byte; old animation is gone.
    let verts = |d: &Document| {
        d.node("Objects").unwrap().children.iter().find(|n| n.name == "Geometry").unwrap().child("Vertices").unwrap().clone()
    };
    assert_eq!(verts(&src), verts(&out));
    let sc = Scene::new(&out);
    assert!(sc.get(900).is_none() && sc.get(901).is_none());
    assert!(sc.conns.iter().all(|c| c.from != 900 && c.from != 901));
    assert_eq!(count(&out, "AnimationStack"), 1);
    assert_eq!(count(&out, "AnimationCurveNode"), NAMES.len() * 2 + 2);
    assert_eq!(count(&out, "AnimationCurve"), NAMES.len() * 6 + 2);
    definitions_consistent(&out);
    let defs = out.node("Definitions").unwrap();
    let stack_type = defs.children.iter().find(|n| n.prop(0).and_then(Prop::as_str).as_deref() == Some("AnimationStack")).unwrap();
    assert!(stack_type.child("PropertyTemplate").is_some());
    let gs = out.node("GlobalSettings").unwrap();
    assert_eq!(scene::number(gs, "CustomFrameRate"), Some(30.0));
    assert_eq!(scene::number(gs, "TimeMode"), Some(14.0));
    assert_eq!(scene::number(gs, "UnitScaleFactor"), Some(1.0));

    let basis = DQuat::from_mat3(&file_basis());
    let to_file = |q: DQuat| basis * q * basis.inverse();
    let euler = |name: &str, k: usize| {
        let id = model_id(&out, name);
        DVec3::new(curve(&out, id, "Lcl Rotation", "X")[k], curve(&out, id, "Lcl Rotation", "Y")[k], curve(&out, id, "Lcl Rotation", "Z")[k])
    };
    for k in [0, 5, 30] {
        let f = k.max(1);
        // Spine uses RotationOrder 4.
        let spine = fbx_rot(euler("Spine", k), 4);
        assert!(spine.dot(to_file(rh(rot("Spine", f)))).abs() > 0.99999, "spine {k}");
        // Hips carries a PreRotation: Pre * Lcl == recorded.
        let pre = fbx_rot(DVec3::new(-90.0, 0.0, 0.0), 0);
        let hips = pre * fbx_rot(euler("Hips", k), 0);
        assert!(hips.dot(to_file(rh(rot("Hips", f)))).abs() > 0.99999, "hips {k}");
        let arm = fbx_rot(euler("Upper_arm.L", k), 0);
        assert!(arm.dot(to_file(rh(rot("LeftUpperArm", f)))).abs() > 0.99999, "arm {k}");
    }

    // Children keep the rest offset; Hips moves in real distance.
    let chest = model_id(&out, "Chest");
    let rest = scene::vec3(Scene::new(&out).get(chest).unwrap().node, "Lcl Translation", DVec3::ZERO);
    assert!((curve(&out, chest, "Lcl Translation", "X")[10] - rest.x).abs() < 1e-5);
    let hips = model_id(&out, "Hips");
    let o = BODY[0].1;
    let expect = file_basis() * DVec3::new(o[0] as f64 + 0.2, o[1] as f64, -o[2] as f64) * 100.0;
    let hx = curve(&out, hips, "Lcl Translation", "X")[20];
    let hy = curve(&out, hips, "Lcl Translation", "Y")[20];
    let hz = curve(&out, hips, "Lcl Translation", "Z")[20];
    assert!((DVec3::new(hx, hy, hz) - expect).length() < 1e-3, "{hx} {hy} {hz} vs {expect}");

    // Expressions: percent values on the matching channels.
    let jaw_curve = curve(&out, 73, "DeformPercent", "DeformPercent");
    assert!((jaw_curve[12] - jaw(12) as f64 * 100.0).abs() < 1e-4);
    let blink = curve(&out, 74, "DeformPercent", "DeformPercent");
    assert!(blink.iter().all(|v| (v - 50.0).abs() < 1e-4));
}

fn codes(r: Result<(Document, Document, FbxReport), FbxError>) -> Vec<&'static str> {
    match r {
        Err(FbxError::Mismatch(issues)) => issues.iter().map(|i| i.code).collect(),
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("should not fit"),
    }
}

#[test]
fn character_mode_rejects_a_different_rig() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(codes(apply(dir.path(), Variant::WrongOffsets)), ["RIG_OFFSETS_MISMATCH"]);
    assert_eq!(codes(apply(dir.path(), Variant::NoHead)), ["BONE_MISSING"]);
    assert_eq!(codes(apply(dir.path(), Variant::NeckOnSpine)), ["PARENT_MISMATCH"]);
    let msg = apply(dir.path(), Variant::NoHead).err().unwrap().to_string();
    assert!(msg.starts_with("캐릭터 FBX가 녹화와 맞지 않아요"), "{msg}");
}

#[test]
fn refuses_to_overwrite_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let t = take(dir.path(), false);
    drop(t);
    let src = dir.path().join("take.orv");
    assert!(export_file(&src, &FbxOptions::default(), &src).is_err());
    let out = dir.path().join("take.fbx");
    let report = export_file(&src, &FbxOptions::default(), &out).unwrap();
    assert_eq!(report.frames, FRAMES - 1);
    assert!(binary::parse(&std::fs::read(&out).unwrap()).is_ok());
}

/// Manual check on a real file: `ORVIT_FBX=<file> cargo test -p orvit-core real_file -- --ignored`.
#[test]
#[ignore]
fn real_file_roundtrips() {
    let path = std::env::var("ORVIT_FBX").expect("ORVIT_FBX");
    let bytes = std::fs::read(&path).unwrap();
    let doc = binary::parse(&bytes).unwrap();
    let again = binary::write(&doc).unwrap();
    assert_eq!(binary::parse(&again).unwrap(), doc);
    // Everything before the footer is byte-identical.
    let body = again.len() - 160;
    assert_eq!(&again[..body.min(bytes.len())], &bytes[..body.min(bytes.len())]);
}
