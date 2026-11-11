// 브라우저 목업용 스켈레톤. Rust가 보내는 것과 같은 모양(Unity 좌표, +Z가 앞, 왼쪽이 -X)으로
// 사람 한 명을 만들어 조금씩 움직인다

import type { Skeleton } from "./types";

type V = [number, number, number];

const add = (a: V, b: V): V => [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
const mul = (a: V, k: number): V => [a[0] * k, a[1] * k, a[2] * k];
const norm = (a: V): V => {
  const l = Math.hypot(a[0], a[1], a[2]) || 1;
  return [a[0] / l, a[1] / l, a[2] / l];
};
const cross = (a: V, b: V): V => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];

// HumanBodyBones 번호
const B = {
  hips: 0, lUpLeg: 1, rUpLeg: 2, lLoLeg: 3, rLoLeg: 4, lFoot: 5, rFoot: 6, spine: 7, chest: 8, neck: 9, head: 10,
  lShoulder: 11, rShoulder: 12, lUpArm: 13, rUpArm: 14, lLoArm: 15, rLoArm: 16, lHand: 17, rHand: 18, lToes: 19, rToes: 20,
  upperChest: 54,
};

export type Motion = "wave" | "sway" | "idle";

export function mockSkeleton(time: number, opts: { dx?: number; dz?: number; phase?: number; yaw?: number; motion?: Motion; fingers?: boolean } = {}): Skeleton {
  const { dx = 0, dz = 0, phase = 0, yaw: facing = 0, motion = "idle", fingers = false } = opts;
  const t = time + phase;
  const s = (hz: number, k = 0) => Math.sin(t * hz + k);

  const segments: Skeleton["segments"] = [];
  const joints: V[] = [];
  const pos: Record<number, V> = {};
  const link = (parent: number, child: number, at: V, finger = false) => {
    pos[child] = at;
    segments.push({ from: pos[parent], to: at, finger, bone: child });
    if (!finger) joints.push(at);
  };

  const bob = motion === "sway" ? Math.abs(s(3.2)) * 0.03 : s(1.6) * 0.006;
  const lean = motion === "sway" ? s(1.6) * 0.1 : s(0.7) * 0.03;
  const hips: V = [lean * 0.35, 0.95 - bob, 0];
  pos[B.hips] = hips;
  joints.push(hips);

  // 등뼈: 옆으로 기운 만큼 위로 갈수록 더 휜다
  const up = (k: number): V => norm([lean * k, 1, s(0.9, 1) * 0.02 * k]);
  link(B.hips, B.spine, add(hips, mul(up(0.4), 0.1)));
  link(B.spine, B.chest, add(pos[B.spine], mul(up(0.8), 0.13)));
  link(B.chest, B.upperChest, add(pos[B.chest], mul(up(1.1), 0.12)));
  link(B.upperChest, B.neck, add(pos[B.upperChest], mul(up(1.3), 0.14)));
  link(B.neck, B.head, add(pos[B.neck], mul(norm([lean * 1.2 + s(0.5, 2) * 0.08, 1, 0.08]), 0.1)));

  for (const side of [-1, 1] as const) {
    const L = side < 0;
    const sh = L ? B.lShoulder : B.rShoulder;
    const ua = L ? B.lUpArm : B.rUpArm;
    const la = L ? B.lLoArm : B.rLoArm;
    const hd = L ? B.lHand : B.rHand;
    link(B.upperChest, sh, add(pos[B.upperChest], [side * 0.045, 0.085, 0]));
    link(sh, ua, add(pos[sh], [side * 0.125, -0.005, 0]));

    let upper: V, fore: V;
    if (motion === "wave" && !L) {
      // 오른손을 들고 흔든다
      upper = norm([side * 0.72, 0.52, 0.2]);
      fore = norm([side * (0.12 + s(5) * 0.42), 0.95, 0.22]);
    } else if (motion === "sway") {
      const k = s(1.6, L ? 0 : Math.PI);
      upper = norm([side * (0.38 + k * 0.18), -0.86, 0.12 + k * 0.2]);
      fore = norm([side * (0.3 + k * 0.25), -0.35 + k * 0.3, 0.86]);
    } else {
      const k = s(0.8, L ? 0.6 : 2.1);
      upper = norm([side * (0.2 + k * 0.03), -0.97, 0.04 + k * 0.03]);
      fore = norm([side * 0.12, -0.95, 0.24 + k * 0.05]);
    }
    link(ua, la, add(pos[ua], mul(upper, 0.27)));
    link(la, hd, add(pos[la], mul(fore, 0.245)));

    if (fingers) {
      // 손바닥 축: f 손끝 쪽, w 엄지 쪽, n 손바닥이 보는 쪽
      const f = fore;
      const w = norm(cross([0, 1, 0], f).map((x) => x * -side) as V);
      const n = norm(cross(f, w).map((x) => x * side) as V);
      const curl = 0.25 + (s(1.3, L ? 0 : 1) * 0.5 + 0.5) * 0.7;
      const base = L ? 24 : 39;
      const lens = [0.036, 0.024, 0.02];
      ["thumb", "index", "middle", "ring", "little"].forEach((name, fi) => {
        const thumb = name === "thumb";
        const spread = thumb ? 0 : (1.5 - (fi - 1)) * 0.02;
        const root = thumb ? add(pos[hd], add(mul(f, 0.03), mul(w, 0.028))) : add(pos[hd], add(mul(f, 0.088 - Math.abs(fi - 2.2) * 0.006), mul(w, spread)));
        let at = root;
        let parent = hd;
        for (let k = 0; k < 3; k++) {
          const id = base + fi * 3 + k;
          if (k > 0) {
            const a = thumb ? 0.25 * k : curl * k;
            const dir = thumb ? norm(add(add(mul(f, 0.7), mul(w, 0.7)), mul(n, a))) : norm(add(mul(f, Math.cos(a)), mul(n, Math.sin(a))));
            at = add(at, mul(dir, lens[k - 1]));
          }
          link(parent, id, at, true);
          parent = id;
        }
      });
    }

    const ul = L ? B.lUpLeg : B.rUpLeg;
    const ll = L ? B.lLoLeg : B.rLoLeg;
    const ft = L ? B.lFoot : B.rFoot;
    const to = L ? B.lToes : B.rToes;
    link(B.hips, ul, add(hips, [side * 0.09, -0.05, 0]));
    // 발은 바닥에 붙여 두고 무릎만 굽힌다
    const ankle: V = [side * 0.1, 0.085, 0.01];
    const hipJoint = pos[ul];
    const d = Math.hypot(ankle[0] - hipJoint[0], ankle[1] - hipJoint[1], ankle[2] - hipJoint[2]);
    const thigh = 0.42, shin = 0.415;
    const reach = Math.min(d, thigh + shin - 1e-3);
    const a = (thigh * thigh - shin * shin + reach * reach) / (2 * reach);
    const h = Math.sqrt(Math.max(0, thigh * thigh - a * a));
    const axis = norm([ankle[0] - hipJoint[0], ankle[1] - hipJoint[1], ankle[2] - hipJoint[2]]);
    const knee = add(add(hipJoint, mul(axis, a)), [side * 0.01, 0, h]);
    link(ul, ll, knee);
    link(ll, ft, ankle);
    link(ft, to, [ankle[0] + side * 0.02, 0.02, ankle[2] + 0.135]);
  }

  // 몸 전체를 돌리고 옮긴다
  const yaw = facing + (motion === "sway" ? s(0.8) * 0.25 : s(0.4) * 0.08);
  const c = Math.cos(yaw), sn = Math.sin(yaw);
  const place = (p: V): V => [p[0] * c + p[2] * sn + dx, p[1], -p[0] * sn + p[2] * c + dz];
  return {
    segments: segments.map((g) => ({ ...g, from: place(g.from), to: place(g.to) })),
    joints: joints.map(place),
    head: place(pos[B.head]),
    hips: place(hips),
  };
}
