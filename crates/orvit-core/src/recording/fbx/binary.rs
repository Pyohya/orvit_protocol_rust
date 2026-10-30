//! Binary FBX node tree, read and written losslessly.
//!
//! Array properties keep their (possibly compressed) bytes, so a character's meshes,
//! skin weights and embedded media come back out unchanged. Reads and writes 7.4 (32-bit
//! record headers) and 7.5+ (64-bit).

use std::borrow::Cow;
use std::io::{Read, Write};

const MAGIC: &[u8; 23] = b"Kaydara FBX Binary  \0\x1a\0";
const FOOTER_MAGIC: [u8; 16] =
    [0xf8, 0x5a, 0x8c, 0x6a, 0xde, 0xf5, 0xd9, 0x7e, 0xec, 0xe9, 0x0c, 0xe3, 0x75, 0x8f, 0x29, 0x0b];
const MAX_DEPTH: usize = 64;

/// Footer id that matches [`FILE_ID`] and [`CREATION_TIME`]; the FBX SDK checks the three
/// together. Same constants as Blender's exporter.
pub const FOOTER_ID: [u8; 16] =
    [0xfa, 0xbc, 0xab, 0x09, 0xd0, 0xc8, 0xd4, 0x66, 0xb1, 0x76, 0xfb, 0x83, 0x1c, 0xf7, 0x26, 0x7e];
pub const FILE_ID: [u8; 16] =
    [0x28, 0xb3, 0x2a, 0xeb, 0xb6, 0x24, 0xcc, 0xc2, 0xbf, 0xc8, 0xb0, 0x2a, 0xa9, 0x2b, 0xfc, 0xf1];
pub const CREATION_TIME: &str = "1970-01-01 10:00:00:000";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FormatError(pub String);

fn bad(msg: impl Into<String>) -> FormatError {
    FormatError(msg.into())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Prop {
    /// `C`, kept as the raw byte (some writers store `'T'`/`'Y'`).
    Bool(u8),
    I16(i16),
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    /// `S`. Object names are `name\0\x01Class`, so this stays bytes.
    Str(Vec<u8>),
    Raw(Vec<u8>),
    Array(Array),
}

impl Prop {
    pub fn str(s: &str) -> Self {
        Prop::Str(s.as_bytes().to_vec())
    }

    /// `name\0\x01Class`, the binary form of an object name.
    pub fn object_name(name: &str, class: &str) -> Self {
        let mut b = name.as_bytes().to_vec();
        b.extend_from_slice(b"\0\x01");
        b.extend_from_slice(class.as_bytes());
        Prop::Str(b)
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Prop::I16(v) => Some(v as i64),
            Prop::I32(v) => Some(v as i64),
            Prop::I64(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Prop::F32(v) => Some(v as f64),
            Prop::F64(v) => Some(v),
            Prop::I16(v) => Some(v as f64),
            Prop::I32(v) => Some(v as f64),
            Prop::I64(v) => Some(v as f64),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Prop::Str(b) | Prop::Raw(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<Cow<'_, str>> {
        match self {
            Prop::Str(b) => Some(String::from_utf8_lossy(b)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Array {
    /// `b` `c` `d` `f` `i` `l`
    pub kind: u8,
    pub len: u32,
    /// 0 = plain, 1 = zlib.
    pub encoding: u32,
    pub data: Vec<u8>,
}

fn stride(kind: u8) -> Option<usize> {
    match kind {
        b'b' | b'c' => Some(1),
        b'i' | b'f' => Some(4),
        b'd' | b'l' => Some(8),
        _ => None,
    }
}

impl Array {
    fn pack(kind: u8, len: usize, raw: Vec<u8>) -> Self {
        // Same threshold and level as the old exporter.
        if raw.len() > 128 {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(1));
            if z.write_all(&raw).is_ok()
                && let Ok(data) = z.finish()
            {
                return Array { kind, len: len as u32, encoding: 1, data };
            }
        }
        Array { kind, len: len as u32, encoding: 0, data: raw }
    }

    pub fn from_f32(v: &[f32]) -> Self {
        Self::pack(b'f', v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect())
    }

    pub fn from_f64(v: &[f64]) -> Self {
        Self::pack(b'd', v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect())
    }

    pub fn from_i32(v: &[i32]) -> Self {
        Self::pack(b'i', v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect())
    }

    pub fn from_i64(v: &[i64]) -> Self {
        Self::pack(b'l', v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect())
    }

    /// Decompressed element bytes.
    pub fn bytes(&self) -> Result<Cow<'_, [u8]>, FormatError> {
        let size = stride(self.kind).ok_or_else(|| bad("알 수 없는 배열 형식이에요"))? * self.len as usize;
        let raw: Cow<[u8]> = match self.encoding {
            0 => Cow::Borrowed(&self.data),
            1 => {
                let mut out = Vec::with_capacity(size);
                flate2::read::ZlibDecoder::new(&self.data[..])
                    .take(size as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| bad(format!("압축된 배열을 풀지 못했어요: {e}")))?;
                Cow::Owned(out)
            }
            e => return Err(bad(format!("알 수 없는 배열 인코딩 {e}"))),
        };
        if raw.len() != size {
            return Err(bad("배열 길이가 맞지 않아요"));
        }
        Ok(raw)
    }

    pub fn to_f64(&self) -> Result<Vec<f64>, FormatError> {
        let raw = self.bytes()?;
        Ok(match self.kind {
            b'd' => raw.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect(),
            b'f' => raw.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
            b'i' => raw.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
            b'l' => raw.chunks_exact(8).map(|c| i64::from_le_bytes(c.try_into().unwrap()) as f64).collect(),
            _ => raw.iter().map(|&b| b as f64).collect(),
        })
    }

    pub fn to_i64(&self) -> Result<Vec<i64>, FormatError> {
        let raw = self.bytes()?;
        Ok(match self.kind {
            b'l' => raw.chunks_exact(8).map(|c| i64::from_le_bytes(c.try_into().unwrap())).collect(),
            b'i' => raw.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()) as i64).collect(),
            _ => self.to_f64()?.into_iter().map(|v| v as i64).collect(),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Node>,
    /// Write the end-of-children record even without children (blocks such as
    /// `AnimationLayer`).
    pub terminated: bool,
}

impl Node {
    pub fn new(name: &str, props: Vec<Prop>) -> Self {
        Node { name: name.to_string(), props, children: Vec::new(), terminated: false }
    }

    pub fn block(name: &str, props: Vec<Prop>, children: Vec<Node>) -> Self {
        Node { name: name.to_string(), props, children, terminated: true }
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Node> {
        self.children.iter_mut().find(|c| c.name == name)
    }

    pub fn prop(&self, i: usize) -> Option<&Prop> {
        self.props.get(i)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub version: u32,
    pub nodes: Vec<Node>,
    pub footer_id: [u8; 16],
}

impl Document {
    pub fn node(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.name == name)
    }

    pub fn node_mut(&mut self, name: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.name == name)
    }
}

pub fn parse(bytes: &[u8]) -> Result<Document, FormatError> {
    if bytes.len() < 27 || &bytes[..23] != MAGIC {
        return Err(bad("바이너리 FBX가 아니에요. ASCII FBX라면 바이너리로 다시 저장해 주세요"));
    }
    let version = u32::from_le_bytes(bytes[23..27].try_into().unwrap());
    if version < 7000 {
        return Err(bad(format!("FBX {version} 형식은 읽을 수 없어요. FBX 2011(7.0) 이상으로 다시 저장해 주세요")));
    }
    let mut r = Reader { bytes, pos: 27, wide: version >= 7500 };
    let mut nodes = Vec::new();
    while r.pos + r.header_len() <= bytes.len() {
        match r.node(0)? {
            Some(n) => nodes.push(n),
            None => break,
        }
    }
    let footer_id = bytes.get(r.pos..r.pos + 16).and_then(|s| s.try_into().ok()).unwrap_or(FOOTER_ID);
    Ok(Document { version, nodes, footer_id })
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    wide: bool,
}

impl<'a> Reader<'a> {
    fn header_len(&self) -> usize {
        if self.wide { 25 } else { 13 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.bytes.len());
        let Some(end) = end else { return Err(bad(format!("파일이 중간에 끊겼어요 (오프셋 {})", self.pos))) };
        let s = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32, FormatError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn uint(&mut self) -> Result<u64, FormatError> {
        if self.wide { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) } else { self.u32().map(u64::from) }
    }

    fn node(&mut self, depth: usize) -> Result<Option<Node>, FormatError> {
        if depth > MAX_DEPTH {
            return Err(bad("노드가 너무 깊게 중첩돼 있어요"));
        }
        let start = self.pos;
        let end = self.uint()?;
        let count = self.uint()?;
        let plen = self.uint()?;
        let name_len = self.take(1)?[0] as usize;
        if end == 0 {
            self.pos = start + self.header_len();
            return Ok(None);
        }
        let corrupt = || bad(format!("노드 경계가 맞지 않아요 (오프셋 {start})"));
        let end = usize::try_from(end).map_err(|_| corrupt())?;
        let plen = usize::try_from(plen).map_err(|_| corrupt())?;
        let props_start = self.pos + name_len;
        if end > self.bytes.len() || end <= start || props_start.saturating_add(plen) > end {
            return Err(corrupt());
        }
        let name = String::from_utf8_lossy(self.take(name_len)?).into_owned();
        let props_end = props_start + plen;
        let mut props = Vec::new();
        for _ in 0..count {
            if self.pos >= props_end {
                return Err(corrupt());
            }
            props.push(self.prop()?);
        }
        if self.pos != props_end {
            return Err(corrupt());
        }
        let mut children = Vec::new();
        let mut terminated = false;
        while self.pos < end {
            match self.node(depth + 1)? {
                Some(c) => children.push(c),
                None => {
                    terminated = true;
                    break;
                }
            }
        }
        if self.pos != end {
            return Err(corrupt());
        }
        Ok(Some(Node { name, props, children, terminated }))
    }

    fn prop(&mut self) -> Result<Prop, FormatError> {
        let kind = self.take(1)?[0];
        Ok(match kind {
            b'C' => Prop::Bool(self.take(1)?[0]),
            b'Y' => Prop::I16(i16::from_le_bytes(self.take(2)?.try_into().unwrap())),
            b'I' => Prop::I32(i32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            b'L' => Prop::I64(i64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            b'F' => Prop::F32(f32::from_le_bytes(self.take(4)?.try_into().unwrap())),
            b'D' => Prop::F64(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            b'S' | b'R' => {
                let n = self.u32()? as usize;
                let b = self.take(n)?.to_vec();
                if kind == b'S' { Prop::Str(b) } else { Prop::Raw(b) }
            }
            b'b' | b'c' | b'd' | b'f' | b'i' | b'l' => {
                let len = self.u32()?;
                let encoding = self.u32()?;
                let n = self.u32()? as usize;
                Prop::Array(Array { kind, len, encoding, data: self.take(n)?.to_vec() })
            }
            k => return Err(bad(format!("알 수 없는 속성 형식 '{}'", k as char))),
        })
    }
}

pub fn write(doc: &Document) -> Result<Vec<u8>, FormatError> {
    let wide = doc.version >= 7500;
    let hl = if wide { 25 } else { 13 };
    let mut out = Vec::with_capacity(1 << 16);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&doc.version.to_le_bytes());
    for n in &doc.nodes {
        write_node(&mut out, n, wide)?;
    }
    out.resize(out.len() + hl, 0);
    // Footer laid out like Blender's (which FBX SDK apps accept).
    out.extend_from_slice(&doc.footer_id);
    out.extend_from_slice(&[0; 4]);
    let pad = match out.len() % 16 {
        0 => 16,
        r => 16 - r,
    };
    out.resize(out.len() + pad, 0);
    out.extend_from_slice(&doc.version.to_le_bytes());
    out.resize(out.len() + 120, 0);
    out.extend_from_slice(&FOOTER_MAGIC);
    Ok(out)
}

fn write_node(out: &mut Vec<u8>, node: &Node, wide: bool) -> Result<(), FormatError> {
    let hl = if wide { 25 } else { 13 };
    let name = node.name.as_bytes();
    if name.len() > 255 {
        return Err(bad("노드 이름이 너무 길어요"));
    }
    let start = out.len();
    out.resize(start + hl, 0);
    out.extend_from_slice(name);
    let props_start = out.len();
    for p in &node.props {
        write_prop(out, p)?;
    }
    let plen = out.len() - props_start;
    for c in &node.children {
        write_node(out, c, wide)?;
    }
    if !node.children.is_empty() || node.terminated {
        out.resize(out.len() + hl, 0);
    }
    let end = out.len();
    let h = &mut out[start..start + hl];
    if wide {
        h[0..8].copy_from_slice(&(end as u64).to_le_bytes());
        h[8..16].copy_from_slice(&(node.props.len() as u64).to_le_bytes());
        h[16..24].copy_from_slice(&(plen as u64).to_le_bytes());
    } else {
        let fit = |v: usize| u32::try_from(v).map_err(|_| bad("FBX 7.4 파일은 4GB를 넘을 수 없어요"));
        h[0..4].copy_from_slice(&fit(end)?.to_le_bytes());
        h[4..8].copy_from_slice(&fit(node.props.len())?.to_le_bytes());
        h[8..12].copy_from_slice(&fit(plen)?.to_le_bytes());
    }
    h[hl - 1] = name.len() as u8;
    Ok(())
}

fn write_prop(out: &mut Vec<u8>, p: &Prop) -> Result<(), FormatError> {
    let len32 = |n: usize| u32::try_from(n).map_err(|_| bad("속성이 너무 커요"));
    match p {
        Prop::Bool(v) => out.extend_from_slice(&[b'C', *v]),
        Prop::I16(v) => {
            out.push(b'Y');
            out.extend_from_slice(&v.to_le_bytes());
        }
        Prop::I32(v) => {
            out.push(b'I');
            out.extend_from_slice(&v.to_le_bytes());
        }
        Prop::I64(v) => {
            out.push(b'L');
            out.extend_from_slice(&v.to_le_bytes());
        }
        Prop::F32(v) => {
            out.push(b'F');
            out.extend_from_slice(&v.to_le_bytes());
        }
        Prop::F64(v) => {
            out.push(b'D');
            out.extend_from_slice(&v.to_le_bytes());
        }
        Prop::Str(b) | Prop::Raw(b) => {
            out.push(if matches!(p, Prop::Str(_)) { b'S' } else { b'R' });
            out.extend_from_slice(&len32(b.len())?.to_le_bytes());
            out.extend_from_slice(b);
        }
        Prop::Array(a) => {
            out.push(a.kind);
            out.extend_from_slice(&a.len.to_le_bytes());
            out.extend_from_slice(&a.encoding.to_le_bytes());
            out.extend_from_slice(&len32(a.data.len())?.to_le_bytes());
            out.extend_from_slice(&a.data);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(version: u32) -> Document {
        let big: Vec<f64> = (0..500).map(|i| i as f64 * 0.25).collect();
        Document {
            version,
            nodes: vec![
                Node::block(
                    "Objects",
                    vec![],
                    vec![
                        Node::block(
                            "Geometry",
                            vec![Prop::I64(7), Prop::object_name("Body", "Geometry"), Prop::str("Mesh")],
                            vec![Node::new("Vertices", vec![Prop::Array(Array::from_f64(&big))])],
                        ),
                        Node::block("AnimationLayer", vec![Prop::I64(9), Prop::str("x"), Prop::str("")], vec![]),
                        Node::new(
                            "Misc",
                            vec![Prop::Bool(b'T'), Prop::I16(-3), Prop::F32(1.5), Prop::Raw(vec![1, 2, 3])],
                        ),
                    ],
                ),
                Node::new("Tail", vec![Prop::I32(5)]),
            ],
            footer_id: FOOTER_ID,
        }
    }

    #[test]
    fn roundtrip_both_header_widths() {
        for version in [7400, 7500, 7700] {
            let doc = sample(version);
            let bytes = write(&doc).unwrap();
            let back = parse(&bytes).unwrap();
            assert_eq!(back, doc, "{version}");
            assert_eq!(write(&back).unwrap(), bytes);
        }
    }

    #[test]
    fn arrays_compress_and_decode() {
        let a = Array::from_f64(&(0..100).map(|i| i as f64).collect::<Vec<_>>());
        assert_eq!(a.encoding, 1);
        assert_eq!(a.to_f64().unwrap()[99], 99.0);
        let small = Array::from_i64(&[1, 2]);
        assert_eq!(small.encoding, 0);
        assert_eq!(small.to_i64().unwrap(), vec![1, 2]);
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        assert!(parse(b"not an fbx").is_err());
        let bytes = write(&sample(7400)).unwrap();
        assert!(parse(&bytes[..60]).is_err());
    }
}
