# Architecture

## Crates

| Crate | Purpose |
|---|---|
| `orvit-osc` | OSC 1.0 encoder (writes into a reused `Vec<u8>`) and borrowing decoder (walks nested bundles, never panics on bad input). |
| `orvit-vmc` | `HumanBone` (Unity `HumanBodyBones`, with parent resolution for missing optional bones), ARKit-52 names, the MTU-aware `Packer`, `UdpSender`, and a VMC message decoder. |
| `orvit-core` | Configuration, coordinate conversions, skeleton mapping, face and finger processing, the engine thread, recording/playback/BVH, legacy config import. No I/O to devices. |
| `orvit-sources` | One module per input: ChingMu (`CMVrpn.dll`), OptiTrack (NatNet over UDP), Vicon (DataStream C API), FaceMotion3D/iFacialMocap, StretchSense Hand Engine, VMC input. |
| `orvit-app` | The `orvit` binary: runtime supervisor, the Tauri window and its commands (`src/gui`), sign-in/license state, scene files, CLI subcommands, receive monitor, test signal. |
| `ui/` (not a crate) | The interface: React + TypeScript + Tailwind, built with Vite into `ui/dist` and embedded into `orvit.exe` at compile time. It calls the commands in `src/gui/mod.rs` and listens to a `telemetry` event (about 20 Hz). |

Dependencies point downwards only: `app → sources → core → vmc → osc`.

## Threads and data flow

```text
 ChingMu thread ─┐
 NatNet threads ─┤                      ┌─────────────────────────┐
 Vicon thread ───┼─ SourceEvent ──────► │ engine thread           │──► UDP (VMC, VRChat)
 Face thread ────┤  (bounded channel)   │  routing · mirror ·     │
 Gloves thread ──┤                      │  amplify · rate caps ·  │──► recording writer thread
 VMC-in threads ─┘                      │  recording sampler      │
                                        └───────────┬─────────────┘
                                                    │ Telemetry snapshot (10 Hz)
                     UI / headless ◄────────────────┘
                     Runtime ── Command::Configure / StartRecording / … ──► engine
 Player thread (playback) ── its own socket ──► UDP
```

- **Sources** convert vendor data to Unity space (left-handed, Y up, metres) and humanoid bones, then `try_send` to the engine. If the engine is behind, frames are dropped rather than queued: for live motion a newer frame always beats an older one.
- **The engine** is the only owner of the output socket and buffers. Each source frame is routed to the actors mapped to it, processed, packed into ≤1400-byte bundles and sent to every output of the actor. No locks on this path.
- **The runtime** exists only while a scene is open (opened from the hub, closed when leaving it). It owns settings and the scene. Edits are applied immediately (`Configure` to the engine, sources restarted only if their own settings changed) and saved after a short debounce with atomic writes.
- **Telemetry** is a plain struct the engine replaces every 100 ms behind an `RwLock`. A feeder thread in `src/gui` ticks the runtime (debounced saves) every 50 ms and emits a serializable snapshot (`TelemetryDto`) to the webview.

## Pose representation

`BodyPose` holds one transform per `HumanBone` plus a presence mask. Each transform is relative to the bone's *resolved* humanoid parent (the nearest present ancestor), which is exactly what `/VMC/Ext/Bone/Pos` carries; `Hips` holds the root-space position.

`SkeletonMap` turns any vendor hierarchy into that form: it runs forward kinematics over the whole vendor skeleton and re-expresses each mapped bone relative to its humanoid parent. Unmapped bones in between (extra spine segments, twist bones, an avatar root above the hips) are therefore folded in correctly instead of being dropped.

Bone naming is resolved by `infer_human_bone`, which covers Unity, FBX/Mixamo, Motive, Vicon, Blender-style `.L/.R` and ChingMu names; vendor prefixes (`Skeleton1_`, `<subject>_`, `ns:`) are stripped first.

## Coordinate conversions

All in `orvit_core::math`. For an axis map `M` with determinant −1 a quaternion `(v, w)` becomes `(−M·v, w)`; each converter has a test that checks `conv(q) * conv(v) == conv(q * v)`.

| Source | Native | Position → Unity | Rotation → Unity |
|---|---|---|---|
| ChingMu | RH, Z up, mm | `(x, z, y) / 1000` | `(−x, −z, −y, w)` |
| NatNet | RH, Y up, m | `(−x, y, z)` | `(x, −y, −z, w)` |
| Vicon | RH, Z up, X fwd, mm | `(−y, z, x) / 1000` | `(y, −z, −x, w)` |
| Mirror | Unity | `(−x, y, z)` | `(x, −y, −z, w)` + Left↔Right names |

## Recording

The engine samples the latest *sent* state of each recorded actor at a fixed rate and passes frames to a writer thread. Files use the old `.orv` v1 layout (magic, padded JSON header, big-endian frames, frame index, gzip on finalize), so old and new takes are interchangeable. A crash leaves `<take>.orv.raw`, which the reader recovers by scanning. Stopping a recording hands the writer to a separate thread that writes the index and compresses the file, so the engine keeps sending meanwhile. Playback runs on its own thread with a single media clock for all tracks; actors the take plays to stop sending live data, the others stay live.
