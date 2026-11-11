//! VMC input: take motion from another VMC performer (VSeeFace, XR Animator, another
//! Orvit...) and route it like any other source. Body subjects are `VmcIn` with the
//! listener id; blendshapes arrive as face device [`face_device_id`].

use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use glam::Quat;
use orvit_core::config::VmcInListener;
use orvit_core::frame::{Backend, BodyPose, Discovered, DiscoveredKind, FaceFrame, LinkState, SourceEvent, SubjectId};
use orvit_core::math::Transform;
use orvit_osc::for_each_message;
use orvit_vmc::receiver::{VmcEvent, decode};
use orvit_vmc::{BoneMask, HumanBone, arkit};

use crate::udp::{Recv, bind_hint, bind_listener, recv};
use crate::{Ctx, Exit, SourceHandle};

pub const NAME: &str = "vmc_in";
/// Face device ids at or above this come from VMC listeners.
pub const FACE_DEVICE_BASE: u32 = 10_000;

pub fn face_device_id(listener: u32) -> u32 {
    FACE_DEVICE_BASE + listener
}

/// One thread per listener keeps a slow sender from delaying the others.
pub fn spawn(listeners: Vec<VmcInListener>, tx: Sender<SourceEvent>) -> Vec<SourceHandle> {
    let items: Vec<Discovered> = listeners
        .iter()
        .map(|l| Discovered { id: l.id, name: l.name.clone(), detail: format!("UDP {}", l.port) })
        .collect();
    let _ = tx.send(SourceEvent::Discovered { source: NAME, kind: DiscoveredKind::Subjects(Backend::VmcIn), items });
    listeners
        .into_iter()
        .map(|l| {
            let tx = tx.clone();
            SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, l.clone()))
        })
        .collect()
}

fn run(ctx: Ctx, l: VmcInListener) -> Exit {
    let sock = match bind_listener(None, l.port) {
        Ok(s) => s,
        Err(e) => {
            ctx.status(LinkState::Error(bind_hint(&e, l.port)), l.name.clone());
            return Exit::Done;
        }
    };
    ctx.status(LinkState::Connected, format!("{}: UDP {}에서 받는 중", l.name, l.port));
    let subject = SubjectId { backend: Backend::VmcIn, id: l.id };
    let device = face_device_id(l.id);

    let mut pose = BodyPose::default();
    let mut root = Transform::IDENTITY;
    let mut face = FaceFrame::default();
    let mut buf = vec![0u8; 65_536];
    let mut last_seen: Option<Instant> = None;
    // Senders split one frame over several datagrams sent back to back. A frame is passed
    // on when the sender starts its next one (a bone comes again) or the socket has been
    // quiet for a moment, so a frame is never sent twice. Waiting for the quiet moment
    // alone merges frames: a read timeout on Windows lasts up to a timer tick (15.6 ms),
    // longer than the gap between frames of a fast sender.
    let mut pending_body = false;
    let mut in_frame = BoneMask::EMPTY;
    let idle = Duration::from_millis(100);
    let burst = Duration::from_millis(1);

    while !ctx.stopped() {
        let _ = sock.set_read_timeout(Some(if pending_body { burst } else { idle }));
        let n = match recv(&sock, &mut buf) {
            Recv::Data(n, _) => n,
            Recv::Idle => {
                if pending_body {
                    emit_body(&ctx, subject, &pose, &root, Instant::now());
                    pending_body = false;
                    in_frame = BoneMask::EMPTY;
                } else if last_seen.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) {
                    last_seen = None;
                    ctx.status(LinkState::Connecting, format!("{}: 데이터 없음", l.name));
                }
                continue;
            }
            Recv::Fatal(e) => {
                ctx.status(LinkState::Error(format!("받기 실패: {e}")), l.name.clone());
                return Exit::Retry;
            }
        };
        if last_seen.is_none() {
            ctx.status(LinkState::Connected, format!("{}: 받는 중", l.name));
        }
        let now = Instant::now();
        last_seen = Some(now);

        let _ = for_each_message(&buf[..n], |m| match decode(&m) {
            Some(VmcEvent::Bone { bone: Some(b), pos, rot, .. }) => {
                let Some(rot) = unit(rot) else { return };
                if in_frame.contains(b) {
                    if pending_body {
                        emit_body(&ctx, subject, &pose, &root, now);
                    }
                    in_frame = BoneMask::EMPTY;
                }
                in_frame.insert(b);
                pose.set(b, Transform::new(pos, rot));
                pending_body = true;
            }
            Some(VmcEvent::Root { pos, rot }) => {
                if let Some(rot) = unit(rot) {
                    root = Transform::new(pos, rot);
                }
            }
            Some(VmcEvent::Blend { name, value }) => {
                if value.is_finite()
                    && let Some(i) = arkit::resolve(name)
                {
                    face.values[i] = value.clamp(0.0, 1.0);
                }
            }
            // Apply closes a face frame: every value of it has arrived.
            Some(VmcEvent::BlendApply) => {
                ctx.emit(SourceEvent::Face { device, frame: face, at: now });
            }
            _ => {}
        });
    }
    Exit::Done
}

/// A sender can put a zero quaternion on the wire (an avatar still loading); normalising
/// it gives NaN, which the receiving app cannot show.
fn unit(q: Quat) -> Option<Quat> {
    let len2 = q.length_squared();
    (len2.is_finite() && len2 > 1e-12).then(|| q.normalize())
}

fn emit_body(ctx: &Ctx, subject: SubjectId, pose: &BodyPose, root: &Transform, at: Instant) {
    let mut out = *pose;
    // Our convention puts the root into Hips (we don't send Root by default).
    if let Some(h) = out.get(HumanBone::Hips).copied() {
        out.set(HumanBone::Hips, root.mul(&h));
    }
    out.sanitize();
    ctx.emit(SourceEvent::Body { subject, pose: Box::new(out), at });
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use orvit_osc::MessageWriter;
    use orvit_vmc::Packer;
    use std::net::UdpSocket;

    fn start() -> (SourceHandle, crossbeam_channel::Receiver<SourceEvent>, UdpSocket, u16) {
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut hs = spawn(vec![VmcInListener { id: 0, name: "t".into(), port }], tx);
        let out = UdpSocket::bind("127.0.0.1:0").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        (hs.remove(0), rx, out, port)
    }

    /// A sender faster than the Windows timer tick (about 15.6 ms) never leaves the socket
    /// quiet long enough for a read timeout, so frames must not wait for one.
    #[test]
    fn fast_senders_are_not_starved() {
        let (src, rx, out, port) = start();
        let mut p = Packer::new(1400);
        let t0 = Instant::now();
        for i in 0..120u32 {
            let mut grams: Vec<Vec<u8>> = Vec::new();
            p.begin();
            let mut sink = |d: &[u8]| grams.push(d.to_vec());
            p.ok(true, &mut sink);
            for b in HumanBone::ALL.iter().take(22) {
                p.bone(b.name(), Vec3::new(i as f32 * 0.001, 1.0, 0.0), Quat::IDENTITY, &mut sink);
            }
            p.flush(&mut sink);
            for g in &grams {
                out.send_to(g, ("127.0.0.1", port)).unwrap();
            }
            let next = t0 + Duration::from_secs_f64((i + 1) as f64 / 120.0);
            while Instant::now() < next {
                std::thread::yield_now();
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        let bodies = rx.try_iter().filter(|e| matches!(e, SourceEvent::Body { .. })).count();
        drop(src);
        assert!(bodies >= 100, "120 frames in, {bodies} out");
    }

    /// A zero quaternion or a NaN blendshape from the sender must not come out as NaN.
    #[test]
    fn broken_values_never_reach_the_engine() {
        let (src, rx, out, port) = start();
        let mut p = Packer::new(1400);
        let mut grams: Vec<Vec<u8>> = Vec::new();
        p.begin();
        let mut sink = |d: &[u8]| grams.push(d.to_vec());
        p.bone("Hips", Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, &mut sink);
        p.bone("Spine", Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), &mut sink);
        p.root(Vec3::ZERO, Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), &mut sink);
        p.blend("jawOpen", f32::NAN, &mut sink);
        p.blend("eyeBlinkLeft", 0.5, &mut sink);
        p.blend_apply(&mut sink);
        p.raw_message(|w| MessageWriter::new(w, "/VMC/Ext/Bone/Pos", "sfffffff").string("Head").floats(&[f32::NAN; 7]).finish(), &mut sink);
        p.flush(&mut sink);
        for g in &grams {
            out.send_to(g, ("127.0.0.1", port)).unwrap();
        }
        std::thread::sleep(Duration::from_millis(300));
        let events: Vec<SourceEvent> = rx.try_iter().collect();
        drop(src);
        let mut bodies = 0;
        let mut faces = 0;
        for e in &events {
            match e {
                SourceEvent::Body { pose, .. } => {
                    bodies += 1;
                    for b in pose.mask.iter() {
                        assert!(pose.bones[b.index()].is_finite(), "{b:?} is not finite");
                    }
                    assert!(pose.mask.contains(HumanBone::Hips));
                }
                SourceEvent::Face { frame, .. } => {
                    faces += 1;
                    assert!(frame.values.iter().all(|v| v.is_finite()), "face has a non-finite value");
                    assert_eq!(frame.values[arkit::index_of("eyeBlinkLeft").unwrap()], 0.5);
                }
                _ => {}
            }
        }
        assert!(bodies >= 1 && faces >= 1, "{bodies} bodies, {faces} faces");
    }
}
