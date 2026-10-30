//! Performer -> Marionette 방향 VMC 프로토콜 (<https://protocol.vmc.info>).
//!
//! - [`HumanBone`]: Unity `HumanBodyBones`. VMC가 bone 이름으로 그대로 쓴다.
//! - [`Packer`]: VMC 메시지를 MTU 안 넘게 bundle로 묶는다.
//! - [`UdpSender`]: 같은 datagram을 여러 수신 측에 뿌린다.
//! - [`receiver::decode`]: 들어온 OSC 메시지를 VMC 이벤트로 되돌린다.

pub mod arkit;
mod bones;
pub mod packer;
pub mod receiver;
mod sender;

pub use bones::{BONE_COUNT, BoneMask, Finger, HumanBone, Phalanx, Side};
pub use packer::{DEFAULT_MAX_DATAGRAM, Packer};
pub use sender::{SenderStats, UdpSender};

/// Marionette(Warudo, VSeeFace, EVMC4U 등) 기본 수신 포트
pub const DEFAULT_MARIONETTE_PORT: u16 = 39539;
/// Performer가 Assistant 쪽 입력을 받는 기본 포트
pub const DEFAULT_PERFORMER_PORT: u16 = 39540;
