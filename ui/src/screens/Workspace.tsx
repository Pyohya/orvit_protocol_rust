// 씬 하나를 연 작업 화면

import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { SidebarVersion } from "../components/update";
import {
  Activity,
  Box,
  Clapperboard,
  Check,
  ChevronDown,
  Cpu,
  LayoutGrid,
  LogOut,
  ScrollText,
  Settings2,
  Users,
  Rotate3d,
} from "lucide-react";
import { api } from "../lib/api";
import { summary } from "../lib/devices";
import { errText, type Page, useApp } from "../lib/store";
import { timecode } from "../lib/format";
import { TitleBar } from "../components/chrome";
import { cx, StatusDot } from "../components/ui";
import { Menu, MenuItem } from "./Hub";
import { useLogs } from "../lib/logs";
import { useSlate } from "../lib/slate";
import { SettingsSidebar } from "../pages/Settings";

const PAGES: Record<Page, React.LazyExoticComponent<() => React.JSX.Element>> = {
  overview: lazy(() => import("../pages/Overview")),
  actors: lazy(() => import("../pages/Actors")),
  devices: lazy(() => import("../pages/Devices")),
  props: lazy(() => import("../pages/Props")),
  recording: lazy(() => import("../pages/Recording")),
  viewer: lazy(() => import("../pages/Viewer")),
  monitor: lazy(() => import("../pages/Monitor")),
  logs: lazy(() => import("../pages/Logs")),
  settings: lazy(() => import("../pages/Settings")),
};

const NAV: { page: Page; label: string; icon: React.ReactNode; key: string }[] = [
  { page: "overview", label: "개요", icon: <LayoutGrid size={16} />, key: "1" },
  { page: "actors", label: "액터", icon: <Users size={16} />, key: "2" },
  { page: "devices", label: "입력 장치", icon: <Cpu size={16} />, key: "3" },
  { page: "props", label: "소품", icon: <Box size={16} />, key: "4" },
  { page: "recording", label: "녹화", icon: <Clapperboard size={16} />, key: "5" },
  { page: "viewer", label: "3D 뷰", icon: <Rotate3d size={16} />, key: "6" },
  { page: "monitor", label: "모니터", icon: <Activity size={16} />, key: "7" },
];
const NAV_BOTTOM: typeof NAV = [
  { page: "logs", label: "로그", icon: <ScrollText size={16} />, key: "8" },
  { page: "settings", label: "설정", icon: <Settings2 size={16} />, key: "9" },
];

export function Workspace() {
  const { page, setPage } = useApp();
  const Current = PAGES[page];
  // 설정은 사이드바째로 바뀌고, 뒤로 가면 원래 보던 페이지로
  const back = useRef<Page>("overview");
  if (page !== "settings") back.current = page;
  const leaveSettings = () => setPage(back.current);
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey || e.shiftKey) return;
      const all = [...NAV, ...NAV_BOTTOM];
      const hit = all.find((n) => n.key === e.key);
      if (hit) {
        e.preventDefault();
        setPage(hit.page);
      }
      if (e.key.toLowerCase() === "r") {
        e.preventDefault();
        toggleRecording();
      }
    };
    const esc = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (e.key === "Escape" && useApp.getState().page === "settings" && !["INPUT", "SELECT", "TEXTAREA"].includes(t.tagName)) setPage(back.current);
    };
    window.addEventListener("keydown", esc);
    window.addEventListener("keydown", k);
    return () => {
      window.removeEventListener("keydown", k);
      window.removeEventListener("keydown", esc);
    };
  }, [setPage]);

  return (
    <div className="flex h-full flex-col">
      <TitleBar left={<SceneMenu />} right={<TitleControls />} />
      <ModeBand />
      <div className="flex min-h-0 flex-1">
        {page === "settings" ? <SettingsSidebar onBack={leaveSettings} /> : <Sidebar />}
        <main className="mr-2 flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl border border-line bg-panel shadow-low">
          <Suspense fallback={null}>
            <Current />
          </Suspense>
        </main>
      </div>
      <StatusBar />
    </div>
  );
}

async function toggleRecording() {
  const { tel, settings, toast } = useApp.getState();
  try {
    if (tel?.recording.active) {
      // 긴 테이크는 압축하느라 몇 초 넘게 걸린다
      const slow = setTimeout(() => toast("테이크를 저장하는 중이에요. 송출은 계속돼요", "info"), 1500);
      const r = await api.stopRecording().finally(() => clearTimeout(slow));
      if (r) toast(`테이크를 저장했어요: 파일 ${r.files}개 ✦`, "ok");
      r?.errors.forEach((e) => toast(e, "error"));
    } else {
      const slate = useSlate.getState();
      await api.startRecording(slate.name.trim(), slate.actors ?? [], settings?.recording.fps ?? 60);
    }
  } catch (e) {
    toast(errText(e), "error");
  }
}

function SceneMenu() {
  const { sceneName, scenes, switchScene, closeScene, refreshScenes } = useApp();
  const [open, setOpen] = useState(false);
  return (
    <div className="relative ml-1">
      <button
        onClick={() => (refreshScenes(), setOpen(!open))}
        className="flex h-7 items-center gap-1.5 rounded-lg px-2 font-medium text-fg-2 hover:bg-hover hover:text-fg"
      >
        <span className="text-fg-4">/</span>
        <span className="font-medium text-fg">{sceneName}</span>
        <ChevronDown size={14} className="text-fg-3" />
      </button>
      {open && (
        <Menu align="left" onClose={() => setOpen(false)}>
          <div className="px-2 pt-1 pb-1.5 text-xs font-medium text-muted">다른 씬 열기</div>
          {scenes.map((s) => (
            <MenuItem key={s.name} icon={s.name === sceneName ? <Check size={15} /> : <span className="block size-[15px]" />} onClick={() => (setOpen(false), s.name !== sceneName && switchScene(s.name))}>
              {s.name}
            </MenuItem>
          ))}
          <div className="my-1 h-px bg-line" />
          <MenuItem icon={<LogOut size={15} />} onClick={() => (setOpen(false), closeScene())}>
            허브로 나가기
          </MenuItem>
        </Menu>
      )}
    </div>
  );
}

function TitleControls() {
  const tel = useApp((s) => s.tel);
  const fps = useApp((s) => s.settings?.recording.fps ?? 60);
  const rec = tel?.recording;
  const paused = tel?.output_paused ?? false;
  return (
    <div className="mr-2 flex items-center gap-2">
      {rec?.active && (
        <div className="flex items-center gap-2 pr-1">
          <span className="text-fg-3">{rec.take}</span>
          <span className="num font-medium text-fg">{timecode(rec.elapsed_s, fps)}</span>
        </div>
      )}
      <button
        onClick={toggleRecording}
        title={rec?.active ? "녹화 정지 (Ctrl+R)" : "녹화 시작 (Ctrl+R)"}
        className={cx(
          "flex h-7 items-center gap-2 rounded-full px-3 text-sm font-medium transition-colors",
          rec?.active ? "bg-rec/15 text-fg shadow-[0_0_0_1px_rgb(243_78_82/0.35)] hover:bg-rec/20" : "bg-fill text-fg-2 shadow-control hover:bg-fill-hover hover:text-fg",
        )}
      >
        {rec?.active ? <span className="animate-rec size-2 rounded-[2px] bg-rec" /> : <span className="size-2 rounded-full bg-rec" />}
        {rec?.active ? "녹화 정지" : "녹화"}
      </button>
      <button
        onClick={() => api.setPaused(!paused)}
        title="수신 앱으로 보내는 것을 잠시 멈춰요. 입력은 계속 받아요."
        className={cx(
          "h-7 rounded-full px-3 text-sm font-medium transition-colors",
          paused ? "bg-warn/15 text-fg shadow-[0_0_0_1px_rgb(240_191_0/0.35)] hover:bg-warn/20" : "bg-fill text-fg-2 shadow-control hover:bg-fill-hover hover:text-fg",
        )}
      >
        {paused ? "출력 재개" : "출력 일시정지"}
      </button>
    </div>
  );
}

// 실시간 입력이 아닌 걸 보내는 중일 때 (재생, 일시정지)
function ModeBand() {
  const tel = useApp((s) => s.tel);
  if (!tel?.playback_active && !tel?.output_paused) return null;
  const playing = tel.playback_active;
  const held = tel.actors.filter((a) => a.on_playback).map((a) => a.name);
  const who = held.length ? `${held.join(", ")} 출력에 ` : "";
  return (
    <div className="mr-2 mb-2 ml-[228px] flex h-9 shrink-0 items-center gap-2.5 rounded-xl border border-line bg-panel px-3 text-fg-2">
      <span className={cx("size-2 rounded-full", playing ? "bg-blue" : "bg-warn")} />
      {playing
        ? `재생 중이에요: ${who}실시간 입력 대신 '${tel.player?.take ?? ""}'을(를) 보내고 있어요`
        : "출력을 멈췄어요: 수신 앱으로 아무것도 보내지 않아요"}
      <button
        className="ml-1 font-medium text-fg hover:underline"
        onClick={() => (playing ? api.stopPlayback() : api.setPaused(false))}
      >
        {playing ? "재생 정지" : "출력 재개"}
      </button>
    </div>
  );
}

function Sidebar() {
  const { page, setPage, settings, scene, tel, info } = useApp();
  const logs = useLogs();
  const dev = settings ? summary(settings, tel) : null;
  const live = tel?.actors.filter((a) => a.body_hz > 0 || a.face_hz > 0 || a.hand_hz.some((h) => h > 0)).length ?? 0;
  const badge = (p: Page): React.ReactNode => {
    if (p === "actors" && scene?.actors.length) return <span className="num text-fg-4">{live}/{scene.actors.length}</span>;
    if (p === "devices" && dev?.on)
      return (
        <span className="num flex items-center gap-1.5 text-fg-4">
          {(dev.worst === "error" || dev.worst === "waiting") && <StatusDot health={dev.worst} />}
          {dev.live}/{dev.on}
        </span>
      );
    if (p === "props" && settings?.props.props.length) return <span className="num text-fg-4">{settings.props.props.length}</span>;
    if (p === "logs" && (logs.newErr || logs.newWarn))
      return (
        <span className="num flex items-center gap-1.5 text-fg-4">
          <span className={cx("size-1.5 rounded-full", logs.newErr ? "bg-err" : "bg-warn")} />
          {logs.newErr || logs.newWarn}
        </span>
      );
    return null;
  };
  const item = (n: (typeof NAV)[number]) => {
    const active = page === n.page;
    return (
      <button
        key={n.page}
        onClick={() => setPage(n.page)}
        title={`Ctrl+${n.key}`}
        className={cx("flex h-7 items-center gap-2 rounded-lg pr-[9px] pl-2 text-left font-medium transition-colors duration-100", active ? "bg-selected text-fg" : "text-muted hover:bg-hover hover:text-fg-2")}
      >
        <span className={active ? "text-fg" : "text-muted"}>{n.icon}</span>
        <span className="flex-1">{n.label}</span>
        <span className="text-sm font-normal text-fg-4">{badge(n.page)}</span>
      </button>
    );
  };
  return (
    <nav className="flex w-[228px] shrink-0 flex-col gap-px px-3 pt-1 pb-3">
      {NAV.map(item)}
      <div className="mt-auto flex flex-col gap-px">{NAV_BOTTOM.map(item)}</div>
      <SidebarVersion version={info?.version} />
    </nav>
  );
}

function StatusBar() {
  const { tel, settings, scene, setPage } = useApp();
  if (!settings || !scene) return null;
  const port = scene.actors[0]?.outputs[0]?.port ?? 39539;
  const playing = tel?.playback_active;
  const out = tel?.output_paused ? "waiting" : tel?.last_send_error ? "error" : playing || (tel?.pps ?? 0) > 0.5 ? "live" : "off";
  const dev = summary(settings, tel);
  const live = tel?.actors.filter((a) => a.body_hz > 0 || a.face_hz > 0).length ?? 0;
  const cell = (content: React.ReactNode, page: Page, title: string, cls = "") => (
    <button onClick={() => setPage(page)} title={title} className={cx("flex h-6 items-center gap-1.5 rounded-md px-2 hover:bg-hover hover:text-fg-2", cls)}>
      {content}
    </button>
  );
  return (
    <footer className="flex h-8 shrink-0 items-center gap-0.5 pr-2 pl-[228px] text-xs text-muted">
      {cell(<><StatusDot health={out} /> 출력 → {settings.output.target_host}:{port}</>, "settings", "출력 설정")}
      {cell(<span className="num">{playing ? "테이크 재생 중" : `${Math.round(tel?.pps ?? 0)} pkt/s`}</span>, "monitor", "모니터")}
      {cell(<span className="num">액터 {live}/{scene.actors.length}</span>, "actors", "액터")}
      {cell(<>{(dev.worst === "error" || dev.worst === "waiting") && <StatusDot health={dev.worst} />}<span className="num">입력 {dev.live}/{dev.on}</span></>, "devices", "입력 장치")}
      {tel?.recording.active
        ? cell(<><span className="animate-rec size-1.5 rounded-full bg-rec" /> 녹화 중 {tel.recording.take}</>, "recording", "녹화", "text-fg-2")
        : cell("녹화 대기", "recording", "녹화")}
      <div className="flex-1" />
      {tel && tel.send_errors > 0 ? cell(<span className="num">출력 오류 {tel.send_errors}</span>, "logs", tel.last_send_error ?? "로그", "text-err") : cell("오류 0", "logs", "로그")}
    </footer>
  );
}

export function PageHeader({ title, sub, children }: { title: string; sub?: string; children?: React.ReactNode }) {
  return (
    <div className="flex h-11 shrink-0 items-center gap-3 border-b border-line px-6">
      <h1 className="font-medium text-fg-2">{title}</h1>
      {sub && <span className="truncate text-sm text-fg-3">{sub}</span>}
      <div className="flex-1" />
      {children}
    </div>
  );
}

