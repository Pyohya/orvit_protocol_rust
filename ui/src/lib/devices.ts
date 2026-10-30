// 입력 장치 6종과 설정/텔레메트리에서 상태 읽기

import type { Health } from "../components/ui";
import type { Backend, Discovered, Settings, Telemetry } from "./types";

export type DeviceKey = "chingmu" | "optitrack" | "vicon" | "face" | "fingers" | "vmc_in";

export interface DeviceKind {
  key: DeviceKey;
  name: string;
  protocol: string;
  group: "광학 바디" | "얼굴" | "글러브" | "네트워크 입력";
  noun: string;
  backend?: Backend;
}

export const DEVICES: DeviceKind[] = [
  { key: "chingmu", name: "ChingMu", protocol: "CMAvatar · VRPN", group: "광학 바디", noun: "퍼포머", backend: "chingmu" },
  { key: "optitrack", name: "OptiTrack", protocol: "Motive · NatNet", group: "광학 바디", noun: "퍼포머", backend: "optitrack" },
  { key: "vicon", name: "Vicon", protocol: "Shogun · DataStream", group: "광학 바디", noun: "서브젝트", backend: "vicon" },
  { key: "face", name: "iPhone 얼굴", protocol: "FaceMotion3D · iFacialMocap", group: "얼굴", noun: "기기" },
  { key: "fingers", name: "StretchSense 글러브", protocol: "Hand Engine · OSC", group: "글러브", noun: "글러브" },
  { key: "vmc_in", name: "VMC 입력", protocol: "VMC (OSC)", group: "네트워크 입력", noun: "입력", backend: "vmc_in" },
];

export function enabled(k: DeviceKey, s: Settings): boolean {
  return s[k].enabled;
}

export function rate(k: DeviceKind, t: Telemetry | null): number {
  if (!t) return 0;
  if (k.backend) return Math.max(0, ...t.subject_hz.filter((r) => r.backend === k.backend).map((r) => r.hz));
  if (k.key === "face") return Math.max(0, ...Object.entries(t.face_hz).filter(([id]) => Number(id) < 10000).map(([, v]) => v));
  if (k.key === "fingers") return Math.max(0, ...t.gloves.map((g) => g.hz));
  return 0;
}

export function discovered(k: DeviceKind, t: Telemetry | null): Discovered[] {
  if (!t) return [];
  const kind = k.key === "face" ? "face" : k.key === "fingers" ? "gloves" : "subjects";
  return t.discovered.find((d) => d.kind === kind && (k.backend ? d.backend === k.backend : true))?.items ?? [];
}

export function health(k: DeviceKind, s: Settings, t: Telemetry | null): Health {
  if (!enabled(k.key, s)) return "off";
  const src = t?.sources[k.key];
  if (src?.state === "error") return "error";
  if (rate(k, t) > 0.5) return "live";
  return "waiting";
}

export function statusText(k: DeviceKind, s: Settings, t: Telemetry | null): string {
  if (!enabled(k.key, s)) return "꺼짐";
  const src = t?.sources[k.key];
  if (src?.state === "error") return src.error ?? "오류";
  if (rate(k, t) > 0.5) return "수신 중";
  switch (src?.state) {
    case "connected":
      return "연결됨 · 데이터 대기";
    case "connecting":
      return "연결 중…";
    case "retrying":
      return "재연결 대기";
    default:
      return "시작 중…";
  }
}

export function address(k: DeviceKey, s: Settings): string {
  switch (k) {
    case "chingmu":
      return `${s.chingmu.server_ip}:${s.chingmu.port}`;
    case "optitrack":
      return s.optitrack.server_ip;
    case "vicon":
      return `${s.vicon.server_ip}:${s.vicon.port}`;
    case "face":
      return `수신 :${s.face.listen_port}`;
    case "fingers":
      return `수신 :${s.fingers.listen_port}`;
    case "vmc_in":
      return s.vmc_in.listeners.length ? `수신 ${s.vmc_in.listeners.map((l) => `:${l.port}`).join(" ")}` : "포트 없음";
  }
}

export function summary(s: Settings, t: Telemetry | null) {
  let live = 0;
  let on = 0;
  let worst: Health = "off";
  const rank: Record<Health, number> = { off: 0, live: 1, waiting: 2, stale: 3, error: 4 };
  for (const k of DEVICES) {
    if (!enabled(k.key, s)) continue;
    on++;
    const h = health(k, s, t);
    if (h === "live") live++;
    if (rank[h] > rank[worst]) worst = h;
  }
  return { live, on, worst };
}
