use crate::BUNDLE_TAG;

/// NTP timetag `0x00000000_00000001`. OSC에서 "즉시"라는 뜻
pub const TIMETAG_IMMEDIATE: u64 = 1;

/// 끝 NUL과 4바이트 정렬 패딩까지 친 OSC 문자열 길이
#[inline]
pub const fn padded_str_len(len: usize) -> usize {
    (len + 4) & !3
}

#[inline]
fn push_padded_str(buf: &mut Vec<u8>, s: &[u8]) {
    buf.extend_from_slice(s);
    let pad = padded_str_len(s.len()) - s.len();
    buf.extend_from_slice(&[0u8; 4][..pad]);
}

/// `buf`에 OSC 메시지 하나를 쓴다.
///
/// tag(앞 쉼표 없이)를 먼저 받고, 인자는 같은 순서로 쓴다. 둘이 맞는지는 debug 빌드에서만
/// 검사한다.
pub struct MessageWriter<'a> {
    buf: &'a mut Vec<u8>,
    #[cfg(debug_assertions)]
    tags: &'static [u8],
    #[cfg(debug_assertions)]
    next: usize,
}

impl<'a> MessageWriter<'a> {
    pub fn new(buf: &'a mut Vec<u8>, address: &str, tags: &'static str) -> Self {
        debug_assert!(address.starts_with('/'), "OSC address must start with '/'");
        push_padded_str(buf, address.as_bytes());
        buf.push(b',');
        buf.extend_from_slice(tags.as_bytes());
        // ",tags" + NUL, 패딩까지
        let written = 1 + tags.len();
        let pad = padded_str_len(written) - written;
        buf.extend_from_slice(&[0u8; 4][..pad]);
        Self {
            buf,
            #[cfg(debug_assertions)]
            tags: tags.as_bytes(),
            #[cfg(debug_assertions)]
            next: 0,
        }
    }

    #[inline]
    fn check(&mut self, _tag: u8) {
        #[cfg(debug_assertions)]
        {
            assert!(
                self.tags.get(self.next) == Some(&_tag),
                "OSC argument {} written as '{}' but declared as {:?}",
                self.next,
                _tag as char,
                self.tags.get(self.next).map(|c| *c as char)
            );
            self.next += 1;
        }
    }

    #[inline]
    pub fn int(mut self, v: i32) -> Self {
        self.check(b'i');
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    #[inline]
    pub fn float(mut self, v: f32) -> Self {
        self.check(b'f');
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    #[inline]
    pub fn floats(mut self, vs: &[f32]) -> Self {
        for &v in vs {
            self = self.float(v);
        }
        self
    }

    #[inline]
    pub fn string(mut self, s: &str) -> Self {
        self.check(b's');
        // OSC 문자열은 NUL에서 끝나니까 거기서 자른다
        let bytes = s.as_bytes();
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        push_padded_str(self.buf, &bytes[..end]);
        self
    }

    #[inline]
    pub fn blob(mut self, b: &[u8]) -> Self {
        self.check(b'b');
        self.buf.extend_from_slice(&(b.len() as u32).to_be_bytes());
        self.buf.extend_from_slice(b);
        let pad = (4 - b.len() % 4) % 4;
        self.buf.extend_from_slice(&[0u8; 4][..pad]);
        self
    }

    /// 선언한 인자를 다 썼는지 debug 빌드에서 여기서 검사한다.
    #[inline]
    pub fn finish(self) {
        #[cfg(debug_assertions)]
        assert_eq!(self.next, self.tags.len(), "OSC message is missing arguments");
    }
}

/// OSC bundle을 버퍼에 바로 쓴다. 헤더 뒤에 크기를 앞에 붙인 element가 이어진다.
pub struct BundleWriter<'a> {
    buf: &'a mut Vec<u8>,
    start: usize,
}

impl<'a> BundleWriter<'a> {
    pub fn new(buf: &'a mut Vec<u8>, timetag: u64) -> Self {
        let start = buf.len();
        buf.extend_from_slice(BUNDLE_TAG);
        buf.extend_from_slice(&timetag.to_be_bytes());
        Self { buf, start }
    }

    /// 지금까지 쓴 bundle 크기 (헤더 포함, 바이트)
    pub fn len(&self) -> usize {
        self.buf.len() - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 16
    }

    /// element(메시지나 중첩 bundle) 하나를 붙인다. 앞의 크기 4바이트는 클로저가 끝난 뒤에
    /// 채운다.
    pub fn element(&mut self, write: impl FnOnce(&mut Vec<u8>)) {
        let size_at = self.buf.len();
        self.buf.extend_from_slice(&[0; 4]);
        write(self.buf);
        let size = (self.buf.len() - size_at - 4) as u32;
        self.buf[size_at..size_at + 4].copy_from_slice(&size.to_be_bytes());
    }

    /// 헤더만 남기고 element를 전부 비운다.
    pub fn clear(&mut self) {
        self.buf.truncate(self.start + 16);
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buf[self.start..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_lengths() {
        assert_eq!(padded_str_len(0), 4);
        assert_eq!(padded_str_len(3), 4);
        assert_eq!(padded_str_len(4), 8);
        assert_eq!(padded_str_len(7), 8);
        assert_eq!(padded_str_len(8), 12);
    }

    #[test]
    fn bone_message_layout_matches_reference() {
        // "/VMC/Ext/Bone/Pos" 17B -> 패딩 후 20B, ",sfffffff" 9B -> 12B
        let mut buf = Vec::new();
        MessageWriter::new(&mut buf, "/VMC/Ext/Bone/Pos", "sfffffff")
            .string("Hips")
            .floats(&[1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0])
            .finish();
        assert_eq!(&buf[..20], b"/VMC/Ext/Bone/Pos\0\0\0");
        assert_eq!(&buf[20..32], b",sfffffff\0\0\0");
        assert_eq!(&buf[32..40], b"Hips\0\0\0\0");
        assert_eq!(&buf[40..44], &1.0f32.to_be_bytes());
        assert_eq!(buf.len(), 20 + 12 + 8 + 28);
    }

    #[test]
    fn empty_typetag_is_padded() {
        let mut buf = Vec::new();
        MessageWriter::new(&mut buf, "/VMC/Ext/Blend/Apply", "").finish();
        // 20자 -> 패딩 후 24B, "," -> 4B
        assert_eq!(buf.len(), 28);
        assert_eq!(&buf[24..28], b",\0\0\0");
    }

    #[test]
    fn bundle_size_prefix() {
        let mut buf = Vec::new();
        let mut b = BundleWriter::new(&mut buf, TIMETAG_IMMEDIATE);
        b.element(|w| MessageWriter::new(w, "/a", "i").int(7).finish());
        assert_eq!(&b.bytes()[..8], b"#bundle\0");
        assert_eq!(&b.bytes()[8..16], &[0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(&b.bytes()[16..20], &12u32.to_be_bytes());
        b.clear();
        assert!(b.is_empty());
    }

    #[test]
    fn string_with_nul_is_truncated() {
        let mut buf = Vec::new();
        MessageWriter::new(&mut buf, "/x", "s").string("ab\0cd").finish();
        assert_eq!(&buf[8..12], b"ab\0\0");
        assert_eq!(buf.len(), 12);
    }
}
