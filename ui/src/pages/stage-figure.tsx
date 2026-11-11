// 3D 뷰의 사람 모형. 스켈레톤으로 관절 인형을 만든다: 팔다리는 끝이 가는 원통, 관절은 공,
// 몸통과 머리, 손발은 타원체. 인스턴스 메시 셋으로 그리고 텔레메트리가 올 때마다 행렬만 다시 쓴다

import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { Line } from "@react-three/drei";
import { CircleGeometry, Color, CylinderGeometry, InstancedMesh, Matrix4, MeshLambertMaterial, Quaternion, ShaderMaterial, SphereGeometry, Vector3 } from "three";
import type { Skeleton } from "../lib/types";

export interface Figure {
  key: number;
  skeleton: Skeleton;
  color: string;
  /** 고른 액터는 발밑 고리를 굵게 */
  strong?: boolean;
}

// 인형 몸 색. 관절은 액터 색
const BODY = "#b9bbc1";

// HumanBodyBones 번호
const HIPS = 0, L_UPLEG = 1, R_UPLEG = 2, NECK = 9, HEAD = 10, L_UPARM = 13, R_UPARM = 14;
const ARMS = [
  { up: 13, lo: 15, hand: 17, thumb: 24, index: 27, middle: 30, ring: 33, little: 36 },
  { up: 14, lo: 16, hand: 18, thumb: 39, index: 42, middle: 45, ring: 48, little: 51 },
];
const LEGS = [
  { up: 1, lo: 3, foot: 5, toes: 19 },
  { up: 2, lo: 4, foot: 6, toes: 20 },
];

const Y = new Vector3(0, 1, 0);
const P = Array.from({ length: 55 }, () => new Vector3());
const has: boolean[] = new Array(55).fill(false);
const mat4 = new Matrix4();
const quat = new Quaternion();
const va = new Vector3(), vb = new Vector3(), vc = new Vector3(), vd = new Vector3();
const ax = new Vector3(), ay = new Vector3(), az = new Vector3();
const scale = new Vector3();
const mid = new Vector3();
const tmp = new Vector3();

class Batch {
  n = 0;
  constructor(readonly mesh: InstancedMesh) {}
  put(color: Color) {
    if (this.n >= this.mesh.instanceMatrix.count) return;
    this.mesh.setMatrixAt(this.n, mat4);
    this.mesh.setColorAt(this.n, color);
    this.n++;
  }
  flush() {
    this.mesh.count = this.n;
    this.mesh.instanceMatrix.needsUpdate = true;
    if (this.mesh.instanceColor) this.mesh.instanceColor.needsUpdate = true;
  }
}

// from에서 to까지 원통. r은 from 쪽 반지름
function rod(out: Batch, from: Vector3, to: Vector3, r: number, color: Color) {
  vd.subVectors(to, from);
  const len = vd.length();
  if (len < 1e-5) return;
  quat.setFromUnitVectors(Y, vd.divideScalar(len));
  mid.addVectors(from, to).multiplyScalar(0.5);
  mat4.compose(mid, quat, scale.set(r, len, r));
  out.put(color);
}

function ball(out: Batch, at: Vector3, r: number, color: Color) {
  mat4.makeScale(r, r, r).setPosition(at);
  out.put(color);
}

// 타원체. side는 옆 방향, up은 긴 방향의 어림값이고 여기서 직각으로 맞춘다
function ovoid(out: Batch, at: Vector3, side: Vector3, up: Vector3, rx: number, ry: number, rz: number, color: Color) {
  ay.copy(up).normalize();
  az.crossVectors(side, ay);
  if (az.lengthSq() < 1e-8) az.crossVectors(ay.x * ay.x < 0.5 ? tmp.set(1, 0, 0) : tmp.set(0, 0, 1), ay);
  az.normalize();
  ax.crossVectors(ay, az);
  mat4.makeBasis(ax.multiplyScalar(rx), ay.multiplyScalar(ry), az.multiplyScalar(rz)).setPosition(at);
  out.put(color);
}

// 옆으로 넓은 원통. from 쪽이 넓고 to 쪽이 가늘다 (몸통)
function slab(out: Batch, from: Vector3, to: Vector3, side: Vector3, rx: number, rz: number, color: Color) {
  ay.subVectors(to, from);
  const len = ay.length();
  if (len < 1e-5) return;
  ay.divideScalar(len);
  az.crossVectors(side, ay);
  if (az.lengthSq() < 1e-8) return;
  az.normalize();
  ax.crossVectors(ay, az);
  mid.addVectors(from, to).multiplyScalar(0.5);
  mat4.makeBasis(ax.multiplyScalar(rx), ay.multiplyScalar(len), az.multiplyScalar(rz)).setPosition(mid);
  out.put(color);
}

interface Out {
  taper: Batch;
  tube: Batch;
  ball: Batch;
}

function build(fig: Figure, out: Out, fingers: boolean, body: Color, joint: Color) {
  const sk = fig.skeleton;
  has.fill(false);
  const set = (id: number, p: [number, number, number]) => {
    if (id < 0 || id >= P.length) return;
    // Unity는 +Z가 앞인 왼손 좌표계라 Z를 뒤집는다
    P[id].set(p[0], p[1], -p[2]);
    has[id] = true;
  };
  if (sk.hips) set(HIPS, sk.hips);
  let named = true;
  for (const s of sk.segments) {
    if (s.bone == null) named = false;
    else set(s.bone, s.to);
  }
  if (sk.head && !has[HEAD]) set(HEAD, sk.head);

  // 본 번호가 없거나 필수 본이 빠졌으면 선분을 그대로 막대로
  if (!named || !(has[HIPS] && has[L_UPLEG] && has[R_UPLEG] && has[L_UPARM] && has[R_UPARM])) {
    for (const s of sk.segments) {
      if (s.finger && !fingers) continue;
      va.set(s.from[0], s.from[1], -s.from[2]);
      vb.set(s.to[0], s.to[1], -s.to[2]);
      rod(out.tube, va, vb, s.finger ? 0.007 : 0.022, body);
      if (!s.finger) ball(out.ball, vb, 0.03, joint);
    }
    return;
  }

  const hips = P[HIPS];
  const shoulders = new Vector3().addVectors(P[L_UPARM], P[R_UPARM]).multiplyScalar(0.5);
  const torso = shoulders.distanceTo(hips);
  const s = Math.min(1.7, Math.max(0.5, torso / 0.44));
  const up = new Vector3().subVectors(shoulders, hips).normalize();
  const acrossShoulders = new Vector3().subVectors(P[R_UPARM], P[L_UPARM]);
  const acrossHips = new Vector3().subVectors(P[R_UPLEG], P[L_UPLEG]);
  const shoulderHalf = acrossShoulders.length() / 2;
  const hipHalf = acrossHips.length() / 2;
  // 앞 방향 (three 좌표). 발끝 본이 없을 때 발을 놓는 데 쓴다
  const forward = new Vector3().crossVectors(up, acrossHips).normalize();

  // 몸통: 어깨에서 허리로 좁아지는 가슴, 골반에서 허리로 좁아지는 엉덩이, 그 사이 허리 관절
  const waist = new Vector3().copy(hips).addScaledVector(up, torso * 0.36);
  const chestTop = va.copy(shoulders).addScaledVector(up, -0.015 * s).clone();
  const chestW = shoulderHalf * 0.9;
  const chestD = 0.094 * s;
  slab(out.taper, chestTop, vb.copy(waist).addScaledVector(up, 0.034 * s), acrossShoulders, chestW, chestD, body);
  ovoid(out.ball, chestTop, acrossShoulders, up, chestW, 0.05 * s, chestD, body);
  const seat = va.copy(hips).addScaledVector(up, -0.035 * s).clone();
  const seatW = hipHalf + 0.048 * s;
  const seatD = 0.09 * s;
  slab(out.taper, seat, vb.copy(waist).addScaledVector(up, -0.034 * s), acrossHips, seatW, seatD, body);
  ovoid(out.ball, seat, acrossHips, up, seatW, 0.06 * s, seatD, body);
  ovoid(out.ball, waist, vb.addVectors(acrossHips, acrossShoulders), up, (chestW + seatW) * 0.385, 0.062 * s, (chestD + seatD) * 0.375, joint);

  // 목과 머리
  const head = P[HEAD];
  if (has[HEAD]) {
    const neck = has[NECK] ? vb.copy(P[NECK]) : vb.copy(shoulders).addScaledVector(up, 0.03 * s);
    const headUp = new Vector3().subVectors(head, neck);
    if (headUp.lengthSq() < 1e-6) headUp.copy(up);
    headUp.normalize();
    rod(out.tube, vc.copy(neck).addScaledVector(headUp, -0.05 * s), head, 0.04 * s, body);
    ovoid(out.ball, va.copy(head).addScaledVector(headUp, 0.07 * s), acrossShoulders, headUp, 0.078 * s, 0.1 * s, 0.089 * s, body);
  }

  for (const a of ARMS) {
    if (!has[a.up]) continue;
    ball(out.ball, P[a.up], 0.05 * s, joint);
    if (!has[a.lo]) continue;
    rod(out.taper, P[a.up], P[a.lo], 0.043 * s, body);
    ball(out.ball, P[a.lo], 0.037 * s, joint);
    if (!has[a.hand]) continue;
    const wrist = P[a.hand];
    rod(out.taper, P[a.lo], wrist, 0.034 * s, body);
    ball(out.ball, wrist, 0.027 * s, joint);
    const along = va.subVectors(wrist, P[a.lo]).normalize().clone();
    if (fingers && has[a.index] && has[a.little]) {
      // 손바닥: 손목에서 손가락 뿌리까지
      const knuckles = new Vector3().addVectors(P[a.index], P[a.little]).multiplyScalar(0.5);
      const across = vb.subVectors(P[a.little], P[a.index]);
      const width = across.length() / 2;
      const reach = knuckles.distanceTo(wrist);
      ovoid(out.ball, vc.lerpVectors(wrist, knuckles, 0.56), across, vd.subVectors(knuckles, wrist).clone(), width + 0.013 * s, reach * 0.5 + 0.012 * s, 0.014 * s, body);
    } else {
      ovoid(out.ball, vc.copy(wrist).addScaledVector(along, 0.068 * s), acrossShoulders, along, 0.031 * s, 0.078 * s, 0.031 * s, body);
    }
  }

  if (fingers) {
    for (const g of sk.segments) {
      if (!g.finger || g.bone == null) continue;
      // 24..53에서 3개씩 한 손가락: 뿌리, 중간, 끝
      const k = (g.bone - 24) % 3;
      const thumb = g.bone < 27 || (g.bone >= 39 && g.bone < 42);
      if (k === 0 && !thumb) continue; // 손목에서 뿌리까지는 손바닥에 묻힌다
      va.set(g.from[0], g.from[1], -g.from[2]);
      vb.set(g.to[0], g.to[1], -g.to[2]);
      const r = (thumb ? 0.0095 : 0.0082) * s;
      rod(out.tube, va, vb, r, body);
      if (k === 2) {
        // 끝 마디는 본이 없어서 같은 방향으로 이어 그린다
        vc.subVectors(vb, va).normalize();
        rod(out.tube, vb, vd.copy(vb).addScaledVector(vc, 0.022 * s).clone(), r * 0.92, body);
      }
    }
  }

  for (const l of LEGS) {
    ball(out.ball, P[l.up], 0.06 * s, joint);
    if (!has[l.lo]) continue;
    rod(out.taper, P[l.up], P[l.lo], 0.066 * s, body);
    ball(out.ball, P[l.lo], 0.05 * s, joint);
    if (!has[l.foot]) continue;
    const ankle = P[l.foot];
    rod(out.taper, P[l.lo], ankle, 0.046 * s, body);
    ball(out.ball, ankle, 0.035 * s, joint);
    if (has[l.toes]) {
      const toes = P[l.toes];
      const len = toes.distanceTo(ankle);
      ovoid(out.ball, va.lerpVectors(ankle, toes, 0.6).setY(Math.min(ankle.y, toes.y) + 0.012 * s), acrossHips, vb.subVectors(toes, ankle).clone(), 0.04 * s, len * 0.62 + 0.02 * s, 0.03 * s, body);
    } else {
      ovoid(out.ball, va.copy(ankle).addScaledVector(forward, 0.06 * s).setY(ankle.y - 0.035 * s), acrossHips, forward, 0.04 * s, 0.105 * s, 0.03 * s, body);
    }
  }
}

export function Figures({ figures, fingers }: { figures: Figure[]; fingers: boolean }) {
  const cap = Math.max(4, figures.length);
  const res = useMemo(
    () => ({
      // 위쪽(to)이 가늘다. 비율 하나로 팔다리를 모두 그린다
      taper: new CylinderGeometry(0.76, 1, 1, 20, 1),
      tube: new CylinderGeometry(1, 1, 1, 12, 1),
      ball: new SphereGeometry(1, 28, 18),
      // 모듈에 하나 두고 돌려 쓰면 안 됨 (Viewer.tsx의 Joints 참고)
      mat: new MeshLambertMaterial(),
      body: new Color(),
      joint: new Color(),
    }),
    [],
  );
  useEffect(
    () => () => {
      res.taper.dispose();
      res.tube.dispose();
      res.ball.dispose();
      res.mat.dispose();
    },
    [res],
  );
  const taper = useRef<InstancedMesh>(null);
  const tube = useRef<InstancedMesh>(null);
  const balls = useRef<InstancedMesh>(null);

  useLayoutEffect(() => {
    if (!taper.current || !tube.current || !balls.current) return;
    const out: Out = { taper: new Batch(taper.current), tube: new Batch(tube.current), ball: new Batch(balls.current) };
    for (const f of figures) {
      res.body.set(BODY);
      res.joint.set(f.color);
      build(f, out, fingers, res.body, res.joint);
    }
    out.taper.flush();
    out.tube.flush();
    out.ball.flush();
  }, [figures, fingers, cap, res]);

  return (
    <>
      <instancedMesh key={`t${cap}`} ref={taper} args={[res.taper, res.mat, cap * 10]} frustumCulled={false} dispose={null} />
      <instancedMesh key={`u${cap}`} ref={tube} args={[res.tube, res.mat, cap * 44]} frustumCulled={false} dispose={null} />
      <instancedMesh key={`b${cap}`} ref={balls} args={[res.ball, res.mat, cap * 26]} frustumCulled={false} dispose={null} />
    </>
  );
}

// 위에서 비추는 무대 조명. 밝은 쪽은 거의 흰색, 그늘은 무대 색에 가깝게
export function StageLights() {
  return (
    <>
      <hemisphereLight args={["#ffffff", "#2c2c31", 1.45]} />
      <directionalLight position={[2.4, 5, 3.6]} intensity={2.9} />
      <directionalLight position={[-3, 2, -4]} intensity={0.55} />
    </>
  );
}

const RING: [number, number, number][] = Array.from({ length: 65 }, (_, i) => {
  const t = (i / 64) * Math.PI * 2;
  return [Math.cos(t) * 0.36, 0, Math.sin(t) * 0.36];
});

// 발밑 그림자와 액터 색 고리
export function FloorMarks({ figures }: { figures: Figure[] }) {
  const res = useMemo(
    () => ({
      geo: new CircleGeometry(1.3, 48),
      mat: new ShaderMaterial({
        transparent: true,
        depthWrite: false,
        vertexShader: /* glsl */ `
          varying vec2 vUv;
          void main() {
            vUv = uv;
            gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
          }
        `,
        fragmentShader: /* glsl */ `
          varying vec2 vUv;
          void main() {
            float r = length(vUv - 0.5) * 2.0;
            float pool = pow(1.0 - clamp(r, 0.0, 1.0), 2.0) * 0.055;
            float shade = pow(1.0 - clamp(r / 0.34, 0.0, 1.0), 1.4) * 0.5;
            // light pool under the figure, darker where the feet are
            gl_FragColor = vec4(vec3(1.0 - step(0.001, shade)), max(pool * (1.0 - shade * 2.0), shade));
          }
        `,
      }),
    }),
    [],
  );
  useEffect(
    () => () => {
      res.geo.dispose();
      res.mat.dispose();
    },
    [res],
  );
  return (
    <>
      {figures.map((f) => {
        const h = f.skeleton.hips;
        if (!h) return null;
        return (
          <group key={f.key} position={[h[0], 0, -h[2]]}>
            <mesh geometry={res.geo} material={res.mat} rotation={[-Math.PI / 2, 0, 0]} position={[0, 0.003, 0]} renderOrder={0} dispose={null} />
            <Line points={RING} color={f.color} lineWidth={f.strong ? 2.5 : 1.5} transparent opacity={f.strong ? 1 : 0.7} position={[0, 0.004, 0]} />
          </group>
        );
      })}
    </>
  );
}
