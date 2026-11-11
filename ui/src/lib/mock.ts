// Stand-in for the Rust side when the UI runs in a plain browser, so screens can be
// designed and reviewed without the app. Nothing here is used inside Tauri.
// `?demo` swaps in a three-performer studio setup for product screenshots.

import type { Account, License, LogLine, Scene, SceneSummary, Settings, Skeleton, Take, Telemetry } from "./types";
import { mockCurves } from "./mock-curves";

const now = () => Math.floor(Date.now() / 1000);
const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v));

const settings: Settings = {
  version: 1,
  output: { target_host: "127.0.0.1", max_datagram: 1400, send_status: true, send_root: false, mirror: false, max_body_rate: 0, max_face_rate: 0 },
  chingmu: {
    enabled: false, server: "cm_avatar", server_ip: "127.0.0.1", port: 3884, skeleton_port: 3883, fps: 60, dll_path: "",
    local_scale: null, discover_max_human: 8, fingers: false, dll_log: false,
    goldilocks: { enabled: false, mode: "auto", auto_left_arm: true, auto_right_arm: true, near_cm: 15, far_cm: 40, hysteresis_cm: 3, smooth_speed: 8, manual_left: 0, manual_right: 0, cross_human: false,
      snap_enabled: false, snap_enter_cm: 5, snap_exit_cm: 10, snap_strength: 0.8 },
  },
  optitrack: { enabled: false, server_ip: "127.0.0.1", local_ip: "", command_port: 1510, data_port: 1511, multicast: true, multicast_group: "239.255.42.99", fingers: true },
  vicon: { enabled: false, server_ip: "127.0.0.1", port: 801, dll_dir: "", stream_mode: "client_pull_pre_fetch", subject_filter: "", fingers: true },
  vmc_in: { enabled: true, listeners: [{ id: 0, name: "TestIn", port: 39600 }] },
  face: {
    enabled: true, listen_port: 49990,
    devices: [{ id: 1, ip: "", alias: "Phone", app: "passive", control_port: 49993, enabled: true }],
    processing: { smoothing: true, smoothing_factor: 0.5, spike_clamp: true, max_delta_per_frame: 0.3, deadzone: 0.02, mouth_deadzone: 0.02, brow_deadzone: 0.02, eye_deadzone: 0.02, clamp01: true, send_all: true },
  },
  fingers: { enabled: true, listen_port: 9410, default_model: "RAYNOS-chan-1.0.4-Studio.json" },
  props: { enabled: false, outputs: [{ port: 39550 }], props: [] },
  vrchat: { enabled: false, host: "127.0.0.1", port: 9000, actor: null },
  recording: { dir: "", fps: 60 },
  api: { enabled: true, port: 9989 },
  update: { auto_check: true, feed_url: "" },
};

let scene: Scene = {
  version: 1,
  name: "E2E",
  actors: [
    {
      id: 0, name: "Kim", enabled: true, body: { backend: "vmc_in", id: 0 }, face: 1, fingers: 3,
      fingers_left: null, fingers_right: null, finger_model: "", finger_amplify: 1, thumb_amplify: null, face_amplify: 1,
      outputs: [{ port: 39610 }],
    },
  ],
};

const SIGNED_OUT: Account = {
  email: null, last_email: null, signed_in_at: 0, licensed: false, license: null, activation_id: null,
  valid_until: null, checked_at: 0, offline: null, problem: null, machine_name: "STREAM-PC", site: "http://localhost:4321",
  verify_email: null,
};
let account: Account = { ...SIGNED_OUT };
// 이 계정의 라이선스. 키를 넣으면 생기고, 다른 PC 하나가 이미 쓰고 있다
let mockLicense: License | null = null;
const newLicense = (): License => ({
  id: "lic-1", key_hint: "****-****-****-4RWA", plan: "standard", seats: 2, status: "active", expires_at: null,
  activations: [{ id: "act-other", machine_name: "SUB-PC", activated_at: now() - 86400 * 40, last_seen_at: now() - 86400 * 3, this_machine: false }],
});
const activateHere = (): Account => {
  mockLicense ??= newLicense();
  if (!mockLicense.activations.some((x) => x.this_machine))
    mockLicense.activations.push({ id: "act-here", machine_name: "STREAM-PC", activated_at: now(), last_seen_at: now(), this_machine: true });
  account = { ...account, licensed: true, license: clone(mockLicense), activation_id: "act-here", valid_until: now() + 14 * 86400, checked_at: now(), problem: null };
  return clone(account);
};
let scenes: SceneSummary[] = [
  { name: "E2E", actors: ["Kim"], ports: [39610], modified: now() - 3600, error: null },
  { name: "라이브 방송", actors: ["Kim", "Lee"], ports: [39539, 39540], modified: now() - 86400 * 2, error: null },
  { name: "리허설", actors: [], ports: [], modified: now() - 86400 * 9, error: null },
];

const logs: LogLine[] = [
  { seq: 1, at: now() - 30, level: "info", target: "orvit", message: "Orvit Protocol 1.0.0" },
  { seq: 2, at: now() - 29, level: "info", target: "orvit_core", message: "scene 'E2E' opened" },
  { seq: 3, at: now() - 29, level: "info", target: "orvit_core", message: "Connected listening on UDP 49990 (source=face)" },
  { seq: 4, at: now() - 28, level: "info", target: "orvit_core", message: "Connected TestIn on UDP 39600 (source=vmc_in)" },
  { seq: 5, at: now() - 12, level: "warn", target: "orvit_sources", message: "glove #2: no data for 3.2 s" },
];

const takes: Take[] = [
  { path: "C:/recordings/E2E_1/E2E_1.orvs", name: "E2E_1030_0128", kind: "multi", modified: now() - 600, tracks: ["Kim"], duration_ms: 3280 },
  { path: "C:/recordings/E2E_0/E2E_0.orvs", name: "E2E_1029_2210", kind: "multi", modified: now() - 7200, tracks: ["Kim", "Lee"], duration_ms: 95320 },
];

// A live three-performer studio for screenshots: ChingMu bodies, an iPhone per face,
// StretchSense gloves on two performers, one prop.
const DEMO = typeof location !== "undefined" && new URLSearchParams(location.search).has("demo");
const CAST = [
  { id: 0, name: "하루", body: 1, face: 1, glove: 3, port: 39539, phase: 0, dx: -1.15 },
  { id: 1, name: "미오", body: 2, face: 2, glove: 4, port: 39540, phase: 1.7, dx: 0 },
  { id: 2, name: "린", body: 3, face: 3, glove: null, port: 39541, phase: 3.1, dx: 1.15 },
];
if (DEMO) {
  settings.chingmu.enabled = true;
  settings.chingmu.server_ip = "192.168.0.20";
  settings.chingmu.goldilocks.enabled = true;
  settings.vmc_in = { enabled: false, listeners: [{ id: 0, name: "VMC In", port: 39540 }] };
  settings.face.listen_port = 49983;
  settings.fingers.listen_port = 9400;
  settings.face.devices = CAST.map((c) => ({ id: c.face, ip: `192.168.0.${30 + c.face}`, alias: `iPhone ${c.name}`, app: "facemotion3d" as const, control_port: 49993, enabled: true }));
  settings.props = { enabled: true, outputs: [{ port: 39550 }], props: [{ id: 1, name: "마이크", source: { backend: "chingmu", id: 11 }, enabled: true }] };
  scene = {
    version: 1,
    name: "라이브 방송 0412",
    actors: CAST.map((c) => ({
      id: c.id, name: c.name, enabled: true, body: { backend: "chingmu" as const, id: c.body }, face: c.face, fingers: c.glove,
      fingers_left: null, fingers_right: null, finger_model: "", finger_amplify: 1, thumb_amplify: null, face_amplify: 1.1,
      outputs: [{ port: c.port }],
    })),
  };
  account = { ...SIGNED_OUT, email: "studio@orvit.app", last_email: "studio@orvit.app", signed_in_at: now() - 86400 };
  activateHere();
  scenes = [
    { name: "라이브 방송 0412", actors: CAST.map((c) => c.name), ports: [39539, 39540, 39541], modified: now() - 900, error: null },
    { name: "콜라보 리허설", actors: ["하루", "미오", "린", "소라"], ports: [39539, 39540, 39541, 39542], modified: now() - 86400, error: null },
    { name: "단독 방송 하루", actors: ["하루"], ports: [39539], modified: now() - 86400 * 3, error: null },
    { name: "MV 촬영", actors: ["미오", "린"], ports: [39540, 39541], modified: now() - 86400 * 12, error: null },
  ];
  takes.splice(0, takes.length,
    { path: "C:/recordings/0412_opening/0412_opening.orvs", name: "0412_opening", kind: "multi", modified: now() - 420, tracks: ["하루", "미오", "린"], duration_ms: 184_320 },
    { path: "C:/recordings/0412_dance_t3/0412_dance_t3.orvs", name: "0412_dance_t3", kind: "multi", modified: now() - 3100, tracks: ["하루", "미오", "린"], duration_ms: 212_880 },
    { path: "C:/recordings/0412_dance_t2/0412_dance_t2.orvs", name: "0412_dance_t2", kind: "multi", modified: now() - 3900, tracks: ["하루", "미오"], duration_ms: 198_040 },
    { path: "C:/recordings/0411_talk/0411_talk.orvs", name: "0411_talk", kind: "multi", modified: now() - 86400, tracks: ["린"], duration_ms: 2_710_400 },
  );
  logs.splice(0, logs.length,
    { seq: 1, at: now() - 900, level: "info", target: "orvit", message: "Orvit Protocol 1.0.0" },
    { seq: 2, at: now() - 899, level: "info", target: "orvit_core", message: "scene '라이브 방송 0412' opened" },
    { seq: 3, at: now() - 898, level: "info", target: "orvit_sources", message: "chingmu: connected to 192.168.0.20:3884 (CMAvatar)" },
    { seq: 4, at: now() - 897, level: "info", target: "orvit_sources", message: "face: listening on UDP 49990, 3 devices" },
    { seq: 5, at: now() - 896, level: "info", target: "orvit_sources", message: "fingers: listening on UDP 9410" },
    { seq: 6, at: now() - 420, level: "info", target: "orvit_core", message: "recording saved: 0412_opening (3 tracks, 184.3 s)" },
  );
}

let paused = false;
let opened = false;
let monitorPort: number | null = null;
let monitorStarted = 0;
let testSignal = false;

const ARKIT = ["eyeBlinkLeft", "eyeBlinkRight", "jawOpen", "mouthSmileLeft", "mouthSmileRight", "browInnerUp", "cheekPuff", "mouthFunnel"];

function monitorStats() {
  const t = Date.now() / 1000 - monitorStarted;
  const blends: Record<string, number> = {};
  ARKIT.forEach((n, i) => (blends[n] = Math.max(0, Math.sin(t * (1 + i * 0.3)) * 0.8)));
  return {
    port: monitorPort, error: null, datagrams: Math.floor(t * 120), bytes: Math.floor(t * 120 * 900), max_datagram: 1380, malformed: 0,
    pps: 120 + Math.sin(t) * 2, frame_gap_ms: 16.6, frame_gap_max_ms: 19.7, stutters: 0,
    bones: { Hips: [Math.floor(t * 60), [0, 1, 0, 0, 0, 0, 1]], Spine: [Math.floor(t * 60), [0, 0.12, 0, 0.01, 0, 0, 1]], Head: [Math.floor(t * 60), [0, 0.1, 0, 0, Math.sin(t) * 0.2, 0, 0.98]] },
    blends, trackers: {}, addresses: { "/VMC/Ext/Bone/Pos": Math.floor(t * 3300), "/VMC/Ext/Blend/Val": Math.floor(t * 3120), "/VMC/Ext/Blend/Apply": Math.floor(t * 60), "/VMC/Ext/OK": Math.floor(t * 60), "/VMC/Ext/T": Math.floor(t * 60) },
    last_packet_ms: 4,
    packets: Array.from({ length: 40 }, (_, i) => ({ t: t - (40 - i) * 0.008, from: "127.0.0.1:52011", size: 1380 - (i % 3) * 200, messages: 24 - (i % 4), first: i % 2 ? "/VMC/Ext/Bone/Pos" : "/VMC/Ext/Blend/Val" })),
  };
}
let recording = { active: false, started: 0, take: "" };
let playing: { path: string; started: number } | null = null;

function skeleton(t: number, dx = 0, phase = 0): Skeleton {
  t += phase;
  const wave = Math.sin(t * 2.4) * 0.35;
  const sway = Math.sin(t * 1.1) * 0.04;
  const p = (x: number, y: number, z = 0): [number, number, number] => [x + dx + sway, y, z];
  const hips = p(0, 1), spine = p(0, 1.2), chest = p(0, 1.36), neck = p(0, 1.5), head = p(0, 1.63);
  const ls = p(0.18, 1.45), le = p(0.42, 1.48 + wave * 0.4), lh = p(0.6, 1.62 + wave);
  const rs = p(-0.18, 1.45), re = p(-0.4, 1.3), rh = p(-0.48, 1.08);
  const lt = p(0.1, 0.95), lk = p(0.11, 0.52), lf = p(0.12, 0.08);
  const rt = p(-0.1, 0.95), rk = p(-0.11, 0.52), rf = p(-0.12, 0.08);
  const seg = (a: number[], b: number[]) => ({ from: a as [number, number, number], to: b as [number, number, number], finger: false });
  return {
    segments: [
      seg(hips, spine), seg(spine, chest), seg(chest, neck), seg(neck, head),
      seg(chest, ls), seg(ls, le), seg(le, lh), seg(chest, rs), seg(rs, re), seg(re, rh),
      seg(hips, lt), seg(lt, lk), seg(lk, lf), seg(hips, rt), seg(rt, rk), seg(rk, rf),
    ],
    joints: [hips, spine, chest, neck, ls, le, lh, rs, re, rh, lt, lk, lf, rt, rk, rf],
    head,
    hips,
  };
}

function demoTelemetry(t: number): Telemetry {
  const jitter = (base: number, k = 0) => base + Math.sin(t * 3 + k) * 0.4;
  return {
    sources: {
      chingmu: { state: "connected", error: null, detail: "192.168.0.20:3884 · Goldilocks raw share #1 L0.82 R1.00, #2 L1.00 R0.64, #3 L1.00 R1.00" },
      face: { state: "connected", error: null, detail: "listening on UDP 49990" },
      fingers: { state: "connected", error: null, detail: "listening on UDP 9410" },
    },
    discovered: [
      { kind: "subjects", backend: "chingmu", items: CAST.map((c) => ({ id: c.body, name: `Performer_0${c.body}`, detail: "CMAvatar" })) },
      { kind: "props", backend: "chingmu", items: [{ id: 11, name: "Mic_01", detail: "rigid body" }] },
      { kind: "face", backend: null, items: CAST.map((c) => ({ id: c.face, name: `192.168.0.${30 + c.face}`, detail: `iPhone ${c.name}` })) },
      { kind: "gloves", backend: null, items: [{ id: 3, name: "Performer 3", detail: "" }, { id: 4, name: "Performer 4", detail: "" }] },
    ],
    actors: CAST.map((c, i) => ({
      id: c.id, name: c.name, enabled: true, body_hz: jitter(120, i), face_hz: jitter(60, i + 1),
      hand_hz: c.glove ? [jitter(90, i), jitter(90, i + 2)] : [0, 0],
      body_age_ms: 6, frames_sent: Math.floor(t * 120) % 1000000, targets: [`127.0.0.1:${c.port}`], on_playback: playing !== null && i === 0,
      skeleton: skeleton(t, c.dx, c.phase),
    })) as Telemetry["actors"],
    gloves: [
      { performer: 3, left: true, name: "Performer 3", battery: 0.84, hz: jitter(90) },
      { performer: 3, left: false, name: "Performer 3", battery: 0.81, hz: jitter(90, 1) },
      { performer: 4, left: true, name: "Performer 4", battery: 0.66, hz: jitter(90, 2) },
      { performer: 4, left: false, name: "Performer 4", battery: 0.63, hz: jitter(90, 3) },
    ],
    props: [{ name: "마이크", tracked: true, pos: [0.42, 1.38, 0.2], hz: jitter(120) }] as unknown as Telemetry["props"],
    datagrams: Math.floor(t * 900),
    pps: paused ? 0 : jitter(900),
    send_errors: 0,
    last_send_error: null,
    output_paused: paused,
    playback_active: playing !== null,
    recording: {
      active: recording.active, take: recording.take, elapsed_s: recording.active ? t - recording.started : 0,
      frames: recording.active ? Math.floor((t - recording.started) * 360) : 0, actors: [0, 1, 2], last_error: null,
    },
    face_hz: Object.fromEntries(CAST.map((c, i) => [String(c.face), jitter(60, i)])),
    subject_hz: CAST.map((c, i) => ({ backend: "chingmu" as const, id: c.body, hz: jitter(120, i) })),
    player: playing
      ? {
          take: playing.path.split("/").pop()!.replace(".orvs", ""), path: playing.path, playing: true, finished: false,
          position_ms: 61_250 + ((t - playing.started) * 1000) % 120_000, start_ms: 0, end_ms: 184_320, speed: 1, looping: true, loop_range: null,
          tracks: CAST.map((c) => ({ name: c.name, performer_id: c.body, frames: 22_118, targets: [`127.0.0.1:${c.port}`], muted: false, error: null })),
        }
      : null,
  };
}

function telemetry(): Telemetry {
  const t = Date.now() / 1000;
  if (DEMO) return demoTelemetry(t);
  const jitter = (base: number) => base + Math.sin(t * 3) * 0.4;
  return {
    sources: {
      face: { state: "connected", error: null, detail: "listening on UDP 49990" },
      fingers: { state: "connected", error: null, detail: "listening on UDP 9410" },
      vmc_in: { state: "connected", error: null, detail: "TestIn on UDP 39600" },
    },
    discovered: [
      { kind: "subjects", backend: "vmc_in", items: [{ id: 0, name: "TestIn", detail: "VMC In #0" }] },
      { kind: "face", backend: null, items: [{ id: 1, name: "127.0.0.1", detail: "device 1" }] },
      { kind: "gloves", backend: null, items: [{ id: 3, name: "Performer 3", detail: "" }] },
    ],
    actors: [
      {
        id: 0, name: "Kim", enabled: true, body_hz: jitter(60), face_hz: jitter(33), hand_hz: [jitter(33), jitter(32)],
        body_age_ms: 10, frames_sent: Math.floor(t * 60) % 100000, targets: ["127.0.0.1:39610"], on_playback: playing !== null, skeleton: skeleton(t),
      },
    ],
    gloves: [
      { performer: 3, left: true, name: "Performer 3", battery: 0.72, hz: jitter(33) },
      { performer: 3, left: false, name: "Performer 3", battery: 0.68, hz: jitter(32) },
    ],
    props: [],
    datagrams: Math.floor(t * 300),
    pps: paused ? 0 : jitter(300),
    send_errors: 0,
    last_send_error: null,
    output_paused: paused,
    playback_active: playing !== null,
    recording: {
      active: recording.active, take: recording.take, elapsed_s: recording.active ? t - recording.started : 0,
      frames: 0, actors: [0], last_error: null,
    },
    face_hz: { "1": jitter(33) },
    subject_hz: [{ backend: "vmc_in", id: 0, hz: jitter(60) }],
    player: playing
      ? {
          take: playing.path.split("/").pop()!.replace(".orvs", ""), path: playing.path, playing: true, finished: false,
          position_ms: ((t - playing.started) * 1000) % 3280, start_ms: 0, end_ms: 3280, speed: 1, looping: true, loop_range: null,
          tracks: [{ name: "Kim", performer_id: 0, frames: 197, targets: ["127.0.0.1:39610"], muted: false, error: null }],
        }
      : null,
  };
}


export const mock = {
  async invoke(cmd: string, a: Record<string, unknown> = {}): Promise<unknown> {
    await new Promise((r) => setTimeout(r, 30));
    switch (cmd) {
      case "app_info":
        return { version: "1.0.0", data_dir: "C:/Users/me/AppData/Roaming/Orvit/data", scenes_dir: "C:/Users/me/AppData/Roaming/Orvit/data/scenes", logs_dir: "C:/Users/me/AppData/Roaming/Orvit/data/logs", portable: false };
      case "local_ips": return ["192.168.0.12"];
      case "list_models": return ["RAYNOS-chan-1.0.4-Studio.json"];
      case "account_get": return clone(account);
      // 가입은 서버처럼 메일 확인 코드를 기다린다. 아무 6자리나 넣으면 된다
      case "account_sign_up": {
        const email = (a.email as string) || "dev@orvit.local";
        account = { ...SIGNED_OUT, last_email: email, verify_email: email };
        return clone(account);
      }
      case "account_verify_email": {
        if (String(a.code).replace(/\D/g, "").length !== 6) throw "메일로 받은 6자리 숫자를 넣어 주세요.";
        const email = account.verify_email ?? "dev@orvit.local";
        account = { ...SIGNED_OUT, email, last_email: email, signed_in_at: now() };
        return mockLicense?.activations.some((x) => x.this_machine) ? activateHere() : clone(account);
      }
      case "account_resend_code": return null;
      case "account_cancel_verify": account = { ...account, verify_email: null }; return clone(account);
      case "account_sign_in": {
        const email = (a.email as string) || "dev@orvit.local";
        account = { ...SIGNED_OUT, email, last_email: email, signed_in_at: now() };
        return mockLicense?.activations.some((x) => x.this_machine) ? activateHere() : clone(account);
      }
      case "account_sign_out": account = { ...SIGNED_OUT, last_email: account.email }; return clone(account);
      case "account_licenses": return mockLicense ? [clone(mockLicense)] : [];
      case "account_activate":
      case "account_activate_owned":
        if (mockLicense && mockLicense.activations.length >= mockLicense.seats && !mockLicense.activations.some((x) => x.this_machine))
          throw "이 라이선스는 PC 2대까지 쓸 수 있어요. 다른 PC에서 먼저 해제해 주세요.";
        return activateHere();
      case "account_deactivate":
        if (mockLicense) mockLicense.activations = mockLicense.activations.filter((x) => !x.this_machine);
        account = { ...account, licensed: false, license: null, activation_id: null, valid_until: null };
        return clone(account);
      case "account_release":
        if (mockLicense) mockLicense.activations = mockLicense.activations.filter((x) => x.id !== a.activationId);
        if (account.license && mockLicense) account = { ...account, license: clone(mockLicense) };
        return clone(account);
      case "account_refresh": account = { ...account, checked_at: now(), offline: null }; return clone(account);
      case "scenes_list": return clone(scenes);
      case "scene_last": return DEMO ? scene.name : "E2E";
      case "scene_create": {
        const name = String(a.name).trim();
        if (!name) throw "이름을 입력하세요.";
        scenes = [{ name, actors: [], ports: [], modified: now(), error: null }, ...scenes];
        return name;
      }
      case "scene_rename": scenes = scenes.map((s) => (s.name === a.old ? { ...s, name: String(a.new) } : s)); return a.new;
      case "scene_duplicate": scenes = [...scenes, { ...scenes.find((s) => s.name === a.name)!, name: `${a.name} 복사본` }]; return `${a.name} 복사본`;
      case "scene_delete": scenes = scenes.filter((s) => s.name !== a.name); return null;
      case "scene_open":
        if (!account.email) throw "로그인이 필요합니다.";
        if (!account.licensed) throw "라이선스 등록이 필요합니다.";
        scene = { ...scene, name: String(a.name) };
        opened = true;
        return null;
      case "scene_close": playing = null; opened = false; return null;
      case "workspace_get":
        if (!opened) throw "열린 씬이 없습니다.";
        return { scene_name: scene.name, settings: clone(settings), scene: clone(scene), issues: [], recordings_dir: "C:/Users/me/AppData/Roaming/Orvit/data/recordings" };
      case "settings_set": Object.assign(settings, a.settings); return null;
      case "scene_set": scene = a.scene as Scene; return [];
      case "output_set_paused": paused = Boolean(a.paused); return null;
      case "recording_start":
        if (playing) throw "재생 중에는 녹화할 수 없어요. 재생을 먼저 멈춰 주세요.";
        recording = { active: true, started: Date.now() / 1000, take: (a.name as string) || (DEMO ? "0412_live_04" : "E2E_take") }; return null;
      case "recording_stop": recording = { active: false, started: 0, take: "" }; return { folder: "C:/recordings/E2E_2", files: 1, errors: [] };
      case "takes_list": return clone(takes);
      case "take_play":
        if (recording.active) throw "녹화 중에는 재생할 수 없어요.";
        playing = { path: String(a.path), started: Date.now() / 1000 }; return null;
      case "take_curves": return DEMO ? mockCurves(a, CAST.map((c) => c.name), 184_320, CAST.map((c) => c.dx)) : mockCurves(a, ["Kim"], 3280, [0]);
      case "playback_stop": playing = null; return null;
      case "logs_since": return logs.filter((l) => l.seq > Number(a.seq));
      case "monitor_start": monitorPort = Number(a.port); monitorStarted = Date.now() / 1000; return null;
      case "monitor_stop": monitorPort = null; return null;
      case "monitor_reset": monitorStarted = Date.now() / 1000; return null;
      case "monitor_stats": return monitorPort === null ? null : monitorStats();
      case "test_signal_start": testSignal = true; return null;
      case "test_signal_stop": testSignal = false; return null;
      case "test_signal_running": return testSignal;
      case "api_status": {
        const { enabled, port } = settings.api;
        const busy = enabled && port === 9000;
        return {
          enabled, port, running: enabled && !busy, url: enabled && !busy ? `http://127.0.0.1:${port}` : null,
          error: busy ? `포트 ${port}를 다른 프로그램이 쓰고 있어요. 설정에서 포트를 바꿔 주세요.` : null,
          token_file: "C:/Users/me/AppData/Roaming/Orvit/data/agent-api.token",
        };
      }
      case "api_token": return mockToken;
      case "api_token_rotate": mockToken = newMockToken(); return mockToken;
      case "update_status": return clone(updateState);
      case "update_check": updateState = { ...updateState, checked_at: Math.floor(Date.now() / 1000), error: null }; return clone(updateState);
      case "update_skip": updateState = { ...updateState, skipped: a.version != null && a.version === updateState.latest?.version }; return clone(updateState);
      case "agents_list": return clone(agents);
      case "agent_connect":
      case "agent_disconnect": {
        const c = agents.find((x) => x.id === a.id);
        if (!c) throw `모르는 에이전트예요: ${a.id}`;
        c.connected = cmd === "agent_connect";
        c.outdated = false;
        return clone(c);
      }
      case "cli_path_status": return clone(cliPath);
      case "cli_path_set": cliPath = { ...cliPath, installed: Boolean(a.on) }; return clone(cliPath);
      case "export_bvh": return [{ Ok: DEMO ? "C:/recordings/0412_opening/하루.bvh (22118 프레임)" : "C:/recordings/E2E_1/Kim.bvh (197 프레임)" }];
      case "pick_file": return (a.extensions as string[] | undefined)?.includes("fbx") ? "C:/characters/haru.fbx" : null;
      case "export_fbx": {
        const base = DEMO ? "C:/recordings/0412_opening/하루" : "C:/recordings/E2E_1/Kim";
        return a.character
          ? [{ Ok: { path: `${base}_retargeted.fbx`, frames: DEMO ? 22118 : 197, notes: ["캐릭터 FBX 본 54개 중 52개에 모션을 넣었어요. 나머지 본은 기준 자세 그대로예요", "표정 52개를 메시 1개의 블렌드셰이프에 연결했어요"] } }]
          : [{ Ok: { path: `${base}.fbx`, frames: DEMO ? 22118 : 197, notes: ["얼굴 표정은 넣지 않았어요. 캐릭터 FBX에 적용하거나 Unity .anim으로 따로 내보내 주세요"] } }];
      }
      case "export_anim": {
        const base = DEMO ? "C:/recordings/0412_opening/하루" : "C:/recordings/E2E_1/Kim";
        return [{ Ok: { path: `${base}_face_raw.anim`, frames: DEMO ? 22118 : 197, notes: [] } }];
      }
      default: return null;
    }
  },
  onTelemetry(f: (t: Telemetry) => void): () => void {
    const id = setInterval(() => f(telemetry()), 50);
    return () => clearInterval(id);
  },
};

// 로컬 API 토큰, 업데이트, 코드 에이전트 연결
function newMockToken(): string {
  const abc = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
  const g = () => Array.from({ length: 4 }, () => abc[Math.floor(Math.random() * 32)]).join("");
  return `orv_${[g(), g(), g(), g(), g(), g()].join("-")}`;
}
let mockToken = "orv_7K2M-9QXD-4HPT-WN8C-3RFA-J6ZB";
let updateState = {
  current: "1.0.0",
  latest: DEMO
    ? {
        version: "1.1.0",
        url: "https://github.com/Pyohya/orvit_protocol_rust/releases/tag/v1.1.0",
        notes: "- 테이크 재생 중에도 다른 액터는 실시간으로 송출\n- 입력 Hz 표시가 튀던 문제 수정\n- Manus 장갑 지원",
        published_at: "2026-11-02T09:00:00Z",
        download_url: "https://github.com/Pyohya/orvit_protocol_rust/releases/download/v1.1.0/OrvitProtocol-1.1.0.zip",
      }
    : null,
  available: DEMO,
  skipped: false,
  checked_at: Math.floor(Date.now() / 1000) - 1800,
  checking: false,
  error: null as string | null,
};
const orvitExe = String.raw`C:\Program Files\Orvit\orvit.exe`;
const home = String.raw`C:\Users\me`;
const mcpJson = (root: string, extra: Record<string, unknown> = {}) =>
  JSON.stringify({ [root]: { orvit: { ...extra, command: orvitExe, args: ["mcp"] } } }, null, 2);
const agent = (id: string, name: string, installed: boolean, connected: boolean, config_path: string | null, snippet: string, restart_hint: string) => ({
  id, name, installed, connected, outdated: false, config_path, snippet, restart_hint, error: null as string | null,
});
const agents = [
  agent("claude-code", "Claude Code", true, true, null, `claude mcp add --scope user orvit -- "${orvitExe}" mcp`, "새로 여는 Claude Code 세션부터 orvit 도구를 쓸 수 있어요."),
  agent("claude-desktop", "Claude Desktop", true, false, String.raw`${home}\AppData\Roaming\Claude\claude_desktop_config.json`, mcpJson("mcpServers"), "Claude Desktop을 완전히 종료했다가 다시 켜 주세요."),
  agent("codex", "Codex", true, false, String.raw`${home}\.codex\config.toml`, `[mcp_servers.orvit]\ncommand = '${orvitExe}'\nargs = ['mcp']`, "Codex를 다시 시작하면 orvit 도구가 보여요."),
  { ...agent("cursor", "Cursor", true, true, String.raw`${home}\.cursor\mcp.json`, mcpJson("mcpServers"), "Cursor 설정 > MCP에서 orvit이 켜져 있는지 확인해 주세요."), outdated: true },
  agent("vscode", "VS Code", false, false, String.raw`${home}\AppData\Roaming\Code\User\mcp.json`, mcpJson("servers", { type: "stdio" }), "Copilot 채팅을 에이전트 모드로 바꾸면 도구 목록에 orvit이 보여요."),
  agent("windsurf", "Windsurf", false, false, String.raw`${home}\.codeium\windsurf\mcp_config.json`, mcpJson("mcpServers"), "Windsurf의 MCP 목록에서 새로 고침을 눌러 주세요."),
  agent("gemini", "Gemini CLI", false, false, String.raw`${home}\.gemini\settings.json`, mcpJson("mcpServers"), "Gemini CLI를 다시 시작하고 /mcp로 확인해 주세요."),
  {
    ...agent("zed", "Zed", true, false, String.raw`${home}\AppData\Roaming\Zed\settings.json`, mcpJson("context_servers"), "Zed 에이전트 패널의 설정에서 orvit이 켜졌는지 확인해 주세요."),
    error: String.raw`${home}\AppData\Roaming\Zed\settings.json` + "에 주석이나 문법 오류가 있어서 자동으로 고칠 수 없어요. 아래 내용을 직접 넣어 주세요.",
  },
];
let cliPath = { dir: String.raw`C:\Program Files\Orvit`, installed: false, shadowed_by: null as string | null };
