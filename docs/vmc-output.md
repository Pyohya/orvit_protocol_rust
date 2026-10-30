# VMC output

Reference: <https://protocol.vmc.info> (Marionette receive spec). Default receiver port 39539.

## Datagrams

Every datagram is an OSC bundle with timetag 1 ("immediately"). Bundles are kept at or below `output.max_datagram` (default **1400 bytes**), as the VMC spec asks; a frame that doesn't fit spans several bundles, in order. The previous app put a whole frame (up to 16 KB with face data) in one datagram, which IP-fragments on a real network and loses the entire frame when any fragment is dropped.

## Body frame (one per source frame, per output)

| Address | Args | Notes |
|---|---|---|
| `/VMC/Ext/OK` | `i` 1 | `output.send_status` (default on) |
| `/VMC/Ext/T` | `f` seconds | `output.send_status` |
| `/VMC/Ext/Root/Pos` | `s f×7` "root", identity | only with `output.send_root` (off by default: EVMC4U and others move the model root to the origin when they receive it) |
| `/VMC/Ext/Bone/Pos` | `s f×7` name, px py pz, qx qy qz qw | every present bone, parent before child; local to the humanoid parent, Hips in root space |

Finger bones come from the body source unless a glove is mapped to that hand and has sent data in the last 0.5 s; then glove fingers win.

## Hands (gloves)

A separate bundle of `/VMC/Ext/Bone/Pos` for the 15 bones of one hand (`{Left,Right}{Thumb,Index,Middle,Ring,Little}{Proximal,Intermediate,Distal}`), positions from the retarget model.

## Face

`/VMC/Ext/Blend/Val` (`s f`) for all 52 ARKit names in ARKit spelling ("PerfectSync"), then `/VMC/Ext/Blend/Apply` with no arguments. Values are 0..1 after filtering and the actor's face amplify.

## Props

`/VMC/Ext/Tra/Pos` (`s f×7`) with the prop name as serial, to the props outputs, only while the tracker is tracked.

## VRChat (optional)

`/tracking/trackers/{1..8}/position` and `/rotation` (`f×3`, metres and Unity Euler degrees), plus `/tracking/trackers/head/…`, from one actor's world-space pose: 1 Hips, 2 Chest, 3/4 feet, 5/6 knees (lower legs), 7/8 elbows (lower arms). Limited to ~60 Hz.

## Rate limits

`output.max_body_rate` (0 = send every source frame) and `output.max_face_rate` (default 60 Hz) cap how often each actor sends; a frame arriving sooner is skipped, never delayed.
