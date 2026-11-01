// 빈 화면 일러스트. 직접 그린 SVG이고 색은 토큰만 쓴다
// 규칙은 Linear 앱의 빈 화면 그림에서 쟀다 (docs/design.md "일러스트"):
// 선 1.5px, 선 색은 글자색 네 단계(앞 fg-2, fg-3, fg-4, 뒤 line-3), 면은 바탕색이라 뒤의 선을 가린다.
// 두께는 같은 모양을 아래로 밀어 한 번 더 그려서 낸다. 아직 없는 것은 점선(3 3). 상태색은 오류 표시에만

import type { CSSProperties, ReactNode } from "react";

// 일러스트 공통

const HI = "var(--color-fg-2)";
const MID = "var(--color-fg-3)";
const LOW = "var(--art-low, var(--color-fg-4))";
const FAINT = "var(--art-faint, var(--color-line-3))";
// 뒤의 선을 가리는 면과 밝은 면
const BG = "var(--art-bg, var(--color-panel))";
const FACE = "var(--art-face, var(--color-card))";
// 카드(#1A1A1B) 위에서는 어두운 쪽 톤을 한 단계씩 올린다
const ON_CARD = { "--art-bg": "var(--color-card)", "--art-face": "var(--color-fill)", "--art-low": "#5c5d5f", "--art-faint": "#2e2e30" } as CSSProperties;
const DASH = "3 3";

type P = [number, number];
const C30 = Math.cos(Math.PI / 6);

// 등각 투영. x는 오른쪽 아래, y는 왼쪽 아래, z는 위로
function iso(ox: number, oy: number) {
  return (x: number, y: number, z = 0): P => [ox + (x - y) * C30, oy + (x + y) / 2 - z];
}

// 꼭짓점을 r만큼 둥글린 닫힌 경로. 모서리마다 2차 곡선 (a -> 꼭짓점 -> b)
function corners(points: P[], r: number): [P, P, P][] {
  const n = points.length;
  const cut = (a: P, b: P): P => {
    const t = Math.min(r / Math.hypot(b[0] - a[0], b[1] - a[1]), 0.5);
    return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
  };
  return points.map((v, i) => [cut(v, points[(i - 1 + n) % n]), v, cut(v, points[(i + 1) % n])]);
}

function rounded(points: P[], r: number): string {
  const f = (p: P) => `${p[0].toFixed(2)} ${p[1].toFixed(2)}`;
  return corners(points, r).map(([a, v, b], i) => `${i ? "L" : "M"}${f(a)} Q${f(v)} ${f(b)}`).join(" ") + " Z";
}

// 둥근 모양의 가장 왼쪽, 가장 오른쪽 점. 두께의 세로 윤곽선이 여기서 내려간다
function sides(points: P[], r: number): [P, P] {
  let left: P = points[0];
  let right: P = points[0];
  for (const [a, v, b] of corners(points, r))
    for (let t = 0; t <= 1; t += 0.05) {
      const p: P = [0, 1].map((k) => (1 - t) ** 2 * a[k] + 2 * (1 - t) * t * v[k] + t * t * b[k]) as P;
      if (p[0] < left[0]) left = p;
      if (p[0] > right[0]) right = p;
    }
  return [left, right];
}

// 바닥과 평행한 사각형의 네 꼭짓점 (등각)
function quad(at: ReturnType<typeof iso>, x: number, y: number, w: number, d: number, z = 0): P[] {
  return [at(x, y, z), at(x + w, y, z), at(x + w, y + d, z), at(x, y + d, z)];
}

// 바닥과 평행한 원 (등각 타원)
function ring(c: P, r: number) {
  return { cx: c[0], cy: c[1], rx: r * 1.2247, ry: r * 0.7071 };
}

// 두께 있는 판: 아랫면을 옆면 색으로 그리고 양옆 세로선으로 잇고, 윗면으로 덮는다
function Slab({ pts, r, h, top, side, dash, fill = BG }: { pts: P[]; r: number; h: number; top: string; side: string; dash?: boolean; fill?: string }) {
  const d = rounded(pts, r);
  const da = dash ? DASH : undefined;
  return (
    <>
      <path d={d} transform={`translate(0 ${h})`} stroke={side} fill={BG} strokeDasharray={da} />
      <path d={sides(pts, r).map(([x, y]) => `M${x.toFixed(2)} ${y.toFixed(2)} v${h}`).join(" ")} stroke={side} strokeDasharray={da} />
      <path d={d} stroke={top} fill={fill} strokeDasharray={da} />
    </>
  );
}

function Disk({ c, r, h, top, side }: { c: P; r: number; h: number; top: string; side: string }) {
  const e = ring(c, r);
  return (
    <>
      <ellipse {...e} cy={e.cy + h} stroke={side} fill={BG} />
      <path d={`M${e.cx - e.rx} ${e.cy} v${h} M${e.cx + e.rx} ${e.cy} v${h}`} stroke={side} />
      <ellipse {...e} stroke={top} fill={BG} />
    </>
  );
}

function Art({ w, h, card, className, children }: { w: number; h: number; card?: boolean; className?: string; children: ReactNode }) {
  return (
    <svg
      viewBox={`0 0 ${w} ${h}`}
      width={w}
      height={h}
      className={className}
      style={card ? ON_CARD : undefined}
      aria-hidden
      fill="none"
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {children}
    </svg>
  );
}

// 씬: 둥근 무대와 아직 아무도 서지 않은 자리 셋.
// quiet는 허브 목록 아래 모서리의 바탕 그림이라 선 색(line, line-strong)만 쓴다
export function StageArt({ quiet, className }: { quiet?: boolean; className?: string }) {
  const c: P = [84, 50];
  const [top, side, spot] = quiet ? ["var(--color-line-strong)", "var(--color-line)", "var(--color-line-strong)"] : [HI, MID, MID];
  const at = iso(c[0], c[1]);
  const spots: P[] = [at(-20, 14), at(-12, -16), at(16, -4)];
  return (
    <Art w={168} h={104} className={className}>
      {!quiet && (
        <>
          <ellipse {...ring([c[0], c[1] + 30], 52)} stroke={FAINT} fill={BG} />
          <ellipse {...ring([c[0], c[1] + 18], 52)} stroke={LOW} fill={BG} />
        </>
      )}
      <Disk c={c} r={52} h={7} top={top} side={side} />
      <ellipse {...ring(c, 36)} stroke={quiet ? "var(--color-line)" : LOW} />
      {spots.map((p) => (
        <ellipse key={p[0]} {...ring(p, 7)} stroke={spot} strokeDasharray={DASH} />
      ))}
    </Art>
  );
}

// 액터: 받침 위에 선 사람(어깨까지)과 슈트 마커
export function ActorArt({ className }: { className?: string }) {
  const c: P = [75, 94];
  const e = ring(c, 28);
  return (
    <Art w={150} h={120} className={className}>
      <ellipse {...ring([c[0], c[1] + 13], 28)} stroke={FAINT} fill={BG} />
      <Disk c={c} r={28} h={6} top={MID} side={LOW} />
      <g stroke={HI} fill={FACE}>
        <path d="M47 94 C47 68 59 58 75 58 C91 58 103 68 103 94" />
        <circle cx={75} cy={34} r={13} />
      </g>
      {/* 받침의 앞쪽 테두리가 몸 앞을 지나간다 */}
      <path d={`M${e.cx - e.rx} ${e.cy} A${e.rx} ${e.ry} 0 0 0 ${e.cx + e.rx} ${e.cy}`} stroke={MID} />
      <g fill={LOW}>
        <circle cx={75} cy={27} r={1.75} />
        <circle cx={58} cy={70} r={1.75} />
        <circle cx={92} cy={70} r={1.75} />
        <circle cx={75} cy={80} r={1.75} />
      </g>
    </Art>
  );
}

// 소품: 마커 넷을 단 막대(리지드 바디)와 바닥의 추적 범위
export function PropArt({ className }: { className?: string }) {
  const markers: P[] = [
    [62, 26],
    [104, 18],
    [118, 52],
    [76, 62],
  ];
  const hub: P = [92, 42];
  return (
    <Art w={160} h={120} card className={className}>
      <ellipse {...ring([80, 96], 32)} stroke={FAINT} strokeDasharray={DASH} />
      <ellipse {...ring([80, 96], 3)} stroke={LOW} />
      {/* 막대: 굵은 선 위에 바탕색 선을 덮어 윤곽만 남긴다 */}
      <path d="M50 92 L106 30" stroke={MID} strokeWidth={9} />
      <path d="M50 92 L106 30" stroke={BG} strokeWidth={6} />
      <g stroke={MID}>
        {markers.map((m) => (
          <path key={m[0]} d={`M${hub[0]} ${hub[1]} L${m[0]} ${m[1]}`} />
        ))}
      </g>
      <circle cx={hub[0]} cy={hub[1]} r={3} stroke={MID} fill={BG} />
      {markers.map(([x, y]) => (
        <g key={x}>
          <circle cx={x} cy={y} r={6} stroke={HI} fill={BG} />
          <path d={`M${x - 3.2} ${y + 1} A3.4 3.4 0 0 1 ${x + 0.6} ${y - 3.2}`} stroke={LOW} />
        </g>
      ))}
    </Art>
  );
}

// 포트 단자: 두께 있는 받침과 가운데 소켓
function PortBlock({ at }: { at: ReturnType<typeof iso> }) {
  return (
    <>
      <Slab pts={quad(at, -24, -16, 48, 32)} r={6} h={10} top={HI} side={MID} />
      <path d={rounded(quad(at, -9, -6, 18, 12), 3)} stroke={MID} fill="var(--color-frame)" />
    </>
  );
}

// 모니터, 듣는 포트가 없을 때: 단자 위로 아직 오지 않은 신호
export function ListenArt({ className }: { className?: string }) {
  const at = iso(75, 82);
  const waves: [number, number, string][] = [
    [16, 12, MID],
    [30, 18, LOW],
    [44, 24, FAINT],
  ];
  return (
    <Art w={150} h={120} className={className}>
      <PortBlock at={at} />
      {waves.map(([z, r, color]) => (
        <ellipse key={z} {...ring(at(0, 0, z), r)} stroke={color} strokeDasharray={DASH} />
      ))}
    </Art>
  );
}

// 모니터, 포트를 못 열 때: 다른 앱의 플러그가 소켓을 차지하고, 우리 플러그는 옆에서 멈춘다
export function PortBusyArt({ className }: { className?: string }) {
  const at = iso(66, 88);
  const ours = iso(130, 62);
  const [px, py] = at(0, 0, 14);
  const [ox, oy] = ours(0, 0, 14);
  return (
    <Art w={172} h={120} className={className}>
      <PortBlock at={at} />
      <Slab pts={quad(at, -6, -4, 12, 8, 14)} r={3} h={14} top={HI} side={MID} fill={FACE} />
      <path d={`M${px} ${py} C${px} ${py - 26} ${px - 22} ${py - 40} ${px - 52} ${py - 46}`} stroke={MID} />
      <Slab pts={quad(ours, -6, -4, 12, 8, 14)} r={3} h={14} top={LOW} side={LOW} dash />
      <path d={`M${ox} ${oy} C${ox} ${oy - 22} ${ox + 12} ${oy - 34} ${ox + 34} ${oy - 40}`} stroke={LOW} strokeDasharray={DASH} />
      <path d="M103 62 L109 68 M109 62 L103 68" stroke="var(--color-err)" />
    </Art>
  );
}

// 녹화, 테이크가 없을 때: 트랙 둘 위의 빈 테이크 자리와 재생 헤드
export function TakeArt({ className }: { className?: string }) {
  const at = iso(76, 58);
  const [hx, hy] = at(12, -30);
  const [tx, ty] = at(12, 26);
  return (
    <Art w={156} h={120} className={className}>
      <Slab pts={quad(at, -50, 4, 100, 18)} r={5} h={4} top={MID} side={LOW} />
      <Slab pts={quad(at, -50, -20, 100, 18)} r={5} h={4} top={MID} side={LOW} />
      <path d={rounded(quad(at, -36, -16, 44, 10), 3)} stroke={HI} strokeDasharray={DASH} />
      <path d={rounded(quad(at, -20, 8, 28, 10), 3)} stroke={LOW} strokeDasharray={DASH} />
      <path d={`M${hx} ${hy} L${tx} ${ty}`} stroke={HI} />
      <path d={rounded([[hx - 6, hy - 11], [hx + 6, hy - 11], [hx + 6, hy - 4], [hx, hy + 1], [hx - 6, hy - 4]], 2)} stroke={HI} fill={BG} />
    </Art>
  );
}
