//! Synthetic VMC sender: a humanoid waving its arms, blinking and opening its mouth. Lets
//! you check a receiver (Warudo, VSeeFace, Unity/EVMC4U) without any mocap hardware.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use orvit_vmc::arkit::ARKIT_52;
use orvit_vmc::{HumanBone, Packer, UdpSender};

/// Rest offsets of a ~1.6 m humanoid in Unity space, metres.
fn rest(b: HumanBone) -> Option<Vec3> {
    use HumanBone::*;
    Some(match b {
        Hips => Vec3::new(0.0, 0.95, 0.0),
        Spine => Vec3::new(0.0, 0.10, 0.0),
        Chest => Vec3::new(0.0, 0.12, 0.0),
        UpperChest => Vec3::new(0.0, 0.12, 0.0),
        Neck => Vec3::new(0.0, 0.12, 0.0),
        Head => Vec3::new(0.0, 0.10, 0.0),
        LeftShoulder => Vec3::new(-0.04, 0.09, 0.0),
        RightShoulder => Vec3::new(0.04, 0.09, 0.0),
        LeftUpperArm => Vec3::new(-0.10, 0.0, 0.0),
        RightUpperArm => Vec3::new(0.10, 0.0, 0.0),
        LeftLowerArm => Vec3::new(-0.26, 0.0, 0.0),
        RightLowerArm => Vec3::new(0.26, 0.0, 0.0),
        LeftHand => Vec3::new(-0.24, 0.0, 0.0),
        RightHand => Vec3::new(0.24, 0.0, 0.0),
        LeftUpperLeg => Vec3::new(-0.09, -0.06, 0.0),
        RightUpperLeg => Vec3::new(0.09, -0.06, 0.0),
        LeftLowerLeg => Vec3::new(0.0, -0.42, 0.0),
        RightLowerLeg => Vec3::new(0.0, -0.42, 0.0),
        LeftFoot => Vec3::new(0.0, -0.40, 0.0),
        RightFoot => Vec3::new(0.0, -0.40, 0.0),
        _ => return None,
    })
}

pub struct TestSignal {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl TestSignal {
    pub fn start(target: SocketAddr, fps: f32) -> std::io::Result<Self> {
        let mut sender = UdpSender::bind(None)?;
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let join = std::thread::Builder::new().name("orvit-test-signal".into()).spawn(move || {
            let mut packer = Packer::new(orvit_vmc::DEFAULT_MAX_DATAGRAM);
            let t0 = Instant::now();
            let interval = Duration::from_secs_f32(1.0 / fps.clamp(1.0, 240.0));
            let mut next = Instant::now();
            while !s.load(Ordering::Relaxed) {
                let t = t0.elapsed().as_secs_f32();
                let targets = [target];
                let mut sink = |d: &[u8]| sender.send(d, &targets);
                packer.begin();
                packer.ok(true, &mut sink);
                packer.time(t, &mut sink);
                for b in HumanBone::ALL {
                    let Some(off) = rest(b) else { continue };
                    let wave = (t * 2.0).sin();
                    let rot = match b {
                        HumanBone::LeftUpperArm => Quat::from_rotation_z(-1.1 + 0.6 * wave),
                        HumanBone::RightUpperArm => Quat::from_rotation_z(1.1 - 0.6 * wave),
                        HumanBone::LeftLowerArm => Quat::from_rotation_y(0.6 + 0.4 * wave),
                        HumanBone::RightLowerArm => Quat::from_rotation_y(-0.6 - 0.4 * wave),
                        HumanBone::Head => Quat::from_rotation_y(0.3 * (t * 0.7).sin()),
                        HumanBone::Spine => Quat::from_rotation_z(0.05 * (t * 1.3).sin()),
                        _ => Quat::IDENTITY,
                    };
                    let pos =
                        if b == HumanBone::Hips { off + Vec3::new(0.0, 0.02 * (t * 4.0).sin(), 0.0) } else { off };
                    packer.bone(b.name(), pos, rot, &mut sink);
                }
                let blink = if (t % 3.0) < 0.15 { 1.0 } else { 0.0 };
                for name in ARKIT_52 {
                    let v = match name {
                        "eyeBlinkLeft" | "eyeBlinkRight" => blink,
                        "jawOpen" => 0.5 + 0.5 * (t * 5.0).sin(),
                        _ => 0.0,
                    };
                    packer.blend(name, v, &mut sink);
                }
                packer.blend_apply(&mut sink);
                packer.flush(&mut sink);

                next += interval;
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else {
                    next = now;
                }
            }
        })?;
        Ok(Self { stop, join: Some(join) })
    }
}

impl Drop for TestSignal {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
