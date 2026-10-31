// Calls into the Rust side. In a plain browser (design work with `npm run dev`) there is no
// Tauri, so the same calls are answered by `mock.ts` with believable data.

import type {
  Account,
  AgentClient,
  License,
  ApiStatus,
  CliPathStatus,
  UpdateStatus,
  Curves,
  LogLine,
  MonitorStats,
  PlayerCmd,
  Saved,
  SceneSummary,
  Settings,
  Scene,
  Issue,
  Take,
  Telemetry,
  Workspace,
} from "./types";
import { mock } from "./mock";

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) return mock.invoke(cmd, args) as Promise<T>;
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export interface AppInfo {
  version: string;
  data_dir: string;
  scenes_dir: string;
  logs_dir: string;
  portable: boolean;
}

/// One file written by an FBX or .anim export.
export interface ExportDone {
  path: string;
  frames: number;
  notes: string[];
}

export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  localIps: () => call<string[]>("local_ips"),
  listModels: () => call<string[]>("list_models"),
  openPath: (path: string) => call<void>("open_path", { path }),
  pickFolder: () => call<string | null>("pick_folder"),
  pickFile: (name: string, extensions: string[]) => call<string | null>("pick_file", { name, extensions }),

  account: () => call<Account>("account_get"),
  signUp: (email: string, password: string) => call<Account>("account_sign_up", { email, password }),
  signIn: (email: string, password: string) => call<Account>("account_sign_in", { email, password }),
  /// 메일로 받은 가입 확인 코드
  verifyEmail: (code: string) => call<Account>("account_verify_email", { code }),
  resendCode: () => call<void>("account_resend_code"),
  cancelVerify: () => call<Account>("account_cancel_verify"),
  signOut: () => call<Account>("account_sign_out"),
  licenses: () => call<License[]>("account_licenses"),
  activate: (key: string) => call<Account>("account_activate", { key }),
  activateOwned: (licenseId: string) => call<Account>("account_activate_owned", { licenseId }),
  /// 이 PC에서 해제
  deactivate: () => call<Account>("account_deactivate"),
  /// 다른 PC의 등록 해제
  release: (activationId: string) => call<Account>("account_release", { activationId }),
  refreshAccount: () => call<Account>("account_refresh"),

  scenes: () => call<SceneSummary[]>("scenes_list"),
  lastScene: () => call<string | null>("scene_last"),
  createScene: (name: string) => call<string>("scene_create", { name }),
  renameScene: (old: string, name: string) => call<string>("scene_rename", { old, new: name }),
  duplicateScene: (name: string) => call<string>("scene_duplicate", { name }),
  deleteScene: (name: string) => call<void>("scene_delete", { name }),
  openScene: (name: string) => call<void>("scene_open", { name }),
  closeScene: () => call<Saved | null>("scene_close"),
  switchScene: (name: string) => call<void>("scene_switch", { name }),

  workspace: () => call<Workspace>("workspace_get"),
  setSettings: (settings: Settings) => call<void>("settings_set", { settings }),
  setScene: (scene: Scene) => call<Issue[]>("scene_set", { scene }),
  importLegacy: (dir: string) => call<string[]>("import_legacy", { dir }),

  reconnect: (key: string) => call<void>("source_reconnect", { key }),
  setPaused: (paused: boolean) => call<void>("output_set_paused", { paused }),
  startRecording: (name: string, actors: number[], fps: number) => call<void>("recording_start", { name, actors, fps }),
  stopRecording: () => call<Saved | null>("recording_stop"),
  takes: () => call<Take[]>("takes_list"),
  play: (path: string) => call<void>("take_play", { path }),
  player: (cmd: PlayerCmd) => call<void>("player_cmd", { cmd }),
  stopPlayback: () => call<void>("playback_stop"),
  exportBvh: (path: string) => call<({ Ok: string } | { Err: string })[]>("export_bvh", { path }),
  /// `character`: the character FBX to apply the take to; null writes bones only.
  exportFbx: (path: string, character: string | null) =>
    call<({ Ok: ExportDone } | { Err: string })[]>("export_fbx", { path, character }),
  exportAnim: (path: string, meshPath: string) =>
    call<({ Ok: ExportDone } | { Err: string })[]>("export_anim", { path, meshPath }),
  takeCurves: (path: string, track: number, channels: string[], maxPoints: number) =>
    call<Curves>("take_curves", { path, track, channels, maxPoints }),

  logsSince: (seq: number) => call<LogLine[]>("logs_since", { seq }),
  clearLogs: () => call<void>("logs_clear"),

  monitorStart: (port: number) => call<void>("monitor_start", { port }),
  monitorStop: () => call<void>("monitor_stop"),
  monitorReset: () => call<void>("monitor_reset"),
  monitorStats: () => call<MonitorStats | null>("monitor_stats"),
  testSignalStart: (to: string) => call<void>("test_signal_start", { to }),
  testSignalStop: () => call<void>("test_signal_stop"),
  testSignalRunning: () => call<boolean>("test_signal_running"),

  apiStatus: () => call<ApiStatus>("api_status"),
  apiToken: () => call<string | null>("api_token"),
  apiTokenRotate: () => call<string>("api_token_rotate"),

  updateStatus: () => call<UpdateStatus>("update_status"),
  updateCheck: () => call<UpdateStatus>("update_check"),
  updateSkip: (version: string | null) => call<UpdateStatus>("update_skip", { version }),

  agents: () => call<AgentClient[]>("agents_list"),
  agentConnect: (id: string) => call<AgentClient>("agent_connect", { id }),
  agentDisconnect: (id: string) => call<AgentClient>("agent_disconnect", { id }),
  cliPath: () => call<CliPathStatus>("cli_path_status"),
  cliPathSet: (on: boolean) => call<CliPathStatus>("cli_path_set", { on }),
};

// 업데이트 확인이 끝날 때마다
export async function onUpdate(f: (s: UpdateStatus) => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<UpdateStatus>("update", (e) => f(e.payload));
}

/// 켜 둔 동안 라이선스를 새로 확인할 때마다
export async function onAccount(f: (a: Account) => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Account>("account", (e) => f(e.payload));
}

/// 로컬 API가 화면 밖에서 바꾼 것: "workspace" | "opened" | "closed" | "scenes"
export async function onRemote(f: (kind: string) => void): Promise<() => void> {
  if (!inTauri) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<string>("remote", (e) => f(e.payload));
}

/// Live telemetry, about 20 times a second while a scene is open.
export async function onTelemetry(f: (t: Telemetry) => void): Promise<() => void> {
  if (!inTauri) return mock.onTelemetry(f);
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Telemetry>("telemetry", (e) => f(e.payload));
}

/// Window controls for the custom title bar.
export const win = {
  async minimize() {
    if (!inTauri) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().minimize();
  },
  async toggleMaximize() {
    if (!inTauri) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().toggleMaximize();
  },
  async close() {
    if (!inTauri) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().close();
  },
  async isMaximized() {
    if (!inTauri) return false;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return getCurrentWindow().isMaximized();
  },
};
