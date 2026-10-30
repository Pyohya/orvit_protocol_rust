//! Orvit 코어. 소스가 프레임을 내놓은 뒤부터 VMC가 소켓을 떠날 때까지 전부 여기 있다.

pub mod config;
pub mod engine;
pub mod face;
pub mod fingers;
pub mod frame;
pub mod legacy;
pub mod logbuf;
pub mod math;
pub mod recording;
pub mod skeleton;
pub mod telemetry;

pub use engine::{Command, EngineHandle, EnginePaths, HostTable, RecordRequest};
pub use frame::{Backend, BodyPose, SourceEvent, SubjectId};
pub use math::Transform;
