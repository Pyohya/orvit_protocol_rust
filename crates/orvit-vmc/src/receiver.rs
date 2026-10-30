//! 들어오는 VMC 메시지 디코딩. "VMC In" 소스와 출력 모니터가 같이 쓴다.

use glam::{Quat, Vec3};
use orvit_osc::{Arg, Message};

use crate::HumanBone;
use crate::packer::addr;

/// 앱이 읽을 줄 아는 VMC 메시지. 모르는 주소는 무시하라는 게 스펙이라 `None`으로 디코딩된다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VmcEvent<'a> {
    Ok { loaded: bool },
    Time(f32),
    Root { pos: Vec3, rot: Quat },
    Bone { bone: Option<HumanBone>, name: &'a str, pos: Vec3, rot: Quat },
    Blend { name: &'a str, value: f32 },
    BlendApply,
    Tracker { kind: TrackerKind, serial: &'a str, pos: Vec3, rot: Quat },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerKind {
    Hmd,
    Controller,
    Tracker,
}

fn transform<'a>(msg: &Message<'a>) -> Option<(&'a str, Vec3, Quat)> {
    let mut a = [Arg::Nil; 8];
    if msg.args_into(&mut a) < 8 {
        return None;
    }
    let name = a[0].as_str()?;
    let f = |i: usize| a[i].as_f32();
    let pos = Vec3::new(f(1)?, f(2)?, f(3)?);
    let rot = Quat::from_xyzw(f(4)?, f(5)?, f(6)?, f(7)?);
    if !pos.is_finite() || !rot.is_finite() {
        return None;
    }
    Some((name, pos, rot))
}

pub fn decode<'a>(msg: &Message<'a>) -> Option<VmcEvent<'a>> {
    match msg.address {
        addr::BONE_POS => {
            let (name, pos, rot) = transform(msg)?;
            Some(VmcEvent::Bone { bone: HumanBone::from_name(name), name, pos, rot })
        }
        addr::BLEND_VAL => {
            let mut a = [Arg::Nil; 2];
            if msg.args_into(&mut a) < 2 {
                return None;
            }
            Some(VmcEvent::Blend { name: a[0].as_str()?, value: a[1].as_f32()? })
        }
        addr::BLEND_APPLY => Some(VmcEvent::BlendApply),
        addr::ROOT_POS => {
            let (_, pos, rot) = transform(msg)?;
            Some(VmcEvent::Root { pos, rot })
        }
        addr::OK => {
            let v = msg.args().next()?.ok()?.as_i32()?;
            Some(VmcEvent::Ok { loaded: v != 0 })
        }
        addr::TIME => Some(VmcEvent::Time(msg.args().next()?.ok()?.as_f32()?)),
        addr::TRA_POS | addr::HMD_POS | addr::CON_POS => {
            let kind = match msg.address {
                addr::HMD_POS => TrackerKind::Hmd,
                addr::CON_POS => TrackerKind::Controller,
                _ => TrackerKind::Tracker,
            };
            let (serial, pos, rot) = transform(msg)?;
            Some(VmcEvent::Tracker { kind, serial, pos, rot })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packer::Packer;
    use orvit_osc::for_each_message;

    #[test]
    fn decodes_what_the_packer_writes() {
        let mut p = Packer::new(1400);
        let mut grams = Vec::new();
        p.begin();
        let mut sink = |d: &[u8]| grams.push(d.to_vec());
        p.ok(true, &mut sink);
        p.bone("LeftHand", Vec3::new(0.1, 0.2, 0.3), Quat::IDENTITY, &mut sink);
        p.bone("Tail", Vec3::ZERO, Quat::IDENTITY, &mut sink);
        p.blend("jawOpen", 0.25, &mut sink);
        p.blend_apply(&mut sink);
        p.flush(&mut sink);

        let mut events = Vec::new();
        for g in &grams {
            for_each_message(g, |m| {
                if let Some(e) = decode(&m) {
                    events.push(format!("{e:?}"));
                }
            })
            .unwrap();
        }
        assert_eq!(events.len(), 5);
        assert!(events[1].contains("Some(LeftHand)"));
        assert!(events[2].contains("bone: None") && events[2].contains("Tail"));
        assert!(events[3].contains("jawOpen"));
    }
}
