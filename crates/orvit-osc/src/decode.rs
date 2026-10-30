use crate::BUNDLE_TAG;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    #[error("packet truncated")]
    Truncated,
    #[error("string is not NUL terminated")]
    UnterminatedString,
    #[error("string is not valid UTF-8")]
    InvalidUtf8,
    #[error("address does not start with '/'")]
    BadAddress,
    #[error("bundle element size is invalid")]
    BadElementSize,
    #[error("bundles nested too deeply")]
    TooDeep,
    #[error("unsupported type tag '{0}'")]
    UnsupportedTag(char),
}

/// 디코딩한 인자 하나. 문자열과 blob은 패킷을 빌려 쓴다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Arg<'a> {
    Int(i32),
    Float(f32),
    Str(&'a str),
    Blob(&'a [u8]),
    Long(i64),
    Double(f64),
    TimeTag(u64),
    Char(char),
    Color(u32),
    Midi([u8; 4]),
    Bool(bool),
    Nil,
    Impulse,
}

impl<'a> Arg<'a> {
    /// 숫자 인자를 `f32`로. 같은 필드도 보내는 쪽마다 int, float, double이 섞여 온다.
    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Arg::Float(v) => Some(v),
            Arg::Double(v) => Some(v as f32),
            Arg::Int(v) => Some(v as f32),
            Arg::Long(v) => Some(v as f32),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match *self {
            Arg::Int(v) => Some(v),
            Arg::Long(v) => i32::try_from(v).ok(),
            Arg::Bool(b) => Some(b as i32),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&'a str> {
        match *self {
            Arg::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// 원본 datagram을 빌려 쓰는 메시지
#[derive(Debug, Clone, Copy)]
pub struct Message<'a> {
    pub address: &'a str,
    /// 앞의 쉼표를 뺀 type tag
    pub tags: &'a [u8],
    data: &'a [u8],
}

impl<'a> Message<'a> {
    pub fn args(&self) -> ArgIter<'a> {
        ArgIter { tags: self.tags, data: self.data, pos: 0 }
    }

    pub fn arg_count(&self) -> usize {
        self.tags.iter().filter(|t| !matches!(t, b'[' | b']')).count()
    }

    /// 앞에서부터 최대 `out.len()`개 인자를 채우고 채운 개수를 돌려준다.
    /// 깨진 인자를 만나면 거기서 멈춘다.
    pub fn args_into<'o>(&self, out: &'o mut [Arg<'a>]) -> usize {
        let mut n = 0;
        for (slot, arg) in out.iter_mut().zip(self.args()) {
            match arg {
                Ok(a) => {
                    *slot = a;
                    n += 1;
                }
                Err(_) => break,
            }
        }
        n
    }
}

pub struct ArgIter<'a> {
    tags: &'a [u8],
    data: &'a [u8],
    pos: usize,
}

impl<'a> ArgIter<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.pos.checked_add(n).ok_or(DecodeError::Truncated)?;
        let s = self.data.get(self.pos..end).ok_or(DecodeError::Truncated)?;
        self.pos = end;
        Ok(s)
    }

    fn take4(&mut self) -> Result<[u8; 4], DecodeError> {
        Ok(self.take(4)?.try_into().unwrap())
    }

    fn take8(&mut self) -> Result<[u8; 8], DecodeError> {
        Ok(self.take(8)?.try_into().unwrap())
    }
}

impl<'a> Iterator for ArgIter<'a> {
    type Item = Result<Arg<'a>, DecodeError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (&tag, rest) = self.tags.split_first()?;
            self.tags = rest;
            let arg = match tag {
                // 배열 구분자는 데이터가 없으니 펼쳐서 읽는다
                b'[' | b']' => continue,
                b'i' => self.take4().map(|b| Arg::Int(i32::from_be_bytes(b))),
                b'f' => self.take4().map(|b| Arg::Float(f32::from_be_bytes(b))),
                b'h' => self.take8().map(|b| Arg::Long(i64::from_be_bytes(b))),
                b'd' => self.take8().map(|b| Arg::Double(f64::from_be_bytes(b))),
                b't' => self.take8().map(|b| Arg::TimeTag(u64::from_be_bytes(b))),
                b'r' => self.take4().map(|b| Arg::Color(u32::from_be_bytes(b))),
                b'm' => self.take4().map(Arg::Midi),
                b'c' => self.take4().map(|b| Arg::Char(char::from_u32(u32::from_be_bytes(b)).unwrap_or('\u{FFFD}'))),
                b'T' => Ok(Arg::Bool(true)),
                b'F' => Ok(Arg::Bool(false)),
                b'N' => Ok(Arg::Nil),
                b'I' => Ok(Arg::Impulse),
                b's' | b'S' => read_str(self.data, &mut self.pos).map(Arg::Str),
                b'b' => (|| {
                    let len = u32::from_be_bytes(self.take4()?) as usize;
                    let blob = self.take(len)?;
                    let pad = (4 - len % 4) % 4;
                    self.take(pad)?;
                    Ok(Arg::Blob(blob))
                })(),
                other => Err(DecodeError::UnsupportedTag(other as char)),
            };
            if arg.is_err() {
                // 인자 하나가 깨지면 뒤쪽 위치를 다시 맞출 방법이 없다
                self.tags = &[];
            }
            return Some(arg);
        }
    }
}

fn read_str<'a>(data: &'a [u8], pos: &mut usize) -> Result<&'a str, DecodeError> {
    let rest = data.get(*pos..).ok_or(DecodeError::Truncated)?;
    let nul = rest.iter().position(|&b| b == 0).ok_or(DecodeError::UnterminatedString)?;
    let s = std::str::from_utf8(&rest[..nul]).map_err(|_| DecodeError::InvalidUtf8)?;
    let padded = crate::padded_str_len(nul);
    // 마지막 문자열 뒤 패딩을 빼먹고 보내는 곳이 있어서 봐준다
    *pos += padded.min(rest.len());
    Ok(s)
}

fn decode_message(packet: &[u8]) -> Result<Message<'_>, DecodeError> {
    let mut pos = 0;
    let address = read_str(packet, &mut pos)?;
    if !address.starts_with('/') {
        return Err(DecodeError::BadAddress);
    }
    // type tag 문자열 없는 메시지도 OSC 1.0에선 허용이라 인자 없음으로 처리
    if pos >= packet.len() || packet[pos] != b',' {
        return Ok(Message { address, tags: &[], data: &[] });
    }
    let tags = read_str(packet, &mut pos)?;
    let data = packet.get(pos..).unwrap_or(&[]);
    Ok(Message { address, tags: &tags.as_bytes()[1..], data })
}

const MAX_BUNDLE_DEPTH: usize = 8;

/// `packet` 안의 메시지마다 `f`를 부른다. 중첩 bundle도 따라 들어간다.
///
/// 깨진 element를 만나면 에러로 멈춘다. 그 앞 메시지는 이미 `f`로 넘어간 상태다.
pub fn for_each_message<'a>(packet: &'a [u8], mut f: impl FnMut(Message<'a>)) -> Result<(), DecodeError> {
    walk(packet, &mut f, 0)
}

fn walk<'a>(packet: &'a [u8], f: &mut impl FnMut(Message<'a>), depth: usize) -> Result<(), DecodeError> {
    if depth > MAX_BUNDLE_DEPTH {
        return Err(DecodeError::TooDeep);
    }
    if packet.starts_with(BUNDLE_TAG) {
        let mut pos = 16;
        if packet.len() < pos {
            return Err(DecodeError::Truncated);
        }
        while pos < packet.len() {
            let size_bytes = packet.get(pos..pos + 4).ok_or(DecodeError::Truncated)?;
            let size = u32::from_be_bytes(size_bytes.try_into().unwrap()) as usize;
            pos += 4;
            if size == 0 || size % 4 != 0 {
                return Err(DecodeError::BadElementSize);
            }
            let elem = packet.get(pos..pos + size).ok_or(DecodeError::Truncated)?;
            walk(elem, f, depth + 1)?;
            pos += size;
        }
        Ok(())
    } else {
        f(decode_message(packet)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BundleWriter, MessageWriter, TIMETAG_IMMEDIATE};

    #[test]
    fn roundtrip_bundle() {
        let mut buf = Vec::new();
        let mut b = BundleWriter::new(&mut buf, TIMETAG_IMMEDIATE);
        b.element(|w| {
            MessageWriter::new(w, "/VMC/Ext/Bone/Pos", "sfffffff")
                .string("LeftHand")
                .floats(&[0.1, 0.2, 0.3, 0.0, 0.0, 0.0, 1.0])
                .finish()
        });
        b.element(|w| MessageWriter::new(w, "/VMC/Ext/Blend/Apply", "").finish());

        let mut seen = Vec::new();
        for_each_message(&buf, |m| {
            let args: Vec<_> = m.args().map(|a| a.unwrap()).collect();
            seen.push((m.address.to_string(), args.len()));
            if m.address == "/VMC/Ext/Bone/Pos" {
                assert_eq!(args[0], Arg::Str("LeftHand"));
                assert_eq!(args[7], Arg::Float(1.0));
            }
        })
        .unwrap();
        assert_eq!(seen, vec![("/VMC/Ext/Bone/Pos".into(), 8), ("/VMC/Ext/Blend/Apply".into(), 0)]);
    }

    #[test]
    fn nested_bundles() {
        let mut inner = Vec::new();
        let mut b = BundleWriter::new(&mut inner, TIMETAG_IMMEDIATE);
        b.element(|w| MessageWriter::new(w, "/x", "i").int(5).finish());
        let inner = b.bytes().to_vec();

        let mut outer = Vec::new();
        let mut b = BundleWriter::new(&mut outer, TIMETAG_IMMEDIATE);
        b.element(|w| w.extend_from_slice(&inner));
        let mut n = 0;
        for_each_message(&outer, |m| {
            assert_eq!(m.args().next().unwrap().unwrap(), Arg::Int(5));
            n += 1;
        })
        .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn truncated_packets_do_not_panic() {
        let mut buf = Vec::new();
        MessageWriter::new(&mut buf, "/VMC/Ext/Bone/Pos", "sfffffff").string("Hips").floats(&[0.0; 7]).finish();
        for cut in 0..buf.len() {
            let _ = for_each_message(&buf[..cut], |m| {
                for a in m.args() {
                    let _ = a;
                }
            });
        }
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(for_each_message(b"#bundle\0\0\0\0\0\0\0\0\x01\xff\xff\xff\xff", |_| {}).is_err());
        assert!(for_each_message(b"nope\0\0\0\0", |_| {}).is_err());
    }

    #[test]
    fn hand_engine_style_mixed_args() {
        let mut buf = Vec::new();
        MessageWriter::new(&mut buf, "/v1/animation/slider/all", "iiissf")
            .int(134255043)
            .int(0)
            .int(1)
            .string("D1")
            .string("RevF")
            .float(0.5)
            .finish();
        for_each_message(&buf, |m| {
            let mut out = [Arg::Nil; 8];
            let n = m.args_into(&mut out);
            assert_eq!(n, 6);
            assert_eq!(out[3].as_str(), Some("D1"));
            assert_eq!(out[5].as_f32(), Some(0.5));
        })
        .unwrap();
    }
}
