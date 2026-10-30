//! OSC 1.0 패킷 인코딩/디코딩.
//!
//! 인코더는 호출하는 쪽이 가진 `Vec<u8>`에 바로 쓴다(소켓마다 버퍼 하나). 디코더는
//! datagram을 빌려 쓰고, bundle을 트리로 만들지 않고 그 자리에서 순회한다.
//!
//! 스펙: <https://opensoundcontrol.stanford.edu/spec-1_0.html>

mod decode;
mod encode;

pub use decode::{Arg, ArgIter, DecodeError, Message, for_each_message};
pub use encode::{BundleWriter, MessageWriter, TIMETAG_IMMEDIATE, padded_str_len};

/// `#bundle\0`
pub const BUNDLE_TAG: &[u8; 8] = b"#bundle\0";
