//! VMC input: take motion from another VMC performer (VSeeFace, XR Animator, another
//! Orvit...) and route it like any other source. Body subjects are `VmcIn` with the
//! listener id; blendshapes arrive as face device [`face_device_id`].

use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use orvit_core::config::VmcInListener;
use orvit_core::frame::{Backend, BodyPose, Discovered, DiscoveredKind, FaceFrame, LinkState, SourceEvent, SubjectId};
use orvit_core::math::Transform;
use orvit_osc::for_each_message;
use orvit_vmc::receiver::{VmcEvent, decode};
use orvit_vmc::{HumanBone, arkit};

use crate::udp::{Recv, bind_hint, bind_listener, recv};
use crate::{Ctx, SourceHandle};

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
            SourceHandle::spawn(NAME, tx, move |ctx| run(ctx, l))
        })
        .collect()
}

fn run(ctx: Ctx, l: VmcInListener) {
    let sock = match bind_listener(None, l.port) {
        Ok(s) => s,
        Err(e) => {
            ctx.status(LinkState::Error(bind_hint(&e, l.port)), l.name.clone());
            return;
        }
    };
    ctx.status(LinkState::Connected, format!("{} on UDP {}", l.name, l.port));
    let subject = SubjectId { backend: Backend::VmcIn, id: l.id };
    let device = face_device_id(l.id);

    let mut pose = BodyPose::default();
    let mut root = Transform::IDENTITY;
    let mut face = FaceFrame::default();
    let mut buf = vec![0u8; 65_536];
    let mut last_seen: Option<Instant> = None;
    // Senders split one frame over several datagrams sent back to back. Collect until the
    // socket has been quiet for a moment, then emit once, so a frame is never sent twice.
    let mut pending_body = false;
    let mut pending_face = false;
    let idle = Duration::from_millis(100);
    let burst = Duration::from_millis(1);

    while !ctx.stopped() {
        let waiting = pending_body || pending_face;
        let _ = sock.set_read_timeout(Some(if waiting { burst } else { idle }));
        let n = match recv(&sock, &mut buf) {
            Recv::Data(n, _) => n,
            Recv::Idle => {
                if waiting {
                    let now = Instant::now();
                    if pending_body {
                        let mut out = pose;
                        // Our convention puts the root into Hips (we don't send Root by default).
                        if let Some(h) = out.get(HumanBone::Hips).copied() {
                            out.set(HumanBone::Hips, root.mul(&h));
                        }
                        ctx.emit(SourceEvent::Body { subject, pose: Box::new(out), at: now });
                    }
                    if pending_face {
                        ctx.emit(SourceEvent::Face { device, frame: face, at: now });
                    }
                    pending_body = false;
                    pending_face = false;
                } else if last_seen.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) {
                    last_seen = None;
                    ctx.status(LinkState::Connecting, format!("{}: no data", l.name));
                }
                continue;
            }
            Recv::Fatal(e) => {
                ctx.status(LinkState::Error(format!("receive failed: {e}")), l.name.clone());
                return;
            }
        };
        if last_seen.is_none() {
            ctx.status(LinkState::Connected, format!("{}: receiving", l.name));
        }
        last_seen = Some(Instant::now());

        let _ = for_each_message(&buf[..n], |m| match decode(&m) {
            Some(VmcEvent::Bone { bone: Some(b), pos, rot, .. }) => {
                pose.set(b, Transform::new(pos, rot.normalize()));
                pending_body = true;
            }
            Some(VmcEvent::Root { pos, rot }) => root = Transform::new(pos, rot.normalize()),
            Some(VmcEvent::Blend { name, value }) => {
                if let Some(i) = arkit::resolve(name) {
                    face.values[i] = value.clamp(0.0, 1.0);
                }
            }
            Some(VmcEvent::BlendApply) => pending_face = true,
            _ => {}
        });
    }
}
