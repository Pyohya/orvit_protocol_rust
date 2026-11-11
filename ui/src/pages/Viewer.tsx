// 3D 뷰. 액터마다 지금 보내는 포즈를 그린다

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { Canvas, useFrame, useThree } from "@react-three/fiber";
import { Billboard, Line } from "@react-three/drei";
import { BufferAttribute, BufferGeometry, Mesh, OrthographicCamera, PerspectiveCamera, PlaneGeometry, Quaternion, Spherical, Vector3 } from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { Check, ChevronDown, RotateCcw } from "lucide-react";
import { useApp } from "../lib/store";
import { cx, IconButton } from "../components/ui";
import { Menu } from "../screens/Hub";
import type { ActorTelemetry, Telemetry } from "../lib/types";
import { actorColor, Swatch } from "./actors-parts";
import { gridMaterial, jointMaterial, TOKENS } from "./viewer-gl";
import { type Figure, Figures, FloorMarks, StageLights } from "./stage-figure";

type View = "free" | "front" | "side" | "top";
type Vec3 = [number, number, number];

const VIEWS: { v: View; label: string; key: string; hud: string }[] = [
  { v: "free", label: "자유", key: "1", hud: "원근 · 자유" },
  { v: "front", label: "정면", key: "2", hud: "직교 · 정면" },
  { v: "side", label: "측면", key: "3", hud: "직교 · 측면" },
  { v: "top", label: "위", key: "4", hud: "직교 · 위" },
];

// 직교 시점 각도 (theta, phi)
const ORTHO: Record<Exclude<View, "free">, [number, number]> = {
  front: [0, Math.PI / 2],
  side: [-Math.PI / 2, Math.PI / 2],
  top: [0, 1e-4],
};
const HOME = { yaw: 0.5, pitch: 0.28, distance: 4.2, target: new Vector3(0, 0.9, 0) };
// 개요에 넣는 작은 무대는 조금 멀리서 낮게 본다
const HOME_SMALL = { yaw: 0.4, pitch: 0.13, distance: 4.3, target: new Vector3(0, 0.9, 0) };
type Home = typeof HOME;
const FOV = 40;

// Unity는 왼손 좌표계(+Z 앞). Z를 뒤집어야 화면 오른쪽이 +X
const p3 = (v: Vec3): Vec3 => [v[0], v[1], -v[2]];

interface Display {
  /** 사람 모형. 끄면 뼈대 선만 */
  model: boolean;
  grid: boolean;
  names: boolean;
  fingers: boolean;
  props: boolean;
}

interface Goal {
  theta: number;
  phi: number;
  radius: number;
  target: Vector3;
}

// 카메라와 컨트롤은 React 밖에 둔다. 페이지를 옮겨도 시점이 남고, 돌리는 중에 리렌더가 없다
interface Rig {
  view: View;
  persp: PerspectiveCamera;
  ortho: OrthographicCamera;
  target: Vector3;
  controls: OrbitControls | null;
  /** 사용자가 끌고 있는 중 */
  busy: boolean;
  goal: Goal | null;
  free: { pos: Vector3; target: Vector3 };
}

function makeRig(home: Home): Rig {
  const persp = new PerspectiveCamera(FOV, 1, 0.05, 400);
  persp.position.copy(home.target).add(new Vector3().setFromSphericalCoords(home.distance, Math.PI / 2 - home.pitch, -home.yaw));
  const ortho = new OrthographicCamera(-1, 1, 1, -1, -400, 400);
  return { view: "free", persp, ortho, target: home.target.clone(), controls: null, busy: false, goal: null, free: { pos: persp.position.clone(), target: home.target.clone() } };
}

const homeGoal = (home: Home): Goal => ({ theta: -home.yaw, phi: Math.PI / 2 - home.pitch, radius: home.distance, target: home.target.clone() });

// 페이지 전환 후에도 유지. 3D 뷰와 개요의 무대는 시점을 따로 갖는다
let savedRig: Rig | null = null;
let savedSmallRig: Rig | null = null;
let lastDisplay: Display = { model: true, grid: true, names: true, fingers: true, props: true };
const SMALL_DISPLAY: Display = { model: true, grid: true, names: true, fingers: true, props: true };

export default function Viewer() {
  return <Stage />;
}

// small: 개요에 넣는 무대. 도구 막대와 단축키 없이 움직임만 보여 주고, 시점이 액터들을 따라간다
export function Stage({ small = false, selected = null }: { small?: boolean; selected?: number | null }) {
  const tel = useApp((s) => s.tel);
  const scene = useApp((s) => s.scene);
  const home = small ? HOME_SMALL : HOME;
  const rig = useMemo(() => (small ? (savedSmallRig ??= makeRig(HOME_SMALL)) : (savedRig ??= makeRig(HOME))), [small]);
  // 화면은 새 데이터가 오거나 시점이 바뀔 때만 다시 그린다. kick은 캔버스 밖에서 한 번 더 그리게 하는 손잡이
  const kick = useRef<() => void>(() => {});
  const [view, setView] = useState<View>(rig.view);
  const [display, setDisplayState] = useState<Display>(lastDisplay);
  const [menu, setMenu] = useState(false);
  const gizmo = useRef<SVGSVGElement>(null);
  const fps = useRef<HTMLSpanElement>(null);
  const tagLayer = useRef<HTMLDivElement>(null);
  const tagAt = useRef(new Map<string, Vec3>());

  // 작은 무대는 표시 설정과 상관없이 모형, 격자, 이름을 보여 준다
  const show = small ? SMALL_DISPLAY : display;

  const setDisplay = (patch: Partial<Display>) => {
    lastDisplay = { ...display, ...patch };
    setDisplayState(lastDisplay);
  };

  const resetCamera = () => {
    setView("free");
    rig.goal = homeGoal(home);
    kick.current();
  };

  // 액터 한 명을 화면 가운데로
  const frame = (a: ActorTelemetry) => {
    const h = a.skeleton?.hips;
    const c = rig.controls;
    if (!h || !c) return;
    const to = new Vector3(h[0], 0.95, -h[2]);
    if (rig.view === "free") {
      const s = new Spherical().setFromVector3(rig.persp.position.clone().sub(c.target));
      rig.goal = { theta: s.theta, phi: s.phi, radius: Math.min(s.radius, 3.4), target: to };
    } else {
      const d = to.sub(c.target);
      c.target.add(d);
      rig.ortho.position.add(d);
    }
    kick.current();
  };

  // OrbitControls는 document에 keydown을 걸어 두는데, 캔버스가 문서에서 떨어진 뒤에 끊으면 그걸 못 지운다.
  // 그러면 3D 뷰를 열 때마다 캔버스와 화면 전체가 메모리에 남아서, 떨어지기 전에 여기서 끊는다
  useLayoutEffect(() => () => rig.controls?.disconnect(), [rig]);

  const recenter = () => {
    const c = rig.controls;
    if (!c) return;
    if (rig.view === "free") {
      const s = new Spherical().setFromVector3(rig.persp.position.clone().sub(c.target));
      rig.goal = { theta: s.theta, phi: s.phi, radius: s.radius, target: HOME.target.clone() };
    } else {
      const d = HOME.target.clone().sub(c.target);
      c.target.add(d);
      rig.ortho.position.add(d);
    }
    kick.current();
  };

  useEffect(() => {
    if (small) return;
    const k = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
      const el = e.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable)) return;
      const hit = VIEWS.find((x) => x.key === e.key);
      if (hit) (setView(hit.v), kick.current());
      else if (e.key.toLowerCase() === "f") resetCamera();
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [small]);

  const shown = (tel?.actors ?? [])
    .map((a, i) => ({ a, color: actorColor(scene, a.id, i) }))
    .filter(({ a }) => a.skeleton && a.body_age_ms != null && a.body_age_ms <= 3000);
  const ortho = view !== "free";
  // 작은 무대는 액터들이 서 있는 곳의 가운데를 천천히 따라간다. 끄는 중에는 건드리지 않는다
  const cx0 = shown.length ? shown.reduce((n, { a }) => n + (a.skeleton!.hips?.[0] ?? 0), 0) / shown.length : 0;
  const cz0 = shown.length ? shown.reduce((n, { a }) => n - (a.skeleton!.hips?.[2] ?? 0), 0) / shown.length : 0;
  useEffect(() => {
    const c = rig.controls;
    if (!small || !c || rig.busy || !shown.length) return;
    if (Math.hypot(c.target.x - cx0, c.target.z - cz0) < 0.3) return;
    const s = new Spherical().setFromVector3(rig.persp.position.clone().sub(c.target));
    rig.goal = { theta: s.theta, phi: s.phi, radius: s.radius, target: new Vector3(cx0, c.target.y, cz0) };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [small, cx0, cz0]);
  const figures: Figure[] = shown.map(({ a, color }) => ({ key: a.id, skeleton: a.skeleton!, color, strong: selected != null && a.id === selected }));

  // 이름표 (액터 머리 위, 소품 옆)
  const tags: { key: string; at: Vec3; name: string; color?: string }[] = [];
  if (show.names) {
    for (const { a, color } of shown) {
      const sk = a.skeleton!;
      const head = sk.head ? p3(sk.head) : null;
      const base = head ?? (sk.hips ? p3(sk.hips) : null);
      if (!base) continue;
      const top = head ? head[1] + HEAD_LIFT + HEAD_R : base[1] + 0.6;
      tags.push({ key: `a${a.id}`, at: [base[0], top + 0.12, base[2]], name: a.name, color });
    }
  }
  if (show.props) {
    for (const p of tel?.props ?? []) {
      if (!p.tracked) continue;
      const at = p3(p.pos);
      tags.push({ key: `p${p.name}`, at: [at[0] + 0.06, at[1] + 0.06, at[2]], name: p.name });
    }
  }
  tagAt.current = new Map(tags.map((t) => [t.key, t.at]));

  return (
    <div className="relative min-h-0 flex-1 overflow-hidden bg-linear-to-b from-raised to-well" onDoubleClick={recenter}>
      <Canvas flat dpr={[1, 2]} frameloop="demand" gl={{ antialias: true, alpha: true }}>
        <Pulse kick={kick} stamp={tel} />
        <Director rig={rig} view={view} />
        <Meters gizmo={gizmo} fps={fps} />
        <Tags layer={tagLayer} at={tagAt} />
        {show.grid && <Grid rig={rig} view={view} />}
        {show.model ? (
          <>
            <StageLights />
            <FloorMarks figures={figures} />
            <Figures figures={figures} fingers={show.fingers} />
          </>
        ) : (
          shown.map(({ a, color }) => <ActorRig key={a.id} actor={a} color={color} fingers={show.fingers} />)
        )}
        {show.props && <Props props={tel?.props ?? []} />}
      </Canvas>

      <div ref={tagLayer} className="pointer-events-none absolute inset-0 overflow-hidden">
        {tags.map((t) => (
          <div key={t.key} data-tag={t.key} className="absolute top-0 left-0" style={HIDDEN}>
            {t.color ? (
              <div className="flex -translate-x-1/2 -translate-y-1/2 items-center gap-1.5 rounded-md border border-line-strong bg-menu px-1.5 py-px text-xs font-medium whitespace-nowrap text-fg">
                <Swatch color={t.color} />
                {t.name}
              </div>
            ) : (
              <div className="text-xs whitespace-nowrap text-fg-3">{t.name}</div>
            )}
          </div>
        ))}
      </div>

      {!small && (
        <div
          onDoubleClick={(e) => e.stopPropagation()}
          className="absolute top-3 left-3 z-10 w-[272px] rounded-xl border border-line-strong bg-menu p-1 shadow-medium"
        >
          <div className="flex h-7 items-center justify-between px-2 text-xs text-muted">
            <span>{VIEWS.find((x) => x.v === view)!.hud}</span>
            <span className="num">액터 {shown.length}</span>
          </div>
          {shown.map(({ a, color }) => (
            <button
              key={a.id}
              onClick={() => frame(a)}
              title="누르면 이 액터를 가운데로 가져와요"
              className="flex h-8 w-full items-center gap-2.5 rounded-lg px-2 text-left transition-colors duration-100 hover:bg-white/5"
            >
              <Swatch color={color} />
              <span className="min-w-0 flex-1 truncate text-sm font-medium text-fg">{a.name}</span>
              <span className="num shrink-0 text-xs text-fg-3">
                바디 {Math.round(a.body_hz)}
                {a.face_hz > 0.5 && ` · 얼굴 ${Math.round(a.face_hz)}`}
                {Math.max(...a.hand_hz) > 0.5 && ` · 손 ${Math.round(Math.max(...a.hand_hz))}`}
              </span>
            </button>
          ))}
        </div>
      )}

      {!small && <Toolbar view={view} onView={(v) => (setView(v), kick.current())} onReset={resetCamera} menu={menu} setMenu={setMenu} display={display} setDisplay={setDisplay} />}

      {shown.length === 0 && (
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-1.5 text-center">
          <div className="text-fg-3">수신 중인 바디 데이터가 없어요</div>
          {!small && <div className="text-sm text-desc">액터에 바디 입력을 연결하면 여기서 움직임을 볼 수 있어요</div>}
        </div>
      )}

      {!small && (
        <>
          <svg ref={gizmo} width={72} height={72} viewBox="0 0 72 72" className="pointer-events-none absolute bottom-3 left-3 z-10">
            <circle cx={36} cy={36} r={33} className="fill-frame/40 stroke-line-strong" strokeWidth={1} />
            {AXES.map((a) => (
              <g key={a.label} data-axis={a.label}>
                <line x1={36} y1={36} x2={36} y2={36} stroke={a.color} strokeWidth={a.neg ? 1 : 1.75} strokeOpacity={a.neg ? 0.45 : 1} strokeLinecap="round" />
                <circle cx={36} cy={36} r={a.neg ? 2.5 : 7} fill={a.neg ? "none" : a.color} stroke={a.color} strokeOpacity={a.neg ? 0.55 : 1} />
                {!a.neg && (
                  <text x={36} y={36} textAnchor="middle" dominantBaseline="central" className="fill-frame text-[9px] font-semibold">
                    {a.label}
                  </text>
                )}
              </g>
            ))}
          </svg>

          <div className="pointer-events-none absolute right-4 bottom-3 z-10 flex items-center gap-3 text-xs whitespace-nowrap text-fg-3">
            <span>{ortho ? "회전은 자유 시점(1)에서 · 오른쪽 드래그 이동 · 휠 확대" : "드래그 회전 · 오른쪽 드래그 이동 · 휠 확대 · 더블클릭 가운데로"}</span>
            {show.grid && (
              <span className="flex items-center gap-1.5 text-fg-3">
                <span className="h-1.5 w-4 border-x border-b border-fg-4" />
                격자 1 m · 10 cm
              </span>
            )}
            <span ref={fps} title="화면 갱신 속도" className="num w-16 text-right text-fg-3" />
          </div>
        </>
      )}
    </div>
  );
}

// Tags가 매 프레임 visibility를 바꾼다. 같은 객체를 줘야 리렌더 때 React가 다시 숨기지 않는다
const HIDDEN = { visibility: "hidden" } as const;

const AXES = [
  { label: "X", dir: new Vector3(1, 0, 0), color: TOKENS.axisX, neg: false },
  { label: "Y", dir: new Vector3(0, 1, 0), color: TOKENS.axisY, neg: false },
  // p3에서 뒤집었으니 Unity +Z(앞)가 three에선 -Z
  { label: "Z", dir: new Vector3(0, 0, -1), color: TOKENS.axisZ, neg: false },
  { label: "-X", dir: new Vector3(-1, 0, 0), color: TOKENS.axisX, neg: true },
  { label: "-Y", dir: new Vector3(0, -1, 0), color: TOKENS.axisY, neg: true },
  { label: "-Z", dir: new Vector3(0, 0, 1), color: TOKENS.axisZ, neg: true },
];

function Toolbar({
  view,
  onView,
  onReset,
  menu,
  setMenu,
  display,
  setDisplay,
}: {
  view: View;
  onView: (v: View) => void;
  onReset: () => void;
  menu: boolean;
  setMenu: (v: boolean) => void;
  display: Display;
  setDisplay: (p: Partial<Display>) => void;
}) {
  const opts: [keyof Display, string][] = [
    ["model", "사람 모형"],
    ["grid", "바닥 격자"],
    ["names", "액터 이름"],
    ["fingers", "손가락"],
    ["props", "소품"],
  ];
  return (
    <div
      onDoubleClick={(e) => e.stopPropagation()}
      className="absolute top-3 right-3 z-20 flex items-center gap-0.5 rounded-lg border border-line-strong bg-menu p-0.5 shadow-medium"
    >
      {VIEWS.map((x) => (
        <button
          key={x.v}
          onClick={() => onView(x.v)}
          title={`${x.label} (${x.key})`}
          className={cx(
            "flex h-7 items-center gap-1.5 rounded-md px-2.5 text-sm font-medium whitespace-nowrap transition-colors duration-100",
            view === x.v ? "bg-selected text-fg" : "text-muted hover:bg-white/5 hover:text-fg-2",
          )}
        >
          {x.label}
          <span className="num text-xs font-normal text-fg-4">{x.key}</span>
        </button>
      ))}
      <span className="mx-1 h-4 w-px bg-line-strong" />
      <div className="relative">
        <button
          onMouseDown={(e) => e.stopPropagation()}
          onClick={() => setMenu(!menu)}
          className={cx(
            "flex h-7 items-center gap-1 rounded-md pr-2 pl-2.5 text-sm font-medium whitespace-nowrap transition-colors",
            menu ? "bg-selected text-fg" : "text-muted hover:bg-white/5 hover:text-fg-2",
          )}
        >
          표시
          <ChevronDown size={14} className="text-fg-4" />
        </button>
        {menu && (
          <Menu align="right" onClose={() => setMenu(false)}>
            {opts.map(([k, label]) => (
              <button
                key={k}
                onClick={() => setDisplay({ [k]: !display[k] })}
                className="flex h-8 w-full items-center gap-2.5 rounded-lg px-2 text-left text-item hover:bg-menu-hi"
              >
                <span className="flex w-4 justify-center text-item">{display[k] && <Check size={15} />}</span>
                {label}
              </button>
            ))}
          </Menu>
        )}
      </div>
      <IconButton label="시점 초기화 (F)" onClick={onReset} className="size-7">
        <RotateCcw size={15} />
      </IconButton>
    </div>
  );
}

// 새 텔레메트리가 올 때마다 한 장 그린다. 인스턴스 행렬은 React 밖에서 바뀌어서 직접 알려야 한다
function Pulse({ kick, stamp }: { kick: RefObject<() => void>; stamp: unknown }) {
  const invalidate = useThree((s) => s.invalidate);
  useLayoutEffect(() => {
    kick.current = invalidate;
    return () => {
      kick.current = () => {};
    };
  }, [kick, invalidate]);
  useLayoutEffect(() => {
    invalidate();
  }, [stamp, invalidate]);
  return null;
}

// 자유 시점은 원근, 정면/측면/위는 직교 카메라
function Director({ rig, view }: { rig: Rig; view: View }) {
  const gl = useThree((s) => s.gl);
  const size = useThree((s) => s.size);
  const set = useThree((s) => s.set);
  const invalidate = useThree((s) => s.invalidate);

  // 아래 view effect보다 먼저 있어야 함
  useLayoutEffect(() => {
    const c = new OrbitControls(rig.persp, gl.domElement);
    c.enableDamping = true;
    c.dampingFactor = 0.14;
    c.rotateSpeed = 0.7;
    c.minDistance = 0.6;
    c.maxDistance = 40;
    c.minZoom = 8;
    c.maxZoom = 3000;
    c.target.copy(rig.target);
    c.addEventListener("start", () => ((rig.goal = null), (rig.busy = true)));
    c.addEventListener("end", () => (rig.busy = false));
    // 돌리는 동안과 감쇠가 끝날 때까지 계속 그린다
    c.addEventListener("change", () => invalidate());
    rig.controls = c;
    return () => {
      rig.target.copy(c.target);
      c.dispose();
      rig.controls = null;
      rig.busy = false;
    };
  }, [gl, rig, invalidate]);

  useLayoutEffect(() => {
    rig.persp.aspect = size.width / Math.max(1, size.height);
    rig.persp.updateProjectionMatrix();
    Object.assign(rig.ortho, { left: -size.width / 2, right: size.width / 2, top: size.height / 2, bottom: -size.height / 2 });
    rig.ortho.updateProjectionMatrix();
  }, [size, rig]);

  useLayoutEffect(() => {
    const c = rig.controls!;
    const { persp, ortho } = rig;
    if (view !== rig.view) {
      if (view === "free") {
        persp.position.copy(rig.free.pos);
        c.target.copy(rig.free.target);
      } else {
        if (rig.view === "free") {
          rig.free = { pos: persp.position.clone(), target: c.target.clone() };
          const d = persp.position.distanceTo(c.target);
          ortho.zoom = size.height / (2 * d * Math.tan(((FOV / 2) * Math.PI) / 180));
          ortho.updateProjectionMatrix();
        }
        const [theta, phi] = ORTHO[view];
        ortho.position.copy(c.target).add(new Vector3().setFromSphericalCoords(60, phi, theta));
      }
      rig.view = view;
    }
    const free = view === "free";
    c.object = free ? persp : ortho;
    c.enableRotate = free;
    c.minPolarAngle = free ? 0.05 : 0;
    c.maxPolarAngle = free ? 1.75 : Math.PI;
    c.update();
    set({ camera: free ? persp : ortho });
    invalidate();
  }, [view, rig, set, invalidate]);

  useFrame((_, dt) => {
    const c = rig.controls;
    if (!c) return;
    const g = rig.goal;
    if (g && rig.view === "free") {
      const cam = rig.persp;
      const s = new Spherical().setFromVector3(cam.position.clone().sub(c.target));
      const k = 1 - Math.exp(-Math.min(dt, 0.1) * 12);
      const dTheta = Math.atan2(Math.sin(g.theta - s.theta), Math.cos(g.theta - s.theta));
      const dPhi = g.phi - s.phi;
      const dR = g.radius - s.radius;
      s.theta += dTheta * k;
      s.phi += dPhi * k;
      s.radius += dR * k;
      c.target.lerp(g.target, k);
      if (Math.abs(dTheta) < 1e-3 && Math.abs(dPhi) < 1e-3 && Math.abs(dR) < 1e-3 && c.target.distanceTo(g.target) < 1e-3) {
        s.set(g.radius, g.phi, g.theta);
        c.target.copy(g.target);
        rig.goal = null;
      }
      cam.position.copy(c.target).add(new Vector3().setFromSpherical(s));
      invalidate();
    }
    c.update();
  });
  return null;
}

// 방향 기즈모, fps 표시. 매 프레임 DOM에 직접 쓴다
function Meters({ gizmo, fps }: { gizmo: RefObject<SVGSVGElement | null>; fps: RefObject<HTMLSpanElement | null> }) {
  const tmp = useMemo(() => ({ q: new Quaternion(), v: new Vector3(), frames: 0, since: 0 }), []);
  useFrame(({ camera, clock }) => {
    const svg = gizmo.current;
    if (svg) {
      tmp.q.copy(camera.quaternion).invert();
      const order: { g: SVGGElement; z: number }[] = [];
      for (const a of AXES) {
        const g = svg.querySelector<SVGGElement>(`[data-axis="${a.label}"]`);
        if (!g) continue;
        tmp.v.copy(a.dir).applyQuaternion(tmp.q);
        const x = 36 + tmp.v.x * 24;
        const y = 36 - tmp.v.y * 24;
        const [line, dot, text] = g.children as unknown as [SVGLineElement, SVGCircleElement, SVGTextElement | undefined];
        line.setAttribute("x2", x.toFixed(1));
        line.setAttribute("y2", y.toFixed(1));
        dot.setAttribute("cx", x.toFixed(1));
        dot.setAttribute("cy", y.toFixed(1));
        text?.setAttribute("x", x.toFixed(1));
        text?.setAttribute("y", y.toFixed(1));
        order.push({ g, z: tmp.v.z });
      }
      // 가까운 축이 위로
      order.sort((a, b) => a.z - b.z).forEach(({ g }) => svg.appendChild(g));
    }
    tmp.frames++;
    const t = clock.elapsedTime;
    if (t - tmp.since >= 0.5) {
      if (fps.current) fps.current.textContent = `렌더 ${Math.round(tmp.frames / (t - tmp.since))} fps`;
      tmp.frames = 0;
      tmp.since = t;
    }
  });
  return null;
}

// 이름표 위치. drei의 <Html>은 페이지를 떠날 때마다 removeChild 오류를 내서 DOM에 직접 쓴다
function Tags({ layer, at }: { layer: RefObject<HTMLDivElement | null>; at: RefObject<Map<string, Vec3>> }) {
  const v = useMemo(() => new Vector3(), []);
  useFrame(({ camera, size }) => {
    const el = layer.current;
    if (!el) return;
    for (const tag of el.children as HTMLCollectionOf<HTMLElement>) {
      const p = at.current.get(tag.dataset.tag ?? "");
      if (p) v.set(p[0], p[1], p[2]).project(camera);
      // 카메라 뒤쪽이면 숨김
      const on = !!p && v.z > -1 && v.z < 1;
      tag.style.visibility = on ? "visible" : "hidden";
      if (on) tag.style.transform = `translate3d(${(((v.x + 1) / 2) * size.width).toFixed(1)}px,${(((1 - v.y) / 2) * size.height).toFixed(1)}px,0)`;
    }
  });
  return null;
}

// 자유/위 시점은 바닥 격자, 정면/측면은 DCC 툴처럼 액터 뒤에 세운 격자
function Grid({ rig, view }: { rig: Rig; view: View }) {
  const mesh = useRef<Mesh>(null);
  const mat = useMemo(() => gridMaterial(), []);
  const geo = useMemo(() => new PlaneGeometry(1, 1), []);
  useEffect(
    () => () => {
      mat.dispose();
      geo.dispose();
    },
    [mat, geo],
  );
  useFrame(({ size }) => {
    const m = mesh.current;
    const c = rig.controls;
    if (!m || !c) return;
    const t = c.target;
    const mode = view === "front" ? 1 : view === "side" ? 2 : 0;
    if (mode === 0) {
      m.position.set(t.x, 0, t.z);
      m.rotation.set(-Math.PI / 2, 0, 0);
    } else if (mode === 1) {
      m.position.set(t.x, t.y, t.z - 40);
      m.rotation.set(0, 0, 0);
    } else {
      m.position.set(t.x + 40, t.y, t.z);
      m.rotation.set(0, -Math.PI / 2, 0);
    }
    const extent = view === "free" ? Math.max(12, rig.persp.position.distanceTo(t) * 5) : (Math.max(size.width, size.height) / rig.ortho.zoom) * 1.1;
    m.scale.setScalar(extent * 2.2);
    mat.uniforms.uMode.value = mode;
    mat.uniforms.uFade.value = extent;
    mat.uniforms.uCenter.value.set(mode === 2 ? t.z : t.x, mode === 0 ? t.z : t.y);
  });
  return <mesh ref={mesh} geometry={geo} material={mat} renderOrder={-1} />;
}

const HEAD_LIFT = 0.08;
const HEAD_R = 0.1;
const CIRCLE: Vec3[] = Array.from({ length: 41 }, (_, i) => {
  const t = (i / 40) * Math.PI * 2;
  return [Math.cos(t) * HEAD_R, Math.sin(t) * HEAD_R, 0];
});

function Joints({ points }: { points: Vec3[] }) {
  const gl = useThree((s) => s.gl);
  const geo = useMemo(() => new BufferGeometry(), []);
  // 모듈에 하나 두고 돌려 쓰면 안 됨. 렌더러가 material에 dispose 리스너를 걸어서,
  // 뷰를 열 때마다 예전 렌더러와 캔버스가 거기 매달려 남는다
  const mat = useMemo(() => jointMaterial(6), []);
  useEffect(
    () => () => {
      geo.dispose();
      mat.dispose();
    },
    [geo, mat],
  );
  useLayoutEffect(() => {
    geo.setAttribute("position", new BufferAttribute(new Float32Array(points.flat()), 3));
    geo.computeBoundingSphere();
    mat.uniforms.uSize.value = 6 * gl.getPixelRatio();
  }, [points, geo, mat, gl]);
  return <points geometry={geo} material={mat} renderOrder={3} />;
}

function ActorRig({ actor, color, fingers }: { actor: ActorTelemetry; color: string; fingers: boolean }) {
  const sk = actor.skeleton!;
  const body = sk.segments.filter((s) => !s.finger).flatMap((s) => [p3(s.from), p3(s.to)]);
  const hand = fingers ? sk.segments.filter((s) => s.finger).flatMap((s) => [p3(s.from), p3(s.to)]) : [];
  const head = sk.head ? p3(sk.head) : null;
  const hips = sk.hips ? p3(sk.hips) : null;
  return (
    <group>
      {body.length > 0 && <Line points={body} segments color={color} lineWidth={2.25} renderOrder={2} />}
      {hand.length > 0 && <Line points={hand} segments color={color} lineWidth={1.25} renderOrder={2} />}
      <Joints points={sk.joints.map(p3)} />
      {head && (
        <Billboard position={[head[0], head[1] + HEAD_LIFT, head[2]]}>
          <Line points={CIRCLE} color={color} lineWidth={2} renderOrder={2} />
        </Billboard>
      )}
      {hips && (
        <Line
          points={[
            [hips[0] - 0.07, 0.002, hips[2]],
            [hips[0] + 0.07, 0.002, hips[2]],
            [hips[0], 0.002, hips[2] - 0.07],
            [hips[0], 0.002, hips[2] + 0.07],
          ]}
          segments
          color={color}
          lineWidth={1.25}
          transparent
          opacity={0.6}
        />
      )}
    </group>
  );
}

const DIAMOND: Vec3[] = [
  [0, 0.04, 0],
  [0.04, 0, 0],
  [0, -0.04, 0],
  [-0.04, 0, 0],
  [0, 0.04, 0],
];

function Props({ props }: { props: Telemetry["props"] }) {
  return (
    <>
      {props
        .filter((p) => p.tracked)
        .map((p) => (
          <group key={p.name} position={p3(p.pos)}>
            <Billboard>
              <Line points={DIAMOND} color={TOKENS.fg3} lineWidth={1.5} />
            </Billboard>
          </group>
        ))}
    </>
  );
}
