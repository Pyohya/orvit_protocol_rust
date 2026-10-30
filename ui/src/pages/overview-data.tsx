// 개요 데이터: 슬롯별 소스, 레이트, 스파크라인 기록

import { useSyncExternalStore } from "react";
import { useApp } from "../lib/store";
import { DEVICES, discovered, rate } from "../lib/devices";
import { BACKEND_LABEL, type Actor, type Settings, type Telemetry } from "../lib/types";
import type { Health } from "../components/ui";

export type Slot = "body" | "face" | "left" | "right";

const FACE_DEVICE_BASE = 10_000;
const DEFAULT_PORT = 39539;

const gloveLeft = (a: Actor) => a.fingers_left ?? a.fingers;
const gloveRight = (a: Actor) => a.fingers_right ?? a.fingers;
const kind = (key: string) => DEVICES.find((d) => d.key === key)!;

// 슬롯 소스 이름 (없으면 null)
export function slotSource(a: Actor, slot: Slot, s: Settings, t: Telemetry | null): string | null {
  if (slot === "body") {
    const b = a.body;
    if (!b) return null;
    const dev = DEVICES.find((d) => d.backend === b.backend);
    const hit = dev ? discovered(dev, t).find((d) => d.id === b.id || (!!b.name && d.name === b.name)) : undefined;
    return hit?.name ?? (b.name || `${BACKEND_LABEL[b.backend]} #${b.id}`);
  }
  if (slot === "face") {
    const f = a.face;
    if (f == null) return null;
    return (
      s.face.devices.find((d) => d.id === f)?.alias ??
      s.vmc_in.listeners.find((l) => FACE_DEVICE_BASE + l.id === f)?.name ??
      `기기 #${f}`
    );
  }
  const g = slot === "left" ? gloveLeft(a) : gloveRight(a);
  if (g == null) return null;
  const name = discovered(kind("fingers"), t).find((d) => d.id === g)?.name;
  return name || `글러브 #${g}`;
}

// 바디 소스 출처 (이름 아래 줄)
export function bodyOrigin(a: Actor): string | null {
  return a.body ? BACKEND_LABEL[a.body.backend] : null;
}

export function slotRate(a: Actor, slot: Slot, t: Telemetry | null): number {
  const at = t?.actors.find((x) => x.id === a.id);
  if (!at) return 0;
  return slot === "body" ? at.body_hz : slot === "face" ? at.face_hz : slot === "left" ? at.hand_hz[0] : at.hand_hz[1];
}

// 수신 중 / 연결됐지만 조용함 / 미지정
export function slotHealth(a: Actor, slot: Slot, s: Settings, t: Telemetry | null): Health {
  if (slotSource(a, slot, s, t) == null) return "off";
  if (!a.enabled) return "off";
  return slotRate(a, slot, t) > 0.5 ? "live" : "waiting";
}

// 새 액터: id와 포트 모두 지금 최댓값 + 1
export function newActor(actors: Actor[]): Actor {
  const id = actors.reduce((m, a) => Math.max(m, a.id + 1), 0);
  const ports = actors.flatMap((a) => a.outputs.map((o) => o.port));
  const port = ports.length ? Math.min(65535, Math.max(...ports) + 1) : DEFAULT_PORT;
  return {
    id,
    name: `Actor ${id + 1}`,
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
  };
}

// 로컬 시간 14:03:27
export const hms = (secs: number) => {
  const d = new Date(secs * 1000);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
};

// 레이트 기록: 0.5초마다 샘플, 30초 보관. 첫 스파크라인이 뜰 때 시작해서 계속 돌기 때문에
// 페이지를 옮겨도 기록이 남는다

export const SAMPLE_MS = 500;
export const SAMPLES = 60;

const history = new Map<string, number[]>();
const listeners = new Set<() => void>();
let version = 0;
let timer: number | null = null;

function push(key: string, v: number) {
  let s = history.get(key);
  if (!s) history.set(key, (s = []));
  s.push(Number.isFinite(v) ? v : 0);
  if (s.length > SAMPLES) s.shift();
}

function sample() {
  const t = useApp.getState().tel;
  if (!t) return;
  push("pps", t.output_paused ? 0 : t.pps);
  for (const a of t.actors) {
    push(`${a.id}:body`, a.body_hz);
    push(`${a.id}:face`, a.face_hz);
    push(`${a.id}:left`, a.hand_hz[0]);
    push(`${a.id}:right`, a.hand_hz[1]);
  }
  for (const k of DEVICES) push(`dev:${k.key}`, rate(k, t));
  version++;
  listeners.forEach((l) => l());
}

function subscribe(l: () => void) {
  listeners.add(l);
  if (timer == null) timer = window.setInterval(sample, SAMPLE_MS);
  return () => void listeners.delete(l);
}

// 키: "pps", "<actor>:<slot>", "dev:<device>"
export function useHistory(key: string): number[] {
  useSyncExternalStore(subscribe, () => version);
  return history.get(key)?.slice() ?? [];
}
