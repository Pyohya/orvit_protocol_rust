// 액터 페이지. 왼쪽 목록, 가운데 매핑 그림, 오른쪽 출력/보정

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Check, Plus, Rotate3d, TriangleAlert, X } from "lucide-react";
import { PageHeader } from "../screens/Workspace";
import { useApp } from "../lib/store";
import { api } from "../lib/api";
import { hz, rateClass } from "../lib/format";
import { type Actor, type Backend, BACKEND_LABEL, type BodySource, type Settings, type Telemetry } from "../lib/types";
import { Button, cx, Field, type Health, IconButton, Input, NumberInput, Section, Segmented, Select, StatusDot, Switch } from "../components/ui";
import { ActorArt } from "../components/art";
import { actorColor, Popover, PopItem, Range, Swatch } from "./actors-parts";
import bodyImg from "../assets/body.png";

// 슬롯, 소스

type Src = { kind: "body"; body: BodySource } | { kind: "face"; id: number } | { kind: "glove"; id: number };
type Slot = "body" | "face" | "left" | "right";

const SLOT_META: Record<Slot, { title: string; letter: string; kind: Src["kind"] }> = {
  body: { title: "바디", letter: "B", kind: "body" },
  face: { title: "얼굴", letter: "F", kind: "face" },
  left: { title: "왼손", letter: "L", kind: "glove" },
  right: { title: "오른손", letter: "R", kind: "glove" },
};
const SLOTS: Slot[] = ["body", "face", "left", "right"];
const BACKENDS: Backend[] = ["chingmu", "optitrack", "vicon", "vmc_in"];

interface Source {
  key: string;
  src: Src;
  name: string;
  origin: string;
  hz: number;
}
interface Sources {
  body: Source[];
  face: Source[];
  glove: Source[];
}

const srcKey = (s: Src) => (s.kind === "body" ? `body:${s.body.backend}:${s.body.id}` : `${s.kind}:${s.id}`);

// VMC 입력도 얼굴 데이터가 와서 기기 id를 폰 뒤로 밀어 둔다
const faceDeviceId = (listener: number) => 10000 + listener;

const gloveLeft = (a: Actor) => a.fingers_left ?? a.fingers ?? null;
const gloveRight = (a: Actor) => a.fingers_right ?? a.fingers ?? null;

// 양손이 같은 장갑이면 fingers에 id 하나만
function setHands(a: Actor, left: number | null, right: number | null) {
  if (left === right) {
    a.fingers = left;
    a.fingers_left = null;
    a.fingers_right = null;
  } else {
    a.fingers = null;
    a.fingers_left = left;
    a.fingers_right = right;
  }
}

function assign(a: Actor, slot: Slot, s: Src) {
  if (slot === "body" && s.kind === "body") a.body = { ...s.body };
  else if (slot === "face" && s.kind === "face") a.face = s.id;
  else if (slot === "left" && s.kind === "glove") setHands(a, s.id, gloveRight(a));
  else if (slot === "right" && s.kind === "glove") setHands(a, gloveLeft(a), s.id);
}

function clear(a: Actor, slot: Slot) {
  if (slot === "body") a.body = null;
  else if (slot === "face") a.face = null;
  else if (slot === "left") setHands(a, null, gloveRight(a));
  else setHands(a, gloveLeft(a), null);
}

function uses(a: Actor, s: Src): boolean {
  if (s.kind === "body") return !!a.body && a.body.backend === s.body.backend && a.body.id === s.body.id;
  if (s.kind === "face") return a.face === s.id;
  return gloveLeft(a) === s.id || gloveRight(a) === s.id;
}

function assigned(a: Actor, slot: Slot): boolean {
  if (slot === "body") return !!a.body;
  if (slot === "face") return a.face != null;
  return (slot === "left" ? gloveLeft(a) : gloveRight(a)) != null;
}

function discovered(tel: Telemetry | null, kind: "subjects" | "gloves", backend?: Backend) {
  return tel?.discovered.find((d) => d.kind === kind && (backend ? d.backend === backend : true))?.items ?? [];
}

function buildSources(settings: Settings, tel: Telemetry | null): Sources {
  const body: Source[] = [];
  for (const b of BACKENDS) {
    for (const d of discovered(tel, "subjects", b)) {
      // 세션마다 id가 바뀌는 시스템이 있어서 이름도 저장
      const src: Src = { kind: "body", body: { backend: b, id: d.id, ...(b === "optitrack" || b === "vicon" ? { name: d.name } : {}) } };
      body.push({
        key: srcKey(src),
        src,
        name: d.name,
        origin: `${BACKEND_LABEL[b]} #${d.id}`,
        hz: tel?.subject_hz.find((r) => r.backend === b && r.id === d.id)?.hz ?? 0,
      });
    }
  }
  const face: Source[] = settings.face.devices.map((d) => {
    const src: Src = { kind: "face", id: d.id };
    return { key: srcKey(src), src, name: d.alias || `iPhone #${d.id}`, origin: `iPhone #${d.id}`, hz: tel?.face_hz[String(d.id)] ?? 0 };
  });
  for (const l of settings.vmc_in.listeners) {
    const src: Src = { kind: "face", id: faceDeviceId(l.id) };
    face.push({ key: srcKey(src), src, name: l.name, origin: `VMC 입력 :${l.port}`, hz: tel?.face_hz[String(faceDeviceId(l.id))] ?? 0 });
  }
  const glove: Source[] = [];
  for (const d of discovered(tel, "gloves")) {
    if (glove.some((g) => g.src.kind === "glove" && g.src.id === d.id)) continue;
    const src: Src = { kind: "glove", id: d.id };
    glove.push({
      key: srcKey(src),
      src,
      name: d.name || `글러브 #${d.id}`,
      origin: `글러브 #${d.id}`,
      hz: Math.max(0, ...(tel?.gloves.filter((g) => g.performer === d.id).map((g) => g.hz) ?? [])),
    });
  }
  return { body, face, glove };
}

// 슬롯에 연결된 소스 이름 (없으면 null)
function slotSource(settings: Settings, tel: Telemetry | null, a: Actor, slot: Slot): string | null {
  if (slot === "body") {
    const b = a.body;
    if (!b) return null;
    const d = discovered(tel, "subjects", b.backend).find((x) => x.id === b.id || (!!b.name && x.name === b.name));
    return d?.name ?? (b.name || `${BACKEND_LABEL[b.backend]} #${b.id}`);
  }
  if (slot === "face") {
    const f = a.face;
    if (f == null) return null;
    const dev = settings.face.devices.find((d) => d.id === f);
    if (dev) return dev.alias || `iPhone #${dev.id}`;
    return settings.vmc_in.listeners.find((l) => faceDeviceId(l.id) === f)?.name ?? `기기 #${f}`;
  }
  const g = slot === "left" ? gloveLeft(a) : gloveRight(a);
  if (g == null) return null;
  return discovered(tel, "gloves").find((d) => d.id === g)?.name || `글러브 #${g}`;
}

function slotRate(tel: Telemetry | null, slot: Slot, id: number): number {
  const t = tel?.actors.find((x) => x.id === id);
  if (!t) return 0;
  return slot === "body" ? t.body_hz : slot === "face" ? t.face_hz : t.hand_hz[slot === "left" ? 0 : 1];
}

function slotHealth(tel: Telemetry | null, a: Actor, slot: Slot): Health | null {
  if (!assigned(a, slot)) return null;
  if (!a.enabled) return "off";
  return slotRate(tel, slot, a.id) > 0.5 ? "live" : "waiting";
}

// 페이지

export default function Actors() {
  const scene = useApp((s) => s.scene);
  const settings = useApp((s) => s.settings);
  const tel = useApp((s) => s.tel);
  const focusActor = useApp((s) => s.focusActor);
  const editScene = useApp((s) => s.editScene);
  const [selected, setSelected] = useState<number | null>(focusActor);

  useEffect(() => {
    if (focusActor != null) setSelected(focusActor);
  }, [focusActor]);

  const sources = useMemo(() => (settings ? buildSources(settings, tel) : { body: [], face: [], glove: [] }), [settings, tel]);

  if (!scene || !settings) return <PageHeader title="액터" />;
  const actors = scene.actors;
  const id = actors.some((a) => a.id === selected) ? selected! : (actors[0]?.id ?? null);
  const actor = actors.find((a) => a.id === id) ?? null;

  const select = (n: number | null) => {
    setSelected(n);
    useApp.setState({ focusActor: n });
  };
  const add = () => {
    let newId = 0;
    editScene((s) => {
      newId = s.actors.reduce((m, a) => Math.max(m, a.id + 1), 0);
      const ports = s.actors.flatMap((a) => a.outputs.map((o) => o.port));
      const port = ports.length ? Math.min(65535, Math.max(...ports) + 1) : 39539;
      s.actors.push({
        id: newId,
        name: `Actor ${newId + 1}`,
        enabled: true,
        body: null,
        face: null,
        fingers: null,
        fingers_left: null,
        fingers_right: null,
        finger_model: "",
        finger_amplify: 1,
        thumb_amplify: null,
        face_amplify: 1,
        outputs: [{ port }],
      });
    });
    select(newId);
  };
  const edit = (f: (a: Actor) => void) =>
    id != null &&
    editScene((s) => {
      const a = s.actors.find((x) => x.id === id);
      if (a) f(a);
    });

  if (!actor || id == null) {
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <PageHeader title="액터" />
        <div className="flex flex-1 flex-col items-center justify-center pb-16 text-center">
          <ActorArt />
          <div className="mt-5 text-lg font-semibold text-fg-3">아직 액터가 없어요 (・ω・)</div>
          <p className="mt-2 max-w-sm text-sm text-desc">
            액터는 수신 앱 하나(포트)로 나가는 캐릭터 한 명이에요. 추가한 다음 바디, 얼굴, 글러브를 연결해 주세요.
          </p>
          <Button variant="primary" className="mt-6" icon={<Plus size={16} />} onClick={add}>
            액터 추가
          </Button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="액터" />
      <div className="flex min-h-0 flex-1 border-t border-line">
        <ActorList selected={id} onSelect={select} onAdd={add} />
        <div className="flex min-w-0 flex-1 flex-col">
          <Figure
            actor={actor}
            sources={sources}
            onAssign={(slot, src) => edit((x) => assign(x, slot, src))}
            onClear={(slot) => edit((x) => clear(x, slot))}
            onBothHands={(g) => edit((x) => setHands(x, g, g))}
            onManual={(body) => edit((x) => (x.body = body))}
          />
        </div>
        <Inspector key={id} actor={actor} edit={edit} onDelete={() => (editScene((s) => (s.actors = s.actors.filter((a) => a.id !== id))), select(null))} />
      </div>
    </div>
  );
}

// 액터 목록

const LETTER_CLASS: Record<Health, string> = { live: "text-ok", waiting: "text-warn", stale: "text-warn", error: "text-err", off: "text-fg-4" };

function ActorList({ selected, onSelect, onAdd }: { selected: number; onSelect(id: number): void; onAdd(): void }) {
  const scene = useApp((s) => s.scene)!;
  const settings = useApp((s) => s.settings)!;
  const tel = useApp((s) => s.tel);
  return (
    <aside className="flex w-[232px] shrink-0 flex-col border-r border-line">
      <div className="flex h-12 shrink-0 items-center justify-between pr-2 pl-5">
        <span className="text-sm font-medium text-muted">
          액터 <span className="num ml-1 text-fg-4">{scene.actors.length}</span>
        </span>
        <IconButton label="액터 추가" onClick={onAdd}>
          <Plus size={16} />
        </IconButton>
      </div>
      <div className="min-h-0 flex-1 space-y-0.5 overflow-y-auto px-2 pb-3">
        {scene.actors.map((a, i) => {
          const tip = SLOTS.map((sl) => `${SLOT_META[sl].title}: ${slotSource(settings, tel, a, sl) ?? "없음"}`).join("\n");
          const sel = a.id === selected;
          return (
            <button
              key={a.id}
              title={tip}
              onClick={() => onSelect(a.id)}
              className={cx("flex h-12 w-full items-center gap-3 rounded-lg px-3 text-left transition-colors", sel ? "bg-selected" : "hover:bg-hover")}
            >
              <Swatch color={actorColor(scene, a.id, i)} />
              <span className="min-w-0 flex-1">
                <span className={cx("block truncate", a.enabled ? "text-fg" : "text-fg-3")}>{a.name}</span>
                <span className="num block truncate text-xs text-fg-3">
                  {a.outputs[0] ? `:${a.outputs[0].port}` : "출력 없음"}
                  {!a.enabled && " · 꺼짐"}
                </span>
              </span>
              <span className="flex gap-1.5 text-xs font-semibold">
                {SLOTS.map((sl) => {
                  const h = slotHealth(tel, a, sl);
                  return (
                    <span key={sl} className={cx("w-2 text-center", h ? LETTER_CLASS[h] : "text-fg-4/45")}>
                      {SLOT_META[sl].letter}
                    </span>
                  );
                })}
              </span>
            </button>
          );
        })}
        <button onClick={onAdd} className="flex h-10 w-full items-center gap-2.5 rounded-lg px-3 text-sm text-fg-3 transition-colors hover:bg-hover hover:text-fg-2">
          <Plus size={15} /> 액터 추가
        </button>
      </div>
    </aside>
  );
}

// 매핑 그림

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

const SLOT_H = 60;

// w×h 안에서 그림, 슬롯 4개, 연결점 위치. 그림이 정면을 보고 있어서 왼손이 화면 오른쪽
function layout(w: number, h: number) {
  const imgH = Math.min(600, Math.max(220, h - 40));
  const img: Box = { w: imgH * 0.5, h: imgH, x: (w - imgH * 0.5) / 2, y: (h - imgH) / 2 };
  const slotW = Math.min(232, Math.max(168, (w - img.w) / 2 - 56));
  const leftX = Math.max(16, img.x - 40 - slotW);
  const rightX = Math.min(w - 16 - slotW, img.x + img.w + 40);
  const y = (f: number) => 20 + (h - 40 - SLOT_H) * f;
  const at = (fx: number, fy: number) => ({ x: img.x + img.w * fx, y: img.y + img.h * fy });
  const slots: Record<Slot, { box: Box; anchor: { x: number; y: number } }> = {
    face: { anchor: at(0.5, 0.075), box: { x: rightX, y: y(0.04), w: slotW, h: SLOT_H } },
    body: { anchor: at(0.5, 0.31), box: { x: leftX, y: y(0.27), w: slotW, h: SLOT_H } },
    left: { anchor: at(0.895, 0.53), box: { x: rightX, y: y(0.6), w: slotW, h: SLOT_H } },
    right: { anchor: at(0.105, 0.53), box: { x: leftX, y: y(0.6), w: slotW, h: SLOT_H } },
  };
  return { img, slots };
}

// 슬롯 -> 연결점 꺾은선 (모서리 둥글게)
function leader(fx: number, fy: number, tx: number, ty: number): string {
  const mx = (fx + tx) / 2;
  const dy = ty - fy;
  if (Math.abs(dy) < 1) return `M${fx},${fy} H${tx}`;
  const r = Math.min(10, Math.abs(dy) / 2, Math.abs(mx - fx));
  const sx = Math.sign(mx - fx) || 1;
  const sy = Math.sign(dy);
  const sx2 = Math.sign(tx - mx) || sx;
  return `M${fx},${fy} H${mx - sx * r} Q${mx},${fy} ${mx},${fy + sy * r} V${ty - sy * r} Q${mx},${ty} ${mx + sx2 * r},${ty} H${tx}`;
}

function Figure({
  actor,
  sources,
  onAssign,
  onClear,
  onBothHands,
  onManual,
}: {
  actor: Actor;
  sources: Sources;
  onAssign(slot: Slot, s: Src): void;
  onClear(slot: Slot): void;
  onBothHands(glove: number): void;
  onManual(body: BodySource): void;
}) {
  const scene = useApp((s) => s.scene)!;
  const settings = useApp((s) => s.settings)!;
  const tel = useApp((s) => s.tel);
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<{ w: number; h: number } | null>(null);
  const [menu, setMenu] = useState<Slot | null>(null);
  const [hover, setHover] = useState<Slot | null>(null);
  const color = actorColor(scene, actor.id);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setSize((cur) => (cur && cur.w === el.clientWidth && cur.h === el.clientHeight ? cur : { w: el.clientWidth, h: el.clientHeight }));
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Delete: 포인터 아래 슬롯 비우기
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key !== "Delete" || !hover || !assigned(actor, hover)) return;
      if ((e.target as HTMLElement)?.closest("input,textarea,select")) return;
      onClear(hover);
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [hover, actor, onClear]);

  const L = size ? layout(size.w, size.h) : null;
  const gl = gloveLeft(actor);
  const gr = gloveRight(actor);
  const oneHand = (gl == null) !== (gr == null) ? (gl ?? gr) : null;

  return (
    <div ref={ref} className="relative min-h-[360px] flex-1">
      {L && (
        <>
          <img
            src={bodyImg}
            alt=""
            draggable={false}
            className="pointer-events-none absolute opacity-40 select-none"
            style={{ left: L.img.x, top: L.img.y, width: L.img.w, height: L.img.h }}
          />
          <svg className="pointer-events-none absolute inset-0" width={size!.w} height={size!.h}>
            {SLOTS.map((slot) => {
              const { box, anchor } = L.slots[slot];
              const on = assigned(actor, slot);
              const fromLeft = box.x + box.w / 2 < anchor.x;
              const fx = fromLeft ? box.x + box.w : box.x;
              const fy = box.y + box.h / 2;
              const stroke = on ? color : "rgb(255 255 255 / 0.16)";
              return (
                <g key={slot}>
                  <path d={leader(fx, fy, anchor.x, anchor.y)} fill="none" stroke={stroke} strokeWidth={1.25} strokeDasharray={on ? undefined : "3 4"} />
                  <circle cx={anchor.x} cy={anchor.y} r={on ? 3.5 : 3} fill={on ? stroke : "var(--color-card)"} stroke={stroke} strokeWidth={1.25} />
                </g>
              );
            })}
          </svg>
          {SLOTS.map((slot) => (
            <SlotBox
              key={slot}
              slot={slot}
              box={L.slots[slot].box}
              actor={actor}
              name={slotSource(settings, tel, actor, slot)}
              rate={slotRate(tel, slot, actor.id)}
              health={slotHealth(tel, actor, slot)}
              list={sources[SLOT_META[slot].kind]}
              menuOpen={menu === slot}
              onMenu={(open) => setMenu(open ? slot : null)}
              onHover={(h) => setHover((cur) => (h ? slot : cur === slot ? null : cur))}
              onAssign={(s) => onAssign(slot, s)}
              onClear={() => onClear(slot)}
              onManual={slot === "body" ? onManual : undefined}
            />
          ))}
          {oneHand != null && (
            <div className="absolute bottom-4 left-1/2 -translate-x-1/2">
              <Button size="sm" variant="secondary" className="rounded-full px-3.5 shadow-pop" onClick={() => onBothHands(oneHand)}>
                양손에 같은 글러브
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

const NO_SOURCE: Record<Src["kind"], string> = {
  body: "감지된 바디가 없어요. 입력 장치에서 ChingMu, OptiTrack, Vicon 또는 VMC 입력을 켜 주세요.",
  face: "얼굴 기기가 없어요. 입력 장치의 iPhone 얼굴에서 기기를 추가해 주세요.",
  glove: "감지된 글러브가 없어요. Hand Engine의 OSC 출력을 확인해 주세요.",
};

// 슬롯 하나. 누르면 그 슬롯에 맞는 소스 목록이 뜬다
function SlotBox({
  slot,
  box,
  actor,
  name,
  rate,
  health,
  list,
  menuOpen,
  onMenu,
  onHover,
  onAssign,
  onClear,
  onManual,
}: {
  slot: Slot;
  box: Box;
  actor: Actor;
  name: string | null;
  rate: number;
  health: Health | null;
  list: Source[];
  menuOpen: boolean;
  onMenu(open: boolean): void;
  onHover(h: boolean): void;
  onAssign(s: Src): void;
  onClear(): void;
  /** 바디 슬롯만: 아직 안 들어오는 대상을 번호로 연결 */
  onManual?(body: BodySource): void;
}) {
  const scene = useApp((s) => s.scene)!;
  const ref = useRef<HTMLDivElement>(null);
  const meta = SLOT_META[slot];
  // 패널 밖으로 안 나가게 아래쪽은 위로, 오른쪽은 왼쪽으로 연다
  const up = slot === "left" || slot === "right";
  const onRight = slot === "face" || slot === "left";

  return (
    <div
      ref={ref}
      role="button"
      tabIndex={0}
      onClick={() => onMenu(!menuOpen)}
      onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onMenu(!menuOpen))}
      onMouseEnter={() => onHover(true)}
      onMouseLeave={() => onHover(false)}
      style={{ left: box.x, top: box.y, width: box.w, height: box.h }}
      className={cx(
        "group absolute cursor-pointer rounded-lg border px-3.5 py-2.5 transition-[background-color,border-color] duration-100 outline-none",
        "focus-visible:ring-2 focus-visible:ring-accent/40",
        name ? "border-line-strong bg-card hover:bg-raised" : "border-dashed border-white/15 hover:border-white/25 hover:bg-hover",
        menuOpen && "bg-raised",
      )}
    >
      <div className="flex h-4 items-center justify-between text-xs text-fg-3">
        <span>{meta.title}</span>
        {name && (
          <button
            title="연결 해제 (Delete)"
            aria-label="연결 해제"
            onClick={(e) => (e.stopPropagation(), onClear())}
            className="-mr-1.5 flex size-5 items-center justify-center rounded-md text-fg-3 opacity-0 transition-opacity group-hover:opacity-100 hover:bg-white/10 hover:text-fg-2"
          >
            <X size={13} />
          </button>
        )}
      </div>
      <div className="mt-1.5 flex h-5 items-center gap-2">
        {name ? (
          <>
            <StatusDot health={health ?? "off"} />
            <span className="min-w-0 flex-1 truncate text-fg">{name}</span>
            <span className={cx("num text-xs", rateClass(rate))}>{hz(rate)}</span>
          </>
        ) : (
          <span className="truncate text-fg-4">소스 지정…</span>
        )}
      </div>
      {menuOpen && (
        <Popover
          anchor={ref}
          onClose={() => onMenu(false)}
          className={cx("absolute w-[max(100%,340px)] cursor-default", onRight ? "right-0" : "left-0", up ? "bottom-full mb-1.5" : "top-full mt-1.5")}
        >
          <div className="px-2.5 pt-1.5 pb-1 text-xs text-muted">{meta.title} 소스</div>
          {list.length === 0 && <div className="px-2.5 pb-2 text-sm break-keep text-fg-3">{NO_SOURCE[meta.kind]}</div>}
          {list.map((s) => {
            const mine = slot === "left" ? gloveLeft(actor) === (s.src as { id: number }).id : slot === "right" ? gloveRight(actor) === (s.src as { id: number }).id : uses(actor, s.src);
            const others = scene.actors.filter((a) => a.id !== actor.id && uses(a, s.src)).map((a) => a.name);
            return (
              <PopItem
                key={s.key}
                icon={mine ? <Check size={14} className="text-accent" /> : <StatusDot health={s.hz > 0.5 ? "live" : "waiting"} />}
                onClick={() => (onAssign(s.src), onMenu(false))}
                right={
                  <span className="num max-w-[55%] truncate text-xs text-hint">
                    {s.hz > 0.5 && `${hz(s.hz)} · `}
                    {others.length ? `${others.join(", ")} 사용 중` : s.origin}
                  </span>
                }
              >
                {s.name}
              </PopItem>
            );
          })}
          {onManual && <ManualBody onPick={(b) => (onManual(b), onMenu(false))} />}
          {name && (
            <>
              <div className="mx-1 my-1 h-px bg-line" />
              <PopItem icon={<X size={14} />} danger onClick={() => (onClear(), onMenu(false))}>
                연결 해제
              </PopItem>
            </>
          )}
        </Popover>
      )}
    </div>
  );
}

// 아직 스트리밍하지 않는 서브젝트도 장치와 번호로 연결할 수 있게
function ManualBody({ onPick }: { onPick(b: BodySource): void }) {
  const [backend, setBackend] = useState<Backend>("chingmu");
  const [id, setId] = useState(0);
  return (
    // 슬롯 상자가 Enter와 Space로 목록을 여닫아서, 여기서 치는 키는 올려 보내지 않는다
    <div onKeyDown={(e) => e.stopPropagation()}>
      <div className="mx-1 my-1 h-px bg-line" />
      <div className="px-2.5 pt-1 pb-2">
        <div className="pb-1.5 text-xs text-muted">아직 안 들어오는 대상은 번호로 연결</div>
        <Segmented size="sm" value={backend} options={BACKENDS.map((b) => [b, BACKEND_LABEL[b]] as [Backend, string])} onChange={setBackend} />
        <div className="mt-2 flex items-center gap-2">
          <span className="text-sm text-hint">#</span>
          <NumberInput value={id} min={0} max={9999} onChange={setId} className="w-16" />
          <Button size="sm" onClick={() => onPick({ backend, id })}>
            바디에 연결
          </Button>
        </div>
      </div>
    </div>
  );
}

// 인스펙터

// 0~200% 배율 슬라이더
function Amp({ label, help, value, onChange }: { label: string; help?: string; value: number; onChange(v: number): void }) {
  return (
    <div className="py-2">
      <div className="flex items-baseline justify-between gap-3">
        <span className="text-fg">{label}</span>
        <span className="num text-sm text-fg-2">{Math.round(value * 100)}%</span>
      </div>
      {help && <div className="text-sm text-desc">{help}</div>}
      <Range label={label} value={value * 100} min={0} max={200} onChange={(v) => onChange(v / 100)} className="mt-3 mb-1 w-full" />
    </div>
  );
}

function Inspector({ actor, edit, onDelete }: { actor: Actor; edit(f: (a: Actor) => void): void; onDelete(): void }) {
  const scene = useApp((s) => s.scene)!;
  const settings = useApp((s) => s.settings)!;
  const issues = useApp((s) => s.issues);
  const tel = useApp((s) => s.tel);
  const setPage = useApp((s) => s.setPage);
  const [models, setModels] = useState<string[]>([]);
  const [confirm, setConfirm] = useState(false);

  useEffect(() => {
    api.listModels().then(setModels, () => setModels([]));
  }, []);

  const t = tel?.actors.find((x) => x.id === actor.id);
  const paused = tel?.output_paused ?? false;
  const sending = actor.enabled && !paused && (t?.frames_sent ?? 0) > 0 && ((t?.body_hz ?? 0) > 0 || (t?.face_hz ?? 0) > 0);
  const [health, status]: [Health, string] = !actor.enabled
    ? ["off", "꺼짐"]
    : paused
      ? ["waiting", "출력 일시정지됨"]
      : sending
        ? ["live", `보내는 중 · 프레임 ${t!.frames_sent.toLocaleString()}`]
        : ["waiting", "입력 대기"];
  const mine = issues.filter((i) => i.actor === actor.id);
  const defModel = settings.fingers.default_model || "없음";
  const modelOpts: [string, string][] = [["", `기본 (${defModel})`], ...models.map((m) => [m, m] as [string, string])];
  if (actor.finger_model && !models.includes(actor.finger_model)) modelOpts.push([actor.finger_model, `${actor.finger_model} (없음)`]);

  return (
    <aside className="w-[340px] shrink-0 overflow-y-auto border-l border-line">
      <div className="flex h-14 items-center gap-2.5 pr-3 pl-6">
        <Swatch color={actorColor(scene, actor.id)} />
        <h2 className="min-w-0 flex-1 truncate text-base font-semibold">{actor.name || "이름 없음"}</h2>
        <IconButton label="3D 뷰에서 보기" onClick={() => (useApp.setState({ focusActor: actor.id }), setPage("viewer"))}>
          <Rotate3d size={16} />
        </IconButton>
      </div>
      <div className="space-y-8 px-6 pt-2 pb-8">
        {mine.length > 0 && (
          <div className="space-y-1.5">
            {mine.map((i, n) => (
              <div key={n} className="flex gap-2.5 rounded-card bg-card shadow-card px-3 py-2 text-sm text-fg-2">
                <TriangleAlert size={15} className="mt-0.5 shrink-0 text-warn" />
                <span>{i.message}</span>
              </div>
            ))}
          </div>
        )}

        <Section title="액터">
          <div>
            <Field label="이름">
              <Input value={actor.name} onChange={(e) => edit((a) => (a.name = e.target.value))} placeholder="Actor" className="w-44" />
            </Field>
            <Field label="출력" help="끄면 매핑은 두고 보내지 않아요">
              <Switch checked={actor.enabled} onChange={(v) => edit((a) => (a.enabled = v))} label="출력" />
            </Field>
            <Field label="상태">
              <span className="flex items-center gap-2 text-sm text-fg-2">
                <StatusDot health={health} />
                <span className="num">{status}</span>
              </span>
            </Field>
          </div>
        </Section>

        <Section title="출력 대상" right={<span className="num text-xs text-fg-3">{actor.outputs.length}/5</span>}>
          <div className="space-y-2">
            {actor.outputs.map((o, i) => (
              <div key={i} className="flex items-center gap-1.5">
                <Input
                  value={o.host ?? ""}
                  placeholder={settings.output.target_host}
                  onChange={(e) =>
                    edit((a) => {
                      const h = e.target.value.trim();
                      if (h) a.outputs[i].host = h;
                      else delete a.outputs[i].host;
                    })
                  }
                  className="w-0 flex-1"
                />
                <span className="text-fg-4">:</span>
                <NumberInput value={o.port} min={1} max={65535} onChange={(v) => edit((a) => (a.outputs[i].port = v))} className="w-[72px]" />
                {i === 0 ? (
                  <span title="이 액터의 기본 출력이에요. 호스트를 비우면 설정의 기본 대상으로 보내요." className="w-8 text-center text-xs text-fg-3">
                    기본
                  </span>
                ) : (
                  <IconButton label="이 출력 삭제" onClick={() => edit((a) => a.outputs.splice(i, 1))}>
                    <X size={15} />
                  </IconButton>
                )}
              </div>
            ))}
            {actor.outputs.length < 5 && (
              <Button
                size="sm"
                variant="ghost"
                icon={<Plus size={14} />}
                className="-ml-2"
                onClick={() =>
                  edit((a) => {
                    const next = Math.min(65535, a.outputs.reduce((m, o) => Math.max(m, o.port), 39538) + 1);
                    a.outputs.push({ port: next });
                  })
                }
              >
                출력 추가
              </Button>
            )}
            <p className="text-xs text-desc">첫 번째 대상의 포트는 녹화와 재생에도 쓰여요.</p>
            {t && t.targets.length > 0 && (
              <p className="num truncate text-xs text-fg-3" title={t.targets.join(", ")}>
                지금 보내는 곳: {t.targets.join(", ")}
              </p>
            )}
          </div>
        </Section>

        <Section title="보정">
          <div>
            <Amp label="얼굴 증폭" help="블렌드셰이프 값에 곱해요" value={actor.face_amplify} onChange={(v) => edit((a) => (a.face_amplify = v))} />
            <Amp label="손가락 굽힘" help="손가락 회전에 곱해요" value={actor.finger_amplify} onChange={(v) => edit((a) => (a.finger_amplify = v))} />
            <Field label="엄지 따로" help="엄지만 다른 배율을 써요">
              <Switch
                label="엄지 따로"
                checked={actor.thumb_amplify != null}
                onChange={(v) => edit((a) => (a.thumb_amplify = v ? a.finger_amplify : null))}
              />
            </Field>
            {actor.thumb_amplify != null && (
              <Amp label="엄지 굽힘" value={actor.thumb_amplify} onChange={(v) => edit((a) => (a.thumb_amplify = v))} />
            )}
            <div className="pt-2">
              <div className="text-fg">손가락 모델</div>
              <div className="mb-2 text-sm text-desc">캐릭터별 리타겟 모델</div>
              <Select value={actor.finger_model} options={modelOpts} onChange={(v) => edit((a) => (a.finger_model = v))} className="w-full" />
            </div>
          </div>
        </Section>

        <div className="border-t border-line pt-6">
          {confirm ? (
            <div className="space-y-3">
              <p className="text-sm text-desc">'{actor.name}'의 매핑과 출력 설정이 사라져요. 되돌릴 수 없어요.</p>
              <div className="flex gap-2">
                <Button variant="danger" onClick={onDelete}>
                  삭제
                </Button>
                <Button variant="ghost" onClick={() => setConfirm(false)}>
                  취소
                </Button>
              </div>
            </div>
          ) : (
            <Button variant="danger" onClick={() => setConfirm(true)}>
              액터 삭제…
            </Button>
          )}
        </div>
      </div>
    </aside>
  );
}
