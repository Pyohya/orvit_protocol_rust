// App state. The hub is always reachable; actions that need an account (creating or
// opening a scene) go through `requireLicense`, which shows the sign-in and license modals
// first and then runs the action.

import { create } from "zustand";
import { api, onAccount, onRemote, onTelemetry, type AppInfo } from "./api";
import type { Account, Issue, Scene, SceneSummary, Settings, Telemetry } from "./types";

export type Page = "overview" | "actors" | "devices" | "props" | "recording" | "viewer" | "monitor" | "logs" | "settings";

export interface Toast {
  id: number;
  text: string;
  kind: "info" | "ok" | "error";
}

interface State {
  ready: boolean;
  info: AppInfo | null;
  account: Account;
  scenes: SceneSummary[];
  lastScene: string | null;

  screen: "hub" | "workspace";
  sceneName: string | null;
  settings: Settings | null;
  scene: Scene | null;
  issues: Issue[];
  recordingsDir: string;
  tel: Telemetry | null;
  page: Page;
  focusActor: number | null;
  focusDevice: string | null;

  auth: "login" | "license" | null;
  pending: (() => void) | null;
  toasts: Toast[];

  init(): Promise<void>;
  refreshScenes(): Promise<void>;
  requireLicense(action: () => void): void;
  authDone(): void;
  authCancel(): void;
  setAccount(a: Account): void;
  openScene(name: string): Promise<void>;
  closeScene(): Promise<void>;
  switchScene(name: string): Promise<void>;
  setPage(p: Page): void;
  editSettings(f: (s: Settings) => void): void;
  editScene(f: (s: Scene) => void): void;
  toast(text: string, kind?: Toast["kind"]): void;
}

let toastId = 0;
let unlisten: (() => void) | null = null;
let remoteHooked = false;

// 로컬 API(CLI, MCP)가 화면 밖에서 바꾼 것을 다시 읽는다
async function remoteChanged(kind: string) {
  const s = useApp.getState();
  if (kind === "scenes") return s.refreshScenes();
  if (kind === "closed") {
    unlisten?.();
    unlisten = null;
    useApp.setState({ screen: "hub", settings: null, scene: null, tel: null, sceneName: null });
    s.toast("로컬 API로 씬을 닫았어요.");
    return s.refreshScenes();
  }
  const ws = await api.workspace().catch(() => null);
  if (!ws) return;
  if (kind === "opened" && s.screen !== "workspace") {
    unlisten?.();
    unlisten = await onTelemetry((tel) => useApp.setState({ tel }));
    useApp.setState({ screen: "workspace", page: "overview" });
  }
  useApp.setState({
    sceneName: ws.scene_name,
    settings: ws.settings,
    scene: ws.scene,
    issues: ws.issues,
    recordingsDir: ws.recordings_dir,
  });
  if (kind === "opened") s.toast(`로컬 API로 '${ws.scene_name ?? ""}' 씬을 열었어요.`);
}
let settingsTimer: ReturnType<typeof setTimeout> | null = null;
let sceneTimer: ReturnType<typeof setTimeout> | null = null;

export const NO_ACCOUNT: Account = {
  email: null,
  last_email: null,
  signed_in_at: 0,
  licensed: false,
  license: null,
  activation_id: null,
  valid_until: null,
  checked_at: 0,
  offline: null,
  problem: null,
  machine_name: "",
  site: "",
  verify_email: null,
};

const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));

export const useApp = create<State>((set, get) => ({
  ready: false,
  info: null,
  account: NO_ACCOUNT,
  scenes: [],
  lastScene: null,
  screen: "hub",
  sceneName: null,
  settings: null,
  scene: null,
  issues: [],
  recordingsDir: "",
  tel: null,
  page: "overview",
  focusActor: null,
  focusDevice: null,
  auth: null,
  pending: null,
  toasts: [],

  async init() {
    const [info, account, scenes, lastScene] = await Promise.all([api.appInfo(), api.account(), api.scenes(), api.lastScene()]);
    // 화면만 다시 뜬 경우(새로고침). 엔진은 씬을 연 채 송출 중이라 허브로 가면 안 된다
    const open = await api.workspace().catch(() => null);
    if (open) {
      unlisten?.();
      unlisten = await onTelemetry((tel) => set({ tel }));
      set({ screen: "workspace", sceneName: open.scene_name, settings: open.settings, scene: open.scene, issues: open.issues, recordingsDir: open.recordings_dir });
    }
    set({ info, account, scenes, lastScene, ready: true });
    if (!remoteHooked) {
      remoteHooked = true;
      void onRemote((kind) => void remoteChanged(kind));
      // 켜 둔 동안 6시간마다 라이선스를 새로 받는다 (account/mod.rs)
      void onAccount((account) => set({ account }));
    }
    // Design preview in a browser: ?screen=workspace&page=devices jumps straight there.
    const q = new URLSearchParams(location.search);
    if (q.get("screen") === "workspace") {
      await api.signIn("dev@orvit.local", "");
      const acc = await api.activate("");
      set({ account: acc });
      await get().openScene(scenes[0]?.name ?? "E2E");
      const page = q.get("page") as Page | null;
      if (page) set({ page });
    } else if (q.get("auth") === "login") {
      set({ auth: "login" });
    }
  },

  async refreshScenes() {
    const [scenes, lastScene] = await Promise.all([api.scenes(), api.lastScene()]);
    set({ scenes, lastScene });
  },

  requireLicense(action) {
    const { account } = get();
    if (!account.email) set({ auth: "login", pending: action });
    else if (!account.licensed) set({ auth: "license", pending: action });
    else action();
  },

  setAccount(a) {
    set({ account: a });
  },

  authDone() {
    const { account, pending } = get();
    if (!account.email) return set({ auth: "login" });
    if (!account.licensed && pending) return set({ auth: "license" });
    set({ auth: null, pending: null });
    pending?.();
  },

  authCancel() {
    set({ auth: null, pending: null });
  },

  async openScene(name) {
    try {
      await api.openScene(name);
      const ws = await api.workspace();
      unlisten?.();
      unlisten = await onTelemetry((tel) => set({ tel }));
      set({
        screen: "workspace",
        sceneName: ws.scene_name,
        settings: ws.settings,
        scene: ws.scene,
        issues: ws.issues,
        recordingsDir: ws.recordings_dir,
        page: "overview",
      });
    } catch (e) {
      get().toast(`씬을 열지 못했어요: ${errText(e)}`, "error");
    }
  },

  async closeScene() {
    const saved = await api.closeScene();
    unlisten?.();
    unlisten = null;
    set({ screen: "hub", settings: null, scene: null, tel: null, sceneName: null });
    if (saved) get().toast(`녹화를 저장했어요: 파일 ${saved.files}개`, "ok");
    await get().refreshScenes();
  },

  async switchScene(name) {
    await api.switchScene(name);
    const ws = await api.workspace();
    set({ sceneName: ws.scene_name, scene: ws.scene, issues: ws.issues });
  },

  setPage(page) {
    set({ page });
  },

  editSettings(f) {
    const cur = get().settings;
    if (!cur) return;
    const next = structuredClone(cur);
    f(next);
    set({ settings: next });
    if (settingsTimer) clearTimeout(settingsTimer);
    settingsTimer = setTimeout(() => api.setSettings(next).catch((e) => get().toast(errText(e), "error")), 150);
  },

  editScene(f) {
    const cur = get().scene;
    if (!cur) return;
    const next = structuredClone(cur);
    f(next);
    set({ scene: next });
    if (sceneTimer) clearTimeout(sceneTimer);
    sceneTimer = setTimeout(async () => {
      try {
        set({ issues: await api.setScene(next) });
      } catch (e) {
        get().toast(errText(e), "error");
      }
    }, 150);
  },

  toast(text, kind = "info") {
    const id = ++toastId;
    set({ toasts: [...get().toasts, { id, text, kind }] });
    setTimeout(() => set({ toasts: get().toasts.filter((t) => t.id !== id) }), kind === "error" ? 8000 : 4000);
  },
}));

export { errText };
