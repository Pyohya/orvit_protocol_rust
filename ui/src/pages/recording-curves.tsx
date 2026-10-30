// 녹화 타임라인의 커브 보기. 고른 트랙의 채널 값을 테이크 시간 위에 그리고 재생 위치, A-B 구간을 겹친다.

import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { create } from "zustand";
import { Check, ChevronDown } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import type { Curves, PlayerStatus } from "../lib/types";
import { cx } from "../components/ui";
import { actorColor, Popover, PopItem } from "./actors-parts";

interface CurveUi {
  on: boolean;
  track: number;
  bone: string;
  rot: "euler" | "quat";
  /// "g:<묶음>" 또는 "b:<블렌드셰이프>"
  face: string;
  hidden: string[];
}

export const useCurves = create<CurveUi>(() => ({ on: false, track: 0, bone: "Head", rot: "euler", face: "g:mouth", hidden: [] }));

// 레인 높이: 제목 줄 + 채널마다 한 줄
const laneH = (lane: Lane) => Math.max(72, 34 + lane.chans.length * 17);
// X, Y, Z, W. DCC 툴처럼 축마다 빨강, 초록, 파랑
const AXIS = ["#e66767", "#4e9e3a", "#3987e5", "#c98500"];
const SERIES = ["#3987e5", "#d95926", "#199e70", "#c98500"];

const KEY_BONES = [
  "Hips", "Spine", "Chest", "Neck", "Head",
  "LeftShoulder", "LeftUpperArm", "LeftLowerArm", "LeftHand",
  "RightShoulder", "RightUpperArm", "RightLowerArm", "RightHand",
  "LeftUpperLeg", "LeftLowerLeg", "LeftFoot", "RightUpperLeg", "RightLowerLeg", "RightFoot",
];

const FACE_GROUPS: [string, string, string[]][] = [
  ["g:mouth", "입", ["jawOpen", "mouthSmileLeft", "mouthSmileRight", "mouthFunnel"]],
  ["g:eyes", "눈", ["eyeBlinkLeft", "eyeBlinkRight", "eyeWideLeft", "eyeWideRight"]],
  ["g:brows", "눈썹", ["browInnerUp", "browDownLeft", "browDownRight", "browOuterUpLeft"]],
];

const shortBlend = (n: string) => n.replace(/Left$/, "L").replace(/Right$/, "R");

interface Chan {
  id: string;
  label: string;
  title?: string;
  color: string;
}

interface Lane {
  key: "pos" | "rot" | "face";
  unit: string;
  digits: number;
  fixed?: [number, number];
  chans: Chan[];
}

function lanes(ui: CurveUi, data: Curves | null): Lane[] {
  const out: Lane[] = [];
  const body = !data || data.bones.length > 0;
  if (body && (!data || data.bones.includes("Hips"))) {
    out.push({ key: "pos", unit: "m", digits: 3, chans: ["x", "y", "z"].map((a, i) => ({ id: `body:Hips:p${a}`, label: a.toUpperCase(), color: AXIS[i] })) });
  }
  if (body) {
    const comps = ui.rot === "euler" ? ["x", "y", "z"] : ["x", "y", "z", "w"];
    out.push({
      key: "rot",
      unit: ui.rot === "euler" ? "도" : "쿼터니언",
      digits: ui.rot === "euler" ? 1 : 3,
      chans: comps.map((a, i) => ({ id: `body:${ui.bone}:${ui.rot === "euler" ? "e" : "q"}${a}`, label: a.toUpperCase(), color: AXIS[i] })),
    });
  }
  if (!data || data.blendshapes.length > 0) {
    const group = FACE_GROUPS.find(([k]) => k === ui.face)?.[2];
    const names = (group ?? [ui.face.slice(2)]).filter((n) => !data || data.blendshapes.includes(n));
    out.push({
      key: "face",
      unit: "0~1",
      digits: 2,
      fixed: [0, 1],
      chans: names.map((n, i) => ({ id: `face:${n}`, label: shortBlend(n), title: n, color: SERIES[i] })),
    });
  }
  return out;
}

// ---------------------------------------------------------------------------------------
// 타임라인 머리: 트랙/커브 전환, 커브일 때는 트랙 고르기
// ---------------------------------------------------------------------------------------

export function TimelineHead({ ps }: { ps: PlayerStatus }) {
  const on = useCurves((s) => s.on);
  return (
    <div className="flex min-w-0 flex-1 items-center gap-2">
      <div className="flex shrink-0 gap-1" role="tablist" aria-label="타임라인 보기">
        {([false, true] as const).map((v) => (
          <button
            key={String(v)}
            role="tab"
            aria-selected={on === v}
            onClick={() => useCurves.setState({ on: v })}
            className={cx("h-5 rounded-full px-2 text-xs font-medium transition-colors duration-100", on === v ? "bg-tab text-fg" : "text-fg-3 hover:text-fg-2")}
          >
            {v ? "커브" : "트랙"}
          </button>
        ))}
      </div>
      {on ? <TrackPicker ps={ps} /> : <span className="num ml-auto text-xs text-fg-4">{ps.tracks.length}</span>}
    </div>
  );
}

/// 화면 아래쪽에 붙은 패널이라 메뉴는 버튼 위로 연다.
function useMenu() {
  const ref = useRef<HTMLButtonElement>(null);
  const [at, setAt] = useState<{ left: number; bottom: number } | null>(null);
  const toggle = () => {
    const r = ref.current?.getBoundingClientRect();
    setAt(at || !r ? null : { left: Math.min(r.left, window.innerWidth - 248), bottom: window.innerHeight - r.top + 4 });
  };
  return { ref, at, toggle, close: () => setAt(null) };
}

function MenuButton({ menu, children, className }: { menu: ReturnType<typeof useMenu>; children: ReactNode; className?: string }) {
  return (
    <button
      ref={menu.ref}
      onClick={menu.toggle}
      aria-expanded={!!menu.at}
      className={cx("-mx-1 flex h-5 min-w-0 items-center gap-1 rounded-md px-1 transition-colors hover:bg-hover", className)}
    >
      {children}
      <ChevronDown size={12} className="shrink-0 text-fg-3" />
    </button>
  );
}

function MenuList({ menu, children }: { menu: ReturnType<typeof useMenu>; children: ReactNode }) {
  if (!menu.at) return null;
  return (
    <Popover anchor={menu.ref} onClose={menu.close} className="fixed max-h-[360px] w-60 overflow-y-auto" style={menu.at}>
      {children}
    </Popover>
  );
}

const Sep = () => <div className="mx-1 my-1 h-px bg-white/8" />;
const tick = (on: boolean) => (on ? <Check size={14} className="text-fg-2" /> : undefined);

function TrackPicker({ ps }: { ps: PlayerStatus }) {
  const scene = useApp((s) => s.scene);
  const track = useCurves((s) => s.track);
  const menu = useMenu();
  const color = (name: string, i: number) => actorColor(scene, scene?.actors.find((a) => a.name === name)?.id ?? -1, i);
  const i = Math.min(track, ps.tracks.length - 1);
  const cur = ps.tracks[i];
  if (!cur) return null;
  return (
    <div className="ml-auto min-w-0">
      <MenuButton menu={menu} className="text-xs text-fg-2">
        <span className="size-1.5 shrink-0 rounded-full" style={{ background: color(cur.name, i) }} />
        <span className="truncate">{cur.name}</span>
      </MenuButton>
      <MenuList menu={menu}>
        {ps.tracks.map((t, k) => (
          <PopItem
            key={k}
            icon={<span className="size-1.5 rounded-full" style={{ background: color(t.name, k) }} />}
            right={tick(k === i)}
            onClick={() => (menu.close(), useCurves.setState({ track: k }))}
          >
            {t.name}
          </PopItem>
        ))}
      </MenuList>
    </div>
  );
}

// ---------------------------------------------------------------------------------------
// 커브 레인
// ---------------------------------------------------------------------------------------

export interface CurveViewProps {
  ps: PlayerStatus;
  range: [number, number] | null;
  /// 플롯 영역 너비와 좌우 여백. 눈금자와 같은 x축을 쓴다
  width: number;
  pad: number;
  grid: number[];
  scrub: {
    onPointerDown(e: React.PointerEvent<HTMLDivElement>): void;
    onPointerMove(e: React.PointerEvent<HTMLDivElement>): void;
    onPointerUp(e: React.PointerEvent<HTMLDivElement>): void;
  };
  headWidth: number;
}

export function CurveView(p: CurveViewProps) {
  const ui = useCurves();
  const { ps, width } = p;
  const [data, setData] = useState<Curves | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const track = Math.max(0, Math.min(ui.track, ps.tracks.length - 1));
  const list = useMemo(() => lanes(ui, data), [ui, data]);
  const channels = list.flatMap((l) => l.chans.map((c) => c.id)).join("|");
  const buckets = Math.min(3000, Math.max(200, Math.ceil(width / 200) * 200));

  useEffect(() => {
    let dead = false;
    const t = setTimeout(() => {
      api.takeCurves(ps.path, track, channels ? channels.split("|") : [], buckets).then(
        (d) => !dead && (setData(d), setErr(null)),
        (e) => !dead && setErr(errText(e)),
      );
    }, 80);
    return () => {
      dead = true;
      clearTimeout(t);
    };
  }, [ps.path, track, channels, buckets]);

  // 테이크에 없는 본을 골랐으면 있는 본으로
  useEffect(() => {
    if (!data || data.bones.length === 0 || data.bones.includes(ui.bone)) return;
    useCurves.setState({ bone: ["Head", "Hips"].find((b) => data.bones.includes(b)) ?? data.bones[0] });
  }, [data, ui.bone]);

  const span = Math.max(1, ps.end_ms - ps.start_ms);
  const inner = Math.max(1, width - p.pad * 2);
  const xOf = (t: number) => p.pad + ((t - ps.start_ms) / span) * inner;
  const tAt = (x: number) => ps.start_ms + Math.min(1, Math.max(0, (x - p.pad) / inner)) * span;
  const readAt = hover ?? ps.position_ms;

  const handlers = {
    ...p.scrub,
    onPointerMove: (e: React.PointerEvent<HTMLDivElement>) => {
      p.scrub.onPointerMove(e);
      setHover(tAt(e.clientX - e.currentTarget.getBoundingClientRect().left));
    },
    onPointerLeave: () => setHover(null),
  };

  if (list.length === 0)
    return (
      <div className="flex h-24 items-center border-t border-line px-5 text-sm text-fg-3">
        {data?.track ?? "이 트랙"}에는 그릴 바디나 표정 값이 없어요.
      </div>
    );

  return (
    <div className="[scrollbar-gutter:stable] overflow-y-auto">
      {list.map((lane) => (
        <div key={lane.key} className="flex border-t border-line" style={{ height: laneH(lane) }}>
          <LaneHead lane={lane} data={data} at={readAt} width={p.headWidth} />
          <div {...handlers} className="relative min-w-0 flex-1 cursor-pointer overflow-hidden bg-well">
            <Plot lane={lane} data={data} hidden={ui.hidden} width={width} height={laneH(lane) - 1} view={[ps.start_ms, ps.end_ms, p.pad]} grid={p.grid} />
            {p.range && (
              <span className="pointer-events-none absolute inset-y-0 bg-white/[0.05]" style={{ left: xOf(p.range[0]), width: Math.max(1, xOf(p.range[1]) - xOf(p.range[0])) }} />
            )}
            {!data && !err && <span className="absolute inset-0 flex items-center justify-center text-xs text-fg-4">커브를 읽는 중이에요</span>}
            {err && <span className="absolute inset-0 flex items-center justify-center px-6 text-xs text-err">{err}</span>}
            {hover != null && <span className="pointer-events-none absolute top-0 bottom-0 w-px bg-white/25" style={{ left: xOf(hover) }} />}
            <span className="pointer-events-none absolute top-0 bottom-0 w-px bg-fg" style={{ left: xOf(ps.position_ms) }} />
          </div>
        </div>
      ))}
    </div>
  );
}

/// 버킷 가운데 값. 비어 있으면 가까운 버킷에서 찾는다.
function valueAt(d: Curves, id: string, t: number): number | null {
  const s = d.series.find((x) => x.id === id);
  if (!s || s.min.length === 0) return null;
  const i = Math.min(s.min.length - 1, Math.max(0, Math.floor((t - d.start_ms) / d.bucket_ms)));
  for (let k = 0; k < 8; k++) {
    for (const j of [i - k, i + k]) {
      const lo = s.min[j];
      const hi = s.max[j];
      if (lo != null && hi != null) return (lo + hi) / 2;
    }
  }
  return null;
}

function LaneHead({ lane, data, at, width }: { lane: Lane; data: Curves | null; at: number; width: number }) {
  const hidden = useCurves((s) => s.hidden);
  const toggle = (id: string) => useCurves.setState({ hidden: hidden.includes(id) ? hidden.filter((h) => h !== id) : [...hidden, id] });
  return (
    <div style={{ width }} className="shrink-0 border-r border-line px-3 pt-2">
      <div className="flex h-5 items-center gap-1.5 text-sm">
        <LaneTitle lane={lane} data={data} />
        <span className="ml-auto shrink-0 text-xs text-fg-4">{lane.unit}</span>
      </div>
      <div className="mt-1 space-y-px">
        {lane.chans.map((c) => {
          const off = hidden.includes(c.id);
          const v = data && !off ? valueAt(data, c.id, at) : null;
          return (
            <button
              key={c.id}
              title={`${c.title ?? c.label} ${off ? "보이기" : "숨기기"}`}
              aria-pressed={!off}
              onClick={() => toggle(c.id)}
              className={cx("flex h-4 w-full min-w-0 items-center gap-2 text-xs", off ? "text-fg-4" : "text-fg-3 hover:text-fg-2")}
            >
              <span className="h-[2px] w-2.5 shrink-0 rounded-full" style={{ background: off ? "var(--color-fg-4)" : c.color }} />
              <span className="min-w-0 truncate">{c.label}</span>
              <span className="num ml-auto text-fg-2">{v == null ? "" : v.toFixed(lane.digits)}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}

function LaneTitle({ lane, data }: { lane: Lane; data: Curves | null }) {
  const ui = useCurves();
  const menu = useMenu();
  if (lane.key === "pos")
    return (
      <>
        <span className="font-medium text-fg">Hips</span>
        <span className="text-fg-3">위치</span>
      </>
    );
  if (lane.key === "rot") {
    const bones = data?.bones ?? [];
    const key = KEY_BONES.filter((b) => bones.includes(b));
    const rest = bones.filter((b) => !KEY_BONES.includes(b));
    const pick = (b: string) => (menu.close(), useCurves.setState({ bone: b }));
    return (
      <>
        <MenuButton menu={menu} className="font-medium text-fg">
          <span className="truncate">{ui.bone}</span>
        </MenuButton>
        <span className="shrink-0 text-fg-3">회전</span>
        <MenuList menu={menu}>
          <PopItem right={tick(ui.rot === "euler")} onClick={() => (menu.close(), useCurves.setState({ rot: "euler" }))}>
            오일러 각 (도)
          </PopItem>
          <PopItem right={tick(ui.rot === "quat")} onClick={() => (menu.close(), useCurves.setState({ rot: "quat" }))}>
            쿼터니언 성분
          </PopItem>
          {key.length > 0 && <Sep />}
          {key.map((b) => (
            <PopItem key={b} right={tick(b === ui.bone)} onClick={() => pick(b)}>
              {b}
            </PopItem>
          ))}
          {rest.length > 0 && <Sep />}
          {rest.map((b) => (
            <PopItem key={b} right={tick(b === ui.bone)} onClick={() => pick(b)}>
              {b}
            </PopItem>
          ))}
        </MenuList>
      </>
    );
  }
  const blends = data?.blendshapes ?? [];
  const groups = FACE_GROUPS.filter(([, , names]) => names.some((n) => blends.includes(n)));
  const label = FACE_GROUPS.find(([k]) => k === ui.face)?.[1] ?? ui.face.slice(2);
  const pick = (k: string) => (menu.close(), useCurves.setState({ face: k }));
  return (
    <>
      <MenuButton menu={menu} className="font-medium text-fg">
        <span className="truncate">{label}</span>
      </MenuButton>
      <span className="shrink-0 text-fg-3">표정</span>
      <MenuList menu={menu}>
        {groups.map(([k, l, names]) => (
          <PopItem key={k} right={tick(k === ui.face)} onClick={() => pick(k)}>
            {l} <span className="text-hint">{names.filter((n) => blends.includes(n)).length}개</span>
          </PopItem>
        ))}
        {groups.length > 0 && blends.length > 0 && <Sep />}
        {blends.map((n) => (
          <PopItem key={n} right={tick(`b:${n}` === ui.face)} onClick={() => pick(`b:${n}`)}>
            {n}
          </PopItem>
        ))}
      </MenuList>
    </>
  );
}

function niceStep(span: number, count: number) {
  const raw = span / count;
  const p = 10 ** Math.floor(Math.log10(raw));
  const m = raw / p;
  return (m < 1.5 ? 1 : m < 3 ? 2 : m < 7 ? 5 : 10) * p;
}

function Plot({
  lane,
  data,
  hidden,
  width,
  height,
  view,
  grid,
}: {
  lane: Lane;
  data: Curves | null;
  hidden: string[];
  width: number;
  height: number;
  view: [number, number, number];
  grid: number[];
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  const series = useMemo(
    () =>
      data
        ? lane.chans
            .filter((c) => !hidden.includes(c.id))
            .flatMap((c) => {
              const s = data.series.find((x) => x.id === c.id);
              return s ? [{ c, s }] : [];
            })
        : [],
    [data, lane, hidden],
  );

  // y 범위: 보이는 채널 전체, 위아래 여유 8%
  const [lo, hi] = useMemo(() => {
    let [lo, hi] = lane.fixed ?? [Infinity, -Infinity];
    if (!lane.fixed)
      for (const { s } of series) {
        for (const v of s.min) if (v != null && v < lo) lo = v;
        for (const v of s.max) if (v != null && v > hi) hi = v;
      }
    if (!Number.isFinite(lo) || !Number.isFinite(hi)) [lo, hi] = [0, 1];
    if (hi - lo < 1e-6) [lo, hi] = [lo - (Math.abs(lo) * 0.1 || 0.5), hi + (Math.abs(hi) * 0.1 || 0.5)];
    if (!lane.fixed) [lo, hi] = [lo - (hi - lo) * 0.08, hi + (hi - lo) * 0.08];
    return [lo, hi];
  }, [series, lane]);
  const step = niceStep(hi - lo, 2);
  const ticks: number[] = [];
  for (let v = Math.ceil(lo / step) * step; v <= hi + 1e-9 && ticks.length < 8; v += step) ticks.push(Math.abs(v) < step * 1e-6 ? 0 : v);
  const T = 7;
  const B = 7;
  const yOf = (v: number) => T + (1 - (v - lo) / (hi - lo)) * (height - T - B);
  const dec = Math.max(0, Math.min(4, -Math.floor(Math.log10(step) + 1e-9)));

  const key = `${width}|${height}|${view.join(",")}|${lo}|${hi}|${grid.length}|${grid[0] ?? 0}|${grid[1] ?? 0}`;
  useEffect(() => {
    const cv = ref.current;
    if (!cv || width <= 0) return;
    const dpr = window.devicePixelRatio || 1;
    cv.width = Math.round(width * dpr);
    cv.height = Math.round(height * dpr);
    const g = cv.getContext("2d");
    if (!g) return;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, width, height);
    const [start, end, pad] = view;
    const span = Math.max(1, end - start);
    const inner = Math.max(1, width - pad * 2);
    const xOf = (t: number) => pad + ((t - start) / span) * inner;

    // 눈금자와 같은 세로선, 값 눈금 가로선
    g.lineWidth = 1;
    g.strokeStyle = "rgba(255,255,255,0.035)";
    g.beginPath();
    for (const t of grid) {
      const x = Math.round(xOf(t)) + 0.5;
      g.moveTo(x, 0);
      g.lineTo(x, height);
    }
    g.stroke();
    for (const v of ticks) {
      const y = Math.round(yOf(v)) + 0.5;
      g.strokeStyle = v === 0 ? "rgba(255,255,255,0.14)" : "rgba(255,255,255,0.06)";
      g.beginPath();
      g.moveTo(0, y);
      g.lineTo(width, y);
      g.stroke();
    }

    // 버킷마다 min과 max를 세로로 잇는다. 직전 점에 가까운 쪽부터 그려야 선이 꼬이지 않는다
    if (!data) return;
    g.lineWidth = 1.25;
    g.lineJoin = "round";
    for (const { c, s } of series) {
      g.strokeStyle = c.color;
      g.beginPath();
      let last: number | null = null;
      for (let i = 0; i < s.min.length; i++) {
        const a = s.min[i];
        const b = s.max[i];
        if (a == null || b == null) continue;
        const x = xOf(data.start_ms + (i + 0.5) * data.bucket_ms);
        let [y1, y2] = [yOf(a), yOf(b)];
        if (last != null && Math.abs(last - y2) < Math.abs(last - y1)) [y1, y2] = [y2, y1];
        if (last == null) g.moveTo(x, y1);
        else g.lineTo(x, y1);
        if (y2 !== y1) g.lineTo(x, y2);
        last = y2;
      }
      g.stroke();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, data, series]);

  return (
    <>
      <canvas ref={ref} className="pointer-events-none absolute top-0 left-0" style={{ width, height }} />
      {ticks.map((v) => {
        const y = yOf(v);
        return y > 12 && y < height - 4 ? (
          <span key={v} className="num pointer-events-none absolute left-1.5 text-[10px] leading-none text-fg-4" style={{ top: y - 11 }}>
            {v.toFixed(dec)}
          </span>
        ) : null;
      })}
    </>
  );
}
