// 브라우저 목업용 take_curves. 실제 테이크 대신 그럴듯한 모션 값을 합성해서 같은 모양으로 돌려준다.

import type { Curves } from "./types";

const BONES = [
  "Hips", "Spine", "Chest", "UpperChest", "Neck", "Head",
  "LeftShoulder", "LeftUpperArm", "LeftLowerArm", "LeftHand",
  "RightShoulder", "RightUpperArm", "RightLowerArm", "RightHand",
  "LeftUpperLeg", "LeftLowerLeg", "LeftFoot", "LeftToes",
  "RightUpperLeg", "RightLowerLeg", "RightFoot", "RightToes",
];

const ARKIT = [
  "eyeBlinkLeft", "eyeLookDownLeft", "eyeLookInLeft", "eyeLookOutLeft", "eyeLookUpLeft", "eyeSquintLeft", "eyeWideLeft",
  "eyeBlinkRight", "eyeLookDownRight", "eyeLookInRight", "eyeLookOutRight", "eyeLookUpRight", "eyeSquintRight", "eyeWideRight",
  "jawForward", "jawLeft", "jawRight", "jawOpen", "mouthClose", "mouthFunnel", "mouthPucker", "mouthLeft", "mouthRight",
  "mouthSmileLeft", "mouthSmileRight", "mouthFrownLeft", "mouthFrownRight", "mouthDimpleLeft", "mouthDimpleRight",
  "mouthStretchLeft", "mouthStretchRight", "mouthRollLower", "mouthRollUpper", "mouthShrugLower", "mouthShrugUpper",
  "mouthPressLeft", "mouthPressRight", "mouthLowerDownLeft", "mouthLowerDownRight", "mouthUpperUpLeft", "mouthUpperUpRight",
  "browDownLeft", "browDownRight", "browInnerUp", "browOuterUpLeft", "browOuterUpRight", "cheekPuff", "cheekSquintLeft",
  "cheekSquintRight", "noseSneerLeft", "noseSneerRight", "tongueOut",
];

const hash = (n: number) => {
  const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
};

// 0..1 value noise
function noise(t: number, seed: number) {
  const i = Math.floor(t);
  const f = t - i;
  const u = f * f * (3 - 2 * f);
  return hash(i + seed * 57.3) * (1 - u) + hash(i + 1 + seed * 57.3) * u;
}

const seedOf = (s: string) => [...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) % 9973, 7);
function smooth(a: number, b: number, t: number) {
  const x = Math.min(1, Math.max(0, (t - a) / (b - a)));
  return x * x * (3 - 2 * x);
}

/// Unity 오일러 각(도), 바디 본별로 대충 춤추는 모양
function euler(bone: string, t: number, k: number): [number, number, number] {
  const s = seedOf(bone) + k * 101;
  const n = (f: number, o: number) => (noise(t * f, s + o) - 0.5) * 2;
  const sway = Math.sin(t * Math.PI * 1.05 + k);
  // 62초쯤 오른팔을 확 드는 동작
  const raise = Math.exp(-(((t - 62.4 - k * 7) / 0.45) ** 2));
  switch (bone) {
    case "Hips":
      return [4 * n(0.4, 1), 25 * Math.sin(t * 0.35 + k) + 10 * n(0.3, 2), 3 * sway];
    case "Spine":
    case "Chest":
      return [6 * n(0.5, 1) + 3 * sway, 8 * n(0.3, 2), 4 * sway];
    case "Neck":
    case "Head":
      return [8 * n(0.8, 1) + 5 * Math.sin(t * 0.9), 30 * n(0.25, 2), 6 * n(0.6, 3)];
    case "LeftUpperArm":
      return [15 * n(0.7, 1), 12 * n(0.5, 2), -55 + 30 * Math.sin(t * 1.3 + k) + 10 * n(1.1, 3)];
    case "RightUpperArm":
      return [15 * n(0.7, 1) - 40 * raise, 12 * n(0.5, 2), 55 - 30 * Math.sin(t * 1.3 + k + 0.8) - 10 * n(1.1, 3) + 95 * raise];
    case "LeftLowerArm":
      return [4 * n(0.6, 1), -45 + 30 * Math.sin(t * 1.3 + k + 0.6), 5 * n(0.9, 3)];
    case "RightLowerArm":
      return [4 * n(0.6, 1), 45 - 30 * Math.sin(t * 1.3 + k + 1.4) - 50 * raise, 5 * n(0.9, 3)];
    case "LeftUpperLeg":
    case "RightUpperLeg":
      return [-12 * Math.abs(sway) + 6 * n(0.5, 1), 5 * n(0.4, 2), 3 * n(0.4, 3)];
    case "LeftLowerLeg":
    case "RightLowerLeg":
      return [20 * Math.abs(sway) + 5 * n(0.5, 1), 0, 0];
    default:
      return [10 * n(0.5, 1), 10 * n(0.5, 2), 10 * n(0.5, 3)];
  }
}

// Z, X, Y 순서로 적용 (Unity)
function quat([x, y, z]: [number, number, number]): [number, number, number, number] {
  const r = Math.PI / 360;
  const [sx, cx, sy, cy, sz, cz] = [Math.sin(x * r), Math.cos(x * r), Math.sin(y * r), Math.cos(y * r), Math.sin(z * r), Math.cos(z * r)];
  return [
    cy * sx * cz + sy * cx * sz,
    sy * cx * cz - cy * sx * sz,
    cy * cx * sz - sy * sx * cz,
    cy * cx * cz + sy * sx * sz,
  ];
}

function hips(t: number, k: number, dx: number): [number, number, number] {
  const crouch = smooth(95, 96.5, t) - smooth(100, 101.5, t);
  return [
    dx + 0.35 * Math.sin(t * 0.21 + k) + 0.1 * (noise(t * 0.3, 11 + k) - 0.5),
    0.98 + 0.025 * Math.abs(Math.sin(t * Math.PI * 1.05 + k)) - 0.28 * crouch,
    0.25 * Math.sin(t * 0.13 + k * 2),
  ];
}

function face(name: string, t: number, k: number): number {
  const s = seedOf(name) + k * 37;
  if (name.startsWith("eyeBlink")) {
    // 3~6초마다 150ms쯤 감는 깜빡임
    let v = 0;
    for (let j = Math.floor(t / 3.7) - 1; j <= Math.floor(t / 3.7) + 1; j++) {
      const at = j * 3.7 + hash(j + k * 13) * 2.2;
      v = Math.max(v, Math.exp(-(((t - at) / 0.06) ** 2)));
    }
    return v * (name.endsWith("Left") ? 1 : 0.94);
  }
  const talk = smooth(0.42, 0.55, noise(t * 0.15, 3 + k));
  if (name === "jawOpen") return talk * (0.08 + 0.5 * Math.abs(Math.sin(t * 11 + k)) * noise(t * 6, s));
  if (name.startsWith("mouthSmile")) return 0.15 + 0.5 * noise(t * 0.1, 5 + k);
  if (name === "mouthFunnel" || name === "mouthPucker") return talk * 0.35 * noise(t * 4, s) ** 2;
  if (name.startsWith("brow")) return 0.1 + 0.4 * noise(t * 0.4, s) ** 3;
  return 0.25 * noise(t * 0.5, s);
}

export function mockCurves(a: Record<string, unknown>, tracks: string[], durationMs: number, dx: number[]): Curves {
  const k = Number(a.track) || 0;
  const frames = Math.round((durationMs / 1000) * 120);
  const n = Math.max(1, Math.min(Number(a.maxPoints) || 600, 4096, frames));
  const bucket = durationMs / n;
  const value = (id: string, t: number): number | null => {
    const [group, ...rest] = id.split(":");
    if (group === "face") return ARKIT.includes(rest.join(":")) ? face(rest.join(":"), t, k) : null;
    if (group !== "body" || rest.length !== 2 || !BONES.includes(rest[0])) return null;
    const [bone, comp] = rest;
    const c = "xyzw".indexOf(comp[1]);
    if (comp[0] === "p") return bone === "Hips" ? hips(t, k, dx[k] ?? 0)[c] : [0, 0.1, 0][c];
    const e = euler(bone, t, k);
    if (comp[0] === "e") return e[c];
    if (comp[0] === "q") return quat(e)[c];
    return null;
  };
  const series = ((a.channels as string[]) ?? [])
    .filter((id) => value(id, 0) !== null)
    .map((id) => {
      const min: number[] = [];
      const max: number[] = [];
      for (let i = 0; i < n; i++) {
        let lo = Infinity;
        let hi = -Infinity;
        for (let j = 0; j < 4; j++) {
          const v = value(id, ((i + j / 3) * bucket) / 1000)!;
          lo = Math.min(lo, v);
          hi = Math.max(hi, v);
        }
        min.push(lo);
        max.push(hi);
      }
      return { id, min, max };
    });
  return {
    track: tracks[k] ?? `트랙 ${k + 1}`,
    frames,
    start_ms: 0,
    end_ms: durationMs,
    bucket_ms: bucket,
    bones: BONES,
    blendshapes: ARKIT,
    fingers: [],
    props: [],
    series,
  };
}
