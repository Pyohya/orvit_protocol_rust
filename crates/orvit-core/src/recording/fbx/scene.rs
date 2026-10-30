//! Lookup over a parsed FBX: objects by id, connections, Properties70 values.

use std::collections::HashMap;

use glam::DVec3;

use super::binary::{Document, Node, Prop};

pub(super) struct Object<'a> {
    pub id: i64,
    /// Node name: `Model`, `Deformer`, `Geometry`...
    pub class: &'a str,
    pub name: String,
    /// Third property: `LimbNode`, `Mesh`, `BlendShapeChannel`...
    pub kind: String,
    pub node: &'a Node,
}

pub(super) struct Conn {
    pub from: i64,
    pub to: i64,
    /// Target property for `OP` connections.
    pub prop: Option<String>,
}

pub(super) struct Scene<'a> {
    pub objects: HashMap<i64, Object<'a>>,
    pub conns: Vec<Conn>,
    pub global: Option<&'a Node>,
}

impl<'a> Scene<'a> {
    pub fn new(doc: &'a Document) -> Self {
        let mut objects = HashMap::new();
        if let Some(list) = doc.node("Objects") {
            for n in &list.children {
                let Some(id) = n.prop(0).and_then(Prop::as_i64) else { continue };
                let name = n.prop(1).and_then(Prop::as_bytes).map(object_name).unwrap_or_default();
                let kind = n.prop(2).and_then(Prop::as_str).map(|s| s.into_owned()).unwrap_or_default();
                objects.insert(id, Object { id, class: &n.name, name, kind, node: n });
            }
        }
        let conns = doc
            .node("Connections")
            .map(|c| {
                c.children
                    .iter()
                    .filter(|n| n.name == "C")
                    .filter_map(|n| {
                        Some(Conn {
                            from: n.prop(1)?.as_i64()?,
                            to: n.prop(2)?.as_i64()?,
                            prop: n.prop(3).and_then(Prop::as_str).map(|s| s.into_owned()).filter(|s| !s.is_empty()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Scene { objects, conns, global: doc.node("GlobalSettings") }
    }

    pub fn get(&self, id: i64) -> Option<&Object<'a>> {
        self.objects.get(&id)
    }

    pub fn is(&self, id: i64, class: &str, kind: &str) -> bool {
        self.get(id).is_some_and(|o| o.class == class && o.kind == kind)
    }

    /// Objects `id` is attached to by plain (`OO`) connections.
    pub fn parents(&self, id: i64) -> impl Iterator<Item = i64> + '_ {
        self.conns.iter().filter(move |c| c.from == id && c.prop.is_none()).map(|c| c.to)
    }

    /// Objects attached to `id` by plain connections.
    pub fn sources(&self, id: i64) -> impl Iterator<Item = i64> + '_ {
        self.conns.iter().filter(move |c| c.to == id && c.prop.is_none()).map(|c| c.from)
    }

    pub fn model_parent(&self, id: i64) -> Option<i64> {
        self.parents(id).find(|p| self.get(*p).is_some_and(|o| o.class == "Model"))
    }

    pub fn models(&self, kind: &'a str) -> impl Iterator<Item = &Object<'a>> + '_ {
        self.objects.values().filter(move |o| o.class == "Model" && o.kind == kind)
    }

    pub fn depth(&self, id: i64) -> usize {
        let mut d = 0;
        let mut cur = id;
        while let Some(p) = self.model_parent(cur) {
            d += 1;
            cur = p;
            if d > 1000 {
                break;
            }
        }
        d
    }

    pub fn global_number(&self, name: &str) -> Option<f64> {
        self.global.and_then(|g| number(g, name))
    }
}

/// `Hips\0\x01Model` -> `Hips`. Files converted from ASCII may use `Model::Hips`.
pub(super) fn object_name(raw: &[u8]) -> String {
    let (base, binary) = match raw.windows(2).position(|w| w == b"\0\x01") {
        Some(i) => (&raw[..i], true),
        None => (raw, false),
    };
    let base = base.split(|&b| b == 0).next().unwrap_or(base);
    let s = String::from_utf8_lossy(base);
    match s.find("::") {
        Some(i) if !binary => s[i + 2..].to_string(),
        _ => s.into_owned(),
    }
}

/// Values of a `P` entry (after name, type, label and flags).
pub(super) fn property<'n>(node: &'n Node, name: &str) -> Option<&'n [Prop]> {
    node.child("Properties70")?
        .children
        .iter()
        .find(|p| p.name == "P" && p.prop(0).and_then(Prop::as_bytes) == Some(name.as_bytes()))
        .map(|p| p.props.get(4..).unwrap_or(&[]))
}

pub(super) fn number(node: &Node, name: &str) -> Option<f64> {
    property(node, name)?.first()?.as_f64()
}

pub(super) fn vec3(node: &Node, name: &str, default: DVec3) -> DVec3 {
    match property(node, name) {
        Some([x, y, z, ..]) => match (x.as_f64(), y.as_f64(), z.as_f64()) {
            (Some(x), Some(y), Some(z)) => DVec3::new(x, y, z),
            _ => default,
        },
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_names() {
        assert_eq!(object_name(b"Hips\0\x01Model"), "Hips");
        assert_eq!(object_name(b"Model::Hips"), "Hips");
        assert_eq!(object_name(b"\0\x01AnimCurve"), "");
        assert_eq!(object_name(b"mixamorig:Hips\0\x01Model"), "mixamorig:Hips");
    }
}
