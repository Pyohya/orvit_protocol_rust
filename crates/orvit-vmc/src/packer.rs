//! VMC 메시지를 MTU 안 넘는 OSC bundle로 묶는다.
//!
//! VMC는 bundle을 1500바이트 안으로 보내라고 한다. 얼굴 데이터가 붙은 프레임은 16KB까지
//! 커지기 때문에 여러 bundle로 나눠서, 어떤 datagram도 `max_datagram`을 넘지 않게 한다.

use glam::{Quat, Vec3};
use orvit_osc::{BundleWriter, MessageWriter, TIMETAG_IMMEDIATE};

/// 이더넷 MTU 1500에서 IPv4(20), UDP(8) 헤더를 빼고 IP 옵션, VPN 캡슐화 몫까지 여유를 둔
/// payload 크기
pub const DEFAULT_MAX_DATAGRAM: usize = 1400;

/// 메시지 하나는 무조건 들어가게 잡은 하한
const MIN_DATAGRAM: usize = 512;

pub mod addr {
    pub const OK: &str = "/VMC/Ext/OK";
    pub const TIME: &str = "/VMC/Ext/T";
    pub const ROOT_POS: &str = "/VMC/Ext/Root/Pos";
    pub const BONE_POS: &str = "/VMC/Ext/Bone/Pos";
    pub const BLEND_VAL: &str = "/VMC/Ext/Blend/Val";
    pub const BLEND_APPLY: &str = "/VMC/Ext/Blend/Apply";
    pub const TRA_POS: &str = "/VMC/Ext/Tra/Pos";
    pub const HMD_POS: &str = "/VMC/Ext/Hmd/Pos";
    pub const CON_POS: &str = "/VMC/Ext/Con/Pos";
}

/// 메시지를 bundle에 모아 다 찬 datagram을 sink로 넘긴다. 버퍼 둘은 프레임마다 재사용한다.
pub struct Packer {
    max_datagram: usize,
    bundle: Vec<u8>,
    scratch: Vec<u8>,
    datagrams: usize,
}

impl Packer {
    pub fn new(max_datagram: usize) -> Self {
        let max_datagram = max_datagram.clamp(MIN_DATAGRAM, 65_507);
        Self { max_datagram, bundle: Vec::with_capacity(max_datagram), scratch: Vec::with_capacity(512), datagrams: 0 }
    }

    pub fn max_datagram(&self) -> usize {
        self.max_datagram
    }

    /// 새 프레임 시작. flush 안 한 bundle은 버린다.
    pub fn begin(&mut self) {
        self.bundle.clear();
        self.datagrams = 0;
    }

    /// [`Packer::begin`] 이후 내보낸 datagram 수
    pub fn datagrams(&self) -> usize {
        self.datagrams
    }

    fn push(&mut self, sink: &mut dyn FnMut(&[u8])) {
        let msg_len = self.scratch.len();
        // bundle 헤더 16B + element 크기 4B
        if !self.bundle.is_empty() && self.bundle.len() + 4 + msg_len > self.max_datagram {
            self.flush(sink);
        }
        if self.bundle.is_empty() {
            BundleWriter::new(&mut self.bundle, TIMETAG_IMMEDIATE);
        }
        self.bundle.extend_from_slice(&(msg_len as u32).to_be_bytes());
        self.bundle.extend_from_slice(&self.scratch);
    }

    /// 지금까지 묶은 걸 datagram 하나로 보낸다.
    pub fn flush(&mut self, sink: &mut dyn FnMut(&[u8])) {
        if self.bundle.len() > 16 {
            sink(&self.bundle);
            self.datagrams += 1;
        }
        self.bundle.clear();
    }

    pub fn ok(&mut self, loaded: bool, sink: &mut dyn FnMut(&[u8])) {
        self.scratch.clear();
        MessageWriter::new(&mut self.scratch, addr::OK, "i").int(loaded as i32).finish();
        self.push(sink);
    }

    pub fn time(&mut self, seconds: f32, sink: &mut dyn FnMut(&[u8])) {
        self.scratch.clear();
        MessageWriter::new(&mut self.scratch, addr::TIME, "f").float(seconds).finish();
        self.push(sink);
    }

    pub fn root(&mut self, pos: Vec3, rot: Quat, sink: &mut dyn FnMut(&[u8])) {
        self.transform(addr::ROOT_POS, "root", pos, rot, sink);
    }

    pub fn bone(&mut self, name: &str, pos: Vec3, rot: Quat, sink: &mut dyn FnMut(&[u8])) {
        self.transform(addr::BONE_POS, name, pos, rot, sink);
    }

    pub fn tracker(&mut self, serial: &str, pos: Vec3, rot: Quat, sink: &mut dyn FnMut(&[u8])) {
        self.transform(addr::TRA_POS, serial, pos, rot, sink);
    }

    pub fn transform(&mut self, address: &str, name: &str, pos: Vec3, rot: Quat, sink: &mut dyn FnMut(&[u8])) {
        self.scratch.clear();
        MessageWriter::new(&mut self.scratch, address, "sfffffff")
            .string(name)
            .floats(&[pos.x, pos.y, pos.z, rot.x, rot.y, rot.z, rot.w])
            .finish();
        self.push(sink);
    }

    pub fn blend(&mut self, name: &str, value: f32, sink: &mut dyn FnMut(&[u8])) {
        self.scratch.clear();
        MessageWriter::new(&mut self.scratch, addr::BLEND_VAL, "sf").string(name).float(value).finish();
        self.push(sink);
    }

    /// `/VMC/Ext/Blend/Apply`는 그 프레임의 `Blend/Val`이 다 나간 뒤에 와야 한다. 자리가 남으면
    /// 마지막 값들과 같은 datagram에 들어간다.
    pub fn blend_apply(&mut self, sink: &mut dyn FnMut(&[u8])) {
        self.scratch.clear();
        MessageWriter::new(&mut self.scratch, addr::BLEND_APPLY, "").finish();
        self.push(sink);
    }

    /// 자주 안 쓰는 주소(VRChat OSC 등)에 보낼 임의 메시지
    pub fn raw_message(&mut self, write: impl FnOnce(&mut Vec<u8>), sink: &mut dyn FnMut(&[u8])) {
        self.scratch.clear();
        write(&mut self.scratch);
        self.push(sink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orvit_osc::for_each_message;

    fn collect(p: &mut Packer, f: impl FnOnce(&mut Packer, &mut dyn FnMut(&[u8]))) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        p.begin();
        let mut sink = |d: &[u8]| out.push(d.to_vec());
        f(p, &mut sink);
        p.flush(&mut sink);
        out
    }

    #[test]
    fn full_face_frame_is_split_under_mtu() {
        let mut p = Packer::new(DEFAULT_MAX_DATAGRAM);
        let names: Vec<String> = (0..52).map(|i| format!("mouthStretchLeft{i}")).collect();
        let grams = collect(&mut p, |p, sink| {
            for n in &names {
                p.blend(n, 0.5, sink);
            }
            p.blend_apply(sink);
        });
        assert!(grams.len() > 1);
        let mut count = 0;
        let mut last = String::new();
        for g in &grams {
            assert!(g.len() <= DEFAULT_MAX_DATAGRAM, "{}", g.len());
            for_each_message(g, |m| {
                count += 1;
                last = m.address.to_string();
            })
            .unwrap();
        }
        assert_eq!(count, 53);
        assert_eq!(last, addr::BLEND_APPLY);
    }

    #[test]
    fn body_frame_order_is_preserved() {
        let mut p = Packer::new(600);
        let grams = collect(&mut p, |p, sink| {
            p.ok(true, sink);
            p.time(1.5, sink);
            p.root(Vec3::ZERO, Quat::IDENTITY, sink);
            for b in crate::HumanBone::ALL.iter().take(22) {
                p.bone(b.name(), Vec3::ONE, Quat::IDENTITY, sink);
            }
        });
        let mut addrs = Vec::new();
        for g in &grams {
            assert!(g.len() <= 600);
            for_each_message(g, |m| addrs.push(m.address.to_string())).unwrap();
        }
        assert_eq!(addrs[0], addr::OK);
        assert_eq!(addrs[1], addr::TIME);
        assert_eq!(addrs[2], addr::ROOT_POS);
        assert_eq!(addrs.len(), 25);
    }

    #[test]
    fn empty_frame_sends_nothing() {
        let mut p = Packer::new(DEFAULT_MAX_DATAGRAM);
        let grams = collect(&mut p, |_, _| {});
        assert!(grams.is_empty());
    }
}
