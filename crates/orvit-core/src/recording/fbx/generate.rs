//! Node builders for generated FBX content: the bones-only document and the animation
//! objects shared with the character mode. Property types match what the old exporter's
//! ASCII-to-binary encoder produced (ids `L`, enums and ints `I`, doubles `D`).

use super::binary::{Array, CREATION_TIME, Document, FILE_ID, FOOTER_ID, Node, Prop};
use super::{Clip, Joint, Keys, euler_curves};

pub(super) struct Ids(i64);

impl Ids {
    pub fn after(max: i64) -> Self {
        Ids(max.max(1_000_000_000))
    }

    pub fn next(&mut self) -> i64 {
        self.0 += 1;
        self.0
    }
}

/// One animated property: a curve node on `target` with a curve per channel.
pub(super) struct CurveSet {
    pub target: i64,
    /// `Lcl Rotation`, `Lcl Translation` or `DeformPercent`.
    pub property: &'static str,
    /// Curve node name: `R`, `T`, `DeformPercent`.
    pub node_name: &'static str,
    pub channels: Vec<(&'static str, Vec<f32>)>,
}

pub(super) struct Anim {
    pub objects: Vec<Node>,
    pub connections: Vec<Node>,
    pub curve_nodes: usize,
    pub curves: usize,
}

pub(super) fn p(name: &str, ty: &str, label: &str, flags: &str, values: Vec<Prop>) -> Node {
    let mut props = vec![Prop::str(name), Prop::str(ty), Prop::str(label), Prop::str(flags)];
    props.extend(values);
    Node::new("P", props)
}

fn f3(x: f64, y: f64, z: f64) -> Vec<Prop> {
    vec![Prop::F64(x), Prop::F64(y), Prop::F64(z)]
}

fn p70(entries: Vec<Node>) -> Node {
    Node::block("Properties70", vec![], entries)
}

fn int(name: &str, v: i32) -> Node {
    Node::new(name, vec![Prop::I32(v)])
}

pub(super) fn oo(from: i64, to: i64) -> Node {
    Node::new("C", vec![Prop::str("OO"), Prop::I64(from), Prop::I64(to)])
}

fn op(from: i64, to: i64, prop: &str) -> Node {
    Node::new("C", vec![Prop::str("OP"), Prop::I64(from), Prop::I64(to), Prop::str(prop)])
}

pub(super) fn object_type(name: &str, count: usize) -> Node {
    Node::block("ObjectType", vec![Prop::str(name)], vec![int("Count", count as i32)])
}

/// GlobalSettings entries the animation owns; replaced on a character file.
pub(super) fn timing(fps: f64, stop: i64) -> Vec<Node> {
    vec![
        p("TimeMode", "enum", "", "", vec![Prop::I32(14)]),
        p("TimeProtocol", "enum", "", "", vec![Prop::I32(2)]),
        p("CustomFrameRate", "double", "Number", "", vec![Prop::F64(fps)]),
        p("TimeSpanStart", "KTime", "Time", "", vec![Prop::I64(0)]),
        p("TimeSpanStop", "KTime", "Time", "", vec![Prop::I64(stop)]),
    ]
}

/// AnimationStack "Take 001", one layer, and the curves of `sets` in order.
pub(super) fn animation(ktime: &[i64], sets: &[CurveSet], ids: &mut Ids) -> Anim {
    let stack = ids.next();
    let layer = ids.next();
    let stop = ktime.last().copied().unwrap_or(0);
    let times = Array::from_i64(ktime);
    let n = ktime.len() as i32;
    let mut objects = vec![
        Node::block(
            "AnimationStack",
            vec![Prop::I64(stack), Prop::object_name("Take 001", "AnimStack"), Prop::str("")],
            vec![p70(vec![
                p("LocalStart", "KTime", "Time", "", vec![Prop::I64(0)]),
                p("LocalStop", "KTime", "Time", "", vec![Prop::I64(stop)]),
                p("ReferenceStart", "KTime", "Time", "", vec![Prop::I64(0)]),
                p("ReferenceStop", "KTime", "Time", "", vec![Prop::I64(stop)]),
            ])],
        ),
        Node::block("AnimationLayer", vec![Prop::I64(layer), Prop::object_name("BaseLayer", "AnimLayer"), Prop::str("")], vec![]),
    ];
    let mut connections = vec![oo(stack, 0), oo(layer, stack)];
    let mut curves = 0;
    for set in sets {
        let node = ids.next();
        // The old exporter wrote 0 for R/T defaults and the first value for expressions.
        let defaults: Vec<Node> = set
            .channels
            .iter()
            .map(|(ch, v)| {
                let d = if set.property == "DeformPercent" { v.first().copied().unwrap_or(0.0) as f64 } else { 0.0 };
                p(&format!("d|{ch}"), "Number", "", "A", vec![Prop::F64(d)])
            })
            .collect();
        objects.push(Node::block(
            "AnimationCurveNode",
            vec![Prop::I64(node), Prop::object_name(set.node_name, "AnimCurveNode"), Prop::str("")],
            vec![p70(defaults)],
        ));
        connections.push(op(node, set.target, set.property));
        connections.push(oo(node, layer));
        for (ch, values) in &set.channels {
            let id = ids.next();
            curves += 1;
            objects.push(Node::block(
                "AnimationCurve",
                vec![Prop::I64(id), Prop::object_name("", "AnimCurve"), Prop::str("")],
                vec![
                    Node::new("Default", vec![Prop::F64(0.0)]),
                    int("KeyVer", 4008),
                    Node::new("KeyTime", vec![Prop::Array(times.clone())]),
                    Node::new("KeyValueFloat", vec![Prop::Array(Array::from_f32(values))]),
                    // 4 = eInterpolationLinear. Every key is a sample, so no tangents.
                    Node::new("KeyAttrFlags", vec![Prop::Array(Array::from_i32(&[4]))]),
                    Node::new("KeyAttrDataFloat", vec![Prop::Array(Array::from_f32(&[0.0; 4]))]),
                    Node::new("KeyAttrRefCount", vec![Prop::Array(Array::from_i32(&[n]))]),
                ],
            ));
            connections.push(op(id, node, &format!("d|{ch}")));
        }
    }
    Anim { objects, connections, curve_nodes: sets.len(), curves }
}

/// `(year, month, day, hour, minute, second)` in UTC.
fn now() -> [i32; 6] {
    let s = crate::recording::session::iso_now();
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse().ok()).unwrap_or(0);
    [n(0, 4), n(5, 7), n(8, 10), n(11, 13), n(14, 16), n(17, 19)]
}

/// Bones-only FBX 7.4 document.
pub(super) fn skeleton_document(joints: &[Joint], clip: &Clip, keys: &Keys) -> Document {
    let mut ids = Ids::after(0);
    let model_ids: Vec<i64> = joints.iter().map(|_| ids.next()).collect();
    let attr_ids: Vec<i64> = joints.iter().map(|_| ids.next()).collect();
    let rot: Vec<[Vec<f32>; 3]> = clip.rot.iter().map(|r| euler_curves(r, 0)).collect();

    let mut sets = Vec::with_capacity(joints.len() * 2);
    for (j, r) in rot.iter().enumerate() {
        sets.push(CurveSet {
            target: model_ids[j],
            property: "Lcl Rotation",
            node_name: "R",
            channels: vec![("X", r[0].clone()), ("Y", r[1].clone()), ("Z", r[2].clone())],
        });
    }
    // Every joint keeps its translation curve: recorded bone lengths and snap offsets.
    for (j, pos) in clip.pos.iter().enumerate() {
        let axis = |k: usize| pos.iter().map(|v| v[k] as f32).collect::<Vec<_>>();
        sets.push(CurveSet {
            target: model_ids[j],
            property: "Lcl Translation",
            node_name: "T",
            channels: vec![("X", axis(0)), ("Y", axis(1)), ("Z", axis(2))],
        });
    }
    let anim = animation(&keys.ktime, &sets, &mut ids);
    let doc_id = ids.next();
    let stop = keys.ktime.last().copied().unwrap_or(0);
    let t = now();

    let mut objects = Vec::with_capacity(joints.len() * 2 + anim.objects.len());
    for &id in &attr_ids {
        objects.push(Node::block(
            "NodeAttribute",
            vec![Prop::I64(id), Prop::object_name("", "NodeAttribute"), Prop::str("LimbNode")],
            vec![
                p70(vec![p("Size", "double", "Number", "", vec![Prop::F64(1.0)])]),
                Node::new("TypeFlags", vec![Prop::str("Skeleton")]),
            ],
        ));
    }
    for (j, joint) in joints.iter().enumerate() {
        let o = clip.pos[j][0];
        let r = &rot[j];
        objects.push(Node::block(
            "Model",
            vec![Prop::I64(model_ids[j]), Prop::object_name(&joint.name, "Model"), Prop::str("LimbNode")],
            vec![
                int("Version", 232),
                p70(vec![
                    p("RotationActive", "bool", "", "", vec![Prop::I32(1)]),
                    p("RotationOrder", "enum", "", "", vec![Prop::I32(0)]),
                    p("InheritType", "enum", "", "", vec![Prop::I32(1)]),
                    p("ScalingMax", "Vector3D", "Vector", "", f3(0.0, 0.0, 0.0)),
                    p("DefaultAttributeIndex", "int", "Integer", "", vec![Prop::I32(0)]),
                    p("Lcl Translation", "Lcl Translation", "", "A", f3(o.x, o.y, o.z)),
                    p("Lcl Rotation", "Lcl Rotation", "", "A", f3(r[0][0] as f64, r[1][0] as f64, r[2][0] as f64)),
                    p("Lcl Scaling", "Lcl Scaling", "", "A", f3(1.0, 1.0, 1.0)),
                ]),
                Node::new("Shading", vec![Prop::Bool(1)]),
                Node::new("Culling", vec![Prop::str("CullingOff")]),
            ],
        ));
    }
    let mut connections = Vec::new();
    for j in 0..joints.len() {
        connections.push(oo(attr_ids[j], model_ids[j]));
    }
    for (j, joint) in joints.iter().enumerate() {
        connections.push(oo(model_ids[j], joint.parent.map(|p| model_ids[p]).unwrap_or(0)));
    }
    let n = joints.len();
    let total = 3 + n * 2 + anim.curve_nodes + anim.curves;
    objects.extend(anim.objects);
    connections.extend(anim.connections);

    let mut global = vec![
        p("UpAxis", "int", "Integer", "", vec![Prop::I32(1)]),
        p("UpAxisSign", "int", "Integer", "", vec![Prop::I32(1)]),
        // Right-handed Y-up (Maya's). The old exporter wrote front sign -1, which
        // declares a left-handed system and made Blender skip its axis conversion.
        p("FrontAxis", "int", "Integer", "", vec![Prop::I32(2)]),
        p("FrontAxisSign", "int", "Integer", "", vec![Prop::I32(1)]),
        p("CoordAxis", "int", "Integer", "", vec![Prop::I32(0)]),
        p("CoordAxisSign", "int", "Integer", "", vec![Prop::I32(1)]),
        p("OriginalUpAxis", "int", "Integer", "", vec![Prop::I32(1)]),
        p("OriginalUpAxisSign", "int", "Integer", "", vec![Prop::I32(1)]),
        p("UnitScaleFactor", "double", "Number", "", vec![Prop::F64(1.0)]),
        p("OriginalUnitScaleFactor", "double", "Number", "", vec![Prop::F64(1.0)]),
    ];
    global.extend(timing(keys.fps, stop));

    Document {
        version: 7400,
        footer_id: FOOTER_ID,
        nodes: vec![
            Node::block(
                "FBXHeaderExtension",
                vec![],
                vec![
                    int("FBXHeaderVersion", 1003),
                    int("FBXVersion", 7400),
                    Node::block(
                        "CreationTimeStamp",
                        vec![],
                        vec![
                            int("Version", 1000),
                            int("Year", t[0]),
                            int("Month", t[1]),
                            int("Day", t[2]),
                            int("Hour", t[3]),
                            int("Minute", t[4]),
                            int("Second", t[5]),
                            int("Millisecond", 0),
                        ],
                    ),
                    Node::new("Creator", vec![Prop::str("Orvit Protocol")]),
                ],
            ),
            Node::new("FileId", vec![Prop::Raw(FILE_ID.to_vec())]),
            Node::new("CreationTime", vec![Prop::str(CREATION_TIME)]),
            Node::new("Creator", vec![Prop::str("Orvit Protocol")]),
            Node::block("GlobalSettings", vec![], vec![int("Version", 1000), p70(global)]),
            Node::block(
                "Documents",
                vec![],
                vec![
                    int("Count", 1),
                    Node::block(
                        "Document",
                        vec![Prop::I64(doc_id), Prop::str(""), Prop::str("Scene")],
                        vec![
                            p70(vec![
                                p("SourceObject", "object", "", "", vec![]),
                                p("ActiveAnimStackName", "KString", "", "", vec![Prop::str("Take 001")]),
                            ]),
                            Node::new("RootNode", vec![Prop::I64(0)]),
                        ],
                    ),
                ],
            ),
            Node::block(
                "Definitions",
                vec![],
                vec![
                    int("Version", 100),
                    int("Count", total as i32),
                    object_type("GlobalSettings", 1),
                    object_type("Model", n),
                    object_type("NodeAttribute", n),
                    object_type("AnimationStack", 1),
                    object_type("AnimationLayer", 1),
                    object_type("AnimationCurveNode", anim.curve_nodes),
                    object_type("AnimationCurve", anim.curves),
                ],
            ),
            Node::block("Objects", vec![], objects),
            Node::block("Connections", vec![], connections),
        ],
    }
}
