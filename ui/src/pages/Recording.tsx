// Recording: the slate for the next take, the take table with an inspector, and a transport
// with a lane timeline while a take plays. The record button itself lives in the title bar.

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { create } from "zustand";
import {
  ChevronDown,
  Ellipsis,
  Eye,
  EyeOff,
  FileUp,
  FolderOpen,
  Pause,
  Play,
  RefreshCw,
  Repeat,
  SkipBack,
  Square,
  TriangleAlert,
  Users,
  X,
} from "lucide-react";
import { PageHeader } from "../screens/Workspace";
import { errText, useApp } from "../lib/store";
import { api } from "../lib/api";
import { useSlate } from "../lib/slate";
import { duration, shortPath, timecode } from "../lib/format";
import type { Fx, PlayerStatus, StepMode, Take } from "../lib/types";
import { Button, Checkbox, cx, Empty, Field, IconButton, Input, Kbd, Section, Segmented, Switch } from "../components/ui";
import { MascotPeek } from "../components/chrome";
import { actorColor, Popover, PopItem, Range } from "./actors-parts";
import { CurveView, TimelineHead, useCurves } from "./recording-curves";
import { AnimDialog, ExportButton, ExportItems } from "./recording-export";

// ---------------------------------------------------------------------------------------
// Page state that outlives a visit: the selected take, playback effects, transport options.
// ---------------------------------------------------------------------------------------

const FX_DEFAULT: Fx = {
  step: "off",
  smooth: false,
  smooth_window: 5,
  smooth_strength: 1,
  denoise: false,
  denoise_min_cutoff: 1,
  denoise_beta: 0.05,
  denoise_first: false,
};

interface RecUi {
  selected: string | null;
  fx: Fx;
  looping: boolean;
  speed: number;
  range: [number, number] | null;
  /// The player path these options were last synced with.
  synced: string | null;
}

const useRec = create<RecUi>(() => ({ selected: null, fx: FX_DEFAULT, looping: false, speed: 1, range: null, synced: null }));

const KIND_LABEL: Record<Take["kind"], string> = { multi: "멀티 트랙", single: "단일 트랙", recovered: "복구됨" };

const parentDir = (p: string) => p.replace(/[\\/][^\\/]*$/, "") || p;

function dateTime(secs: number | null): string {
  if (!secs) return "—";
  const d = new Date(secs * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  const year = d.getFullYear() === new Date().getFullYear() ? "" : `${d.getFullYear()}.`;
  return `${year}${p(d.getMonth() + 1)}.${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}

const toast = (text: string, kind?: "info" | "ok" | "error") => useApp.getState().toast(text, kind);
const send = (cmd: Parameters<typeof api.player>[0]) => api.player(cmd).catch((e) => toast(errText(e), "error"));

async function play(path: string) {
  const { looping, speed, fx } = useRec.getState();
  try {
    await api.play(path);
    useRec.setState({ selected: path, range: null, synced: path });
    await api.player({ cmd: "loop", on: looping });
    await api.player({ cmd: "speed", speed });
    await api.player({ cmd: "fx", fx });
  } catch (e) {
    toast(`재생하지 못했어요: ${errText(e)}`, "error");
  }
}

const reveal = (path: string) => api.openPath(parentDir(path)).catch((e) => toast(errText(e), "error"));

// ---------------------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------------------

export default function Recording() {
  const settings = useApp((s) => s.settings);
  const player = useApp((s) => s.tel?.player ?? null);
  const [takes, setTakes] = useState<Take[] | null>(null);

  const refresh = useCallback(() => {
    api.takes().then(setTakes, (e) => toast(errText(e), "error"));
  }, []);
  useEffect(() => {
    refresh();
    const t = setInterval(refresh, 3000);
    return () => clearInterval(t);
  }, [refresh]);

  // Playback started somewhere else (or before this visit): take its options as ours.
  const playerPath = player?.path ?? null;
  useEffect(() => {
    const st = useRec.getState();
    const p = useApp.getState().tel?.player;
    if (!p) {
      if (st.synced) useRec.setState({ synced: null, range: null });
    } else if (p.path !== st.synced) {
      useRec.setState({ synced: p.path, looping: p.looping, speed: p.speed, range: p.loop_range, selected: st.selected ?? p.path });
    }
  }, [playerPath]);

  if (!settings) return <PageHeader title="녹화" />;

  const openFile = async () => {
    try {
      const p = await api.pickFile("Orvit 테이크", ["orvs", "orv"]);
      if (p) await play(p);
    } catch (e) {
      toast(errText(e), "error");
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="녹화" sub={takes ? `테이크 ${takes.length}개` : undefined}>
        <IconButton label="다시 읽기" onClick={refresh}>
          <RefreshCw size={15} />
        </IconButton>
        <Button icon={<FileUp size={15} />} onClick={openFile}>
          테이크 파일 열기
        </Button>
      </PageHeader>
      <Slate />
      <div className="flex min-h-0 flex-1 border-t border-line">
        <TakeTable takes={takes} />
        <Inspector takes={takes ?? []} />
      </div>
      <AnimDialog />
      {player && <Player ps={player} />}
    </div>
  );
}

// ---------------------------------------------------------------------------------------
// Slate
// ---------------------------------------------------------------------------------------

function Slate() {
  const scene = useApp((s) => s.scene);
  const rec = useApp((s) => s.tel?.recording);
  const fps = useApp((s) => s.settings?.recording.fps ?? 60);
  const editSettings = useApp((s) => s.editSettings);
  const dir = useApp((s) => s.recordingsDir || s.settings?.recording.dir || "");
  const slate = useSlate();

  if (rec?.active) {
    const names = rec.actors.map((id) => scene?.actors.find((a) => a.id === id)?.name).filter(Boolean);
    return (
      <div className="flex h-16 shrink-0 items-center gap-4 px-6">
        <span className="animate-rec size-2.5 shrink-0 rounded-full bg-rec" />
        <span className="num text-2xl font-semibold text-fg">{timecode(rec.elapsed_s, fps)}</span>
        <div className="min-w-0">
          <div className="truncate font-medium text-fg">{rec.take}</div>
          <div className="num truncate text-sm text-fg-3">
            {names.length ? names.join(", ") : "액터 없음"} · 샘플 {rec.frames.toLocaleString()}
          </div>
        </div>
        {rec.last_error && (
          <span className="flex min-w-0 items-center gap-1.5 text-sm text-err">
            <TriangleAlert size={14} className="shrink-0" />
            <span className="truncate">{rec.last_error}</span>
          </span>
        )}
        <div className="flex-1" />
        <span className="shrink-0 text-sm text-fg-3">
          <Kbd>Ctrl+R</Kbd>로 정지
        </span>
      </div>
    );
  }

  const fpsValue = [30, 60, 120].includes(Math.round(fps)) ? Math.round(fps) : 60;
  return (
    <div className="flex h-14 shrink-0 items-center gap-3 px-6">
      <span className="shrink-0 text-sm text-fg-3">다음 테이크</span>
      <Input value={slate.name} onChange={(e) => slate.set({ name: e.target.value })} placeholder="비우면 씬 이름 + 시각" className="w-52" />
      <ActorsPicker />
      <Segmented
        value={fpsValue}
        options={[
          [30, "30"],
          [60, "60"],
          [120, "120"],
        ]}
        onChange={(v) => editSettings((s) => (s.recording.fps = v))}
      />
      <span className="-ml-1 text-sm text-fg-3">fps</span>
      <div className="flex-1" />
      <span className="shrink-0 text-sm whitespace-nowrap text-fg-3">
        <Kbd>Ctrl+R</Kbd>로 녹화
      </span>
      <span className="h-5 w-px bg-line-strong" />
      <button
        title={`${dir}\n녹화 폴더 열기`}
        onClick={() => dir && api.openPath(dir).catch((e) => toast(errText(e), "error"))}
        className="flex h-8 min-w-0 items-center gap-2 rounded-lg px-2 text-sm text-fg-3 transition-colors hover:bg-hover hover:text-fg-2"
      >
        <FolderOpen size={15} className="shrink-0" />
        <span className="truncate">{shortPath(dir, 30)}</span>
      </button>
    </div>
  );
}

function ActorsPicker() {
  const scene = useApp((s) => s.scene);
  const slate = useSlate();
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  const actors = scene?.actors ?? [];
  const all = slate.actors == null;
  const chosen = slate.actors ?? [];
  const text = all
    ? "켜진 모든 액터"
    : chosen.length === 0
      ? "액터 없음"
      : actors
          .filter((a) => chosen.includes(a.id))
          .map((a) => a.name)
          .join(", ");
  return (
    <div className="relative">
      <button
        ref={ref}
        onClick={() => setOpen(!open)}
        className={cx(
          "flex h-[30px] max-w-[200px] items-center gap-2 rounded-lg bg-fill px-2.5 shadow-control transition-colors hover:bg-fill-hover",
          !all && chosen.length === 0 ? "text-warn" : "text-fg-2",
        )}
      >
        <Users size={14} className="shrink-0 text-fg-2" />
        <span className="truncate">{text}</span>
        <ChevronDown size={14} className="shrink-0 text-fg-2" />
      </button>
      {open && (
        <Popover anchor={ref} onClose={() => setOpen(false)} className="absolute top-full left-0 mt-1 w-64 p-1">
          <div className="flex h-8 items-center rounded-lg px-2 text-item hover:bg-menu-hi">
            <Checkbox checked={all} onChange={(v) => slate.set({ actors: v ? null : actors.filter((a) => a.enabled).map((a) => a.id) })}>
              켜진 모든 액터
            </Checkbox>
          </div>
          <div className="mx-1 my-1 h-px bg-white/8" />
          {actors.length === 0 && <div className="flex h-8 items-center px-2 text-fg-3">씬에 액터가 없어요</div>}
          {actors.map((a) => (
            <div key={a.id} className={cx("flex h-8 items-center rounded-lg px-2 text-item", all ? "pointer-events-none opacity-40" : "hover:bg-menu-hi")}>
              <Checkbox
                checked={all ? a.enabled : chosen.includes(a.id)}
                onChange={(v) => slate.set({ actors: v ? [...chosen, a.id] : chosen.filter((x) => x !== a.id) })}
              >
                <span className="flex items-center gap-2">
                  <span className="size-1.5 rounded-full" style={{ background: actorColor(scene, a.id) }} />
                  {a.name}
                  {!a.enabled && <span className="text-xs text-fg-4">꺼짐</span>}
                </span>
              </Checkbox>
            </div>
          ))}
        </Popover>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------------------
// Take table
// ---------------------------------------------------------------------------------------

const GRID = "grid grid-cols-[14px_minmax(0,1.6fr)_104px_104px_minmax(0,1fr)_72px_64px] items-center gap-x-4";

function TakeTable({ takes }: { takes: Take[] | null }) {
  const selected = useRec((s) => s.selected);
  const playingPath = useApp((s) => s.tel?.player?.path ?? null);
  const [menu, setMenu] = useState<{ take: Take; x: number; y: number } | null>(null);

  if (takes && takes.length === 0)
    return (
      <div className="flex min-w-0 flex-1 items-center justify-center pb-10">
        <Empty title="아직 녹화한 테이크가 없어요 (・ω・)" art={
            <div className="mb-3 flex w-72 justify-center border-b border-line-strong">
              <MascotPeek side="left" size={120} />
            </div>
          }>
          위쪽 녹화 버튼이나 <Kbd>Ctrl+R</Kbd>로 시작해 보세요. 테이크는 녹화 폴더에 저장돼요.
        </Empty>
      </div>
    );

  const openMenu = (take: Take, x: number, y: number) =>
    setMenu({ take, x: Math.min(x, window.innerWidth - 220), y: Math.min(y, window.innerHeight - 150) });

  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className={cx(GRID, "h-10 shrink-0 px-6 text-xs text-fg-4")}>
        <span />
        <span>이름</span>
        <span>날짜</span>
        <span className="text-right">길이</span>
        <span>트랙</span>
        <span>종류</span>
        <span />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-4 pb-4">
        {(takes ?? []).map((t) => {
          const playing = playingPath === t.path;
          const sel = selected === t.path;
          return (
            <div
              key={t.path}
              onClick={() => useRec.setState({ selected: t.path })}
              onDoubleClick={() => play(t.path)}
              onContextMenu={(e) => {
                e.preventDefault();
                useRec.setState({ selected: t.path });
                openMenu(t, e.clientX, e.clientY);
              }}
              className={cx(GRID, "group relative h-11 cursor-default rounded-lg px-3 text-sm transition-colors", sel ? "bg-selected" : "hover:bg-hover")}
            >
              <span className="flex justify-center">{playing && <Play size={11} className="fill-current text-fg-2" />}</span>
              <span className="truncate font-medium text-fg">{t.name}</span>
              <span className="num truncate text-fg-3">{dateTime(t.modified)}</span>
              <span className="num text-right text-fg-2">{t.duration_ms > 0 ? duration(t.duration_ms) : "—"}</span>
              <span className="truncate text-fg-3">{t.tracks.length ? t.tracks.join(", ") : "—"}</span>
              <span className={cx("truncate", t.kind === "recovered" ? "text-warn" : "text-fg-3")}>{KIND_LABEL[t.kind]}</span>
              <span className="flex justify-end gap-0.5 opacity-0 transition-opacity group-hover:opacity-100">
                <IconButton label="재생" className="size-7" onClick={(e) => (e.stopPropagation(), play(t.path))}>
                  <Play size={14} />
                </IconButton>
                <IconButton
                  label="더 보기"
                  className="size-7"
                  onClick={(e) => {
                    e.stopPropagation();
                    const r = e.currentTarget.getBoundingClientRect();
                    useRec.setState({ selected: t.path });
                    openMenu(t, r.right - 200, r.bottom + 4);
                  }}
                >
                  <Ellipsis size={15} />
                </IconButton>
              </span>
            </div>
          );
        })}
      </div>
      {menu && (
        <Popover onClose={() => setMenu(null)} className="fixed w-[200px]" style={{ left: menu.x, top: menu.y }}>
          <PopItem icon={<Play size={14} />} onClick={() => (setMenu(null), play(menu.take.path))}>
            재생
          </PopItem>
          <div className="mx-1 my-1 h-px bg-white/8" />
          <ExportItems path={menu.take.path} done={() => setMenu(null)} />
          <div className="mx-1 my-1 h-px bg-white/8" />
          <PopItem icon={<FolderOpen size={14} />} onClick={() => (setMenu(null), reveal(menu.take.path))}>
            폴더에서 보기
          </PopItem>
        </Popover>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------------------
// Inspector: take info and playback effects
// ---------------------------------------------------------------------------------------

const STEP_OPTS: [string, string][] = [
  ["2", "2"],
  ["3", "3"],
  ["4", "4"],
  ["23", "2-3"],
  ["34", "3-4"],
];
const stepKey = (m: StepMode) => (m === "off" ? "off" : m === "two_three" ? "23" : m === "three_four" ? "34" : String(m.every));
const stepMode = (k: string): StepMode => (k === "23" ? "two_three" : k === "34" ? "three_four" : { every: Number(k) });

function Inspector({ takes }: { takes: Take[] }) {
  const selected = useRec((s) => s.selected);
  const playingPath = useApp((s) => s.tel?.player?.path ?? null);
  const take = takes.find((t) => t.path === selected) ?? null;
  const playing = !!take && playingPath === take.path;

  return (
    <aside className="w-[340px] shrink-0 overflow-y-auto border-l border-line">
      <div className="flex h-14 items-center gap-2 pr-3 pl-6">
        <h2 className="min-w-0 flex-1 truncate text-base font-semibold">{take?.name ?? "테이크"}</h2>
        {playing && <span className="shrink-0 rounded-full border border-line-strong px-2 text-xs text-fg-3">재생 중</span>}
      </div>
      <div className="space-y-8 px-6 pt-1 pb-8">
        {take ? (
          <Section title="정보">
            <dl className="space-y-2 text-sm">
              {(
                [
                  ["종류", KIND_LABEL[take.kind]],
                  ["날짜", dateTime(take.modified)],
                  ["길이", take.duration_ms > 0 ? duration(take.duration_ms) : "—"],
                  ["트랙", take.tracks.length ? take.tracks.join(", ") : "—"],
                ] as [string, string][]
              ).map(([k, v]) => (
                <div key={k} className="flex gap-4">
                  <dt className="w-12 shrink-0 text-fg-3">{k}</dt>
                  <dd className={cx("num min-w-0 flex-1 truncate", k === "종류" && take.kind === "recovered" ? "text-warn" : "text-fg-2")}>{v}</dd>
                </div>
              ))}
              <div className="flex gap-4">
                <dt className="w-12 shrink-0 text-fg-3">파일</dt>
                <dd className="min-w-0 flex-1 truncate text-fg-2" title={take.path}>
                  {shortPath(take.path, 34)}
                </dd>
              </div>
            </dl>
            {take.kind === "recovered" && (
              <p className="text-sm text-desc">녹화가 끝나기 전에 앱이 닫혀서 임시 파일에서 되살린 테이크예요.</p>
            )}
            <div className="flex items-center gap-2 pt-1">
              {playing ? (
                <Button icon={<Square size={13} />} onClick={() => api.stopPlayback()}>
                  재생 정지
                </Button>
              ) : (
                <Button variant="primary" icon={<Play size={14} className="fill-current" />} onClick={() => play(take.path)}>
                  재생
                </Button>
              )}
              <ExportButton path={take.path} />
              <IconButton label="폴더에서 보기" onClick={() => reveal(take.path)}>
                <FolderOpen size={16} />
              </IconButton>
            </div>
          </Section>
        ) : (
          <p className="text-sm text-desc">테이크를 고르면 정보와 재생 옵션이 여기에 나와요. 두 번 누르면 바로 재생해요.</p>
        )}
        <FxSection />
      </div>
    </aside>
  );
}

function Slide({ label, help, value, text, onChange, ...r }: { label: string; help?: string; value: number; text: string; min: number; max: number; step?: number; log?: boolean; onChange(v: number): void }) {
  return (
    <div className="py-1.5">
      <div className="flex items-baseline justify-between gap-3">
        <span className="text-sm text-fg">{label}</span>
        <span className="num text-sm text-fg-2">{text}</span>
      </div>
      {help && <div className="text-xs text-desc">{help}</div>}
      <Range label={label} value={value} onChange={onChange} {...r} className="mt-2.5 mb-1 w-full" />
    </div>
  );
}

/// Playback filters, applied live to whatever is playing.
function FxSection() {
  const fx = useRec((s) => s.fx);
  const live = useApp((s) => !!s.tel?.player);
  const set = (p: Partial<Fx>) => {
    const next = { ...useRec.getState().fx, ...p };
    useRec.setState({ fx: next });
    if (useApp.getState().tel?.player) send({ cmd: "fx", fx: next });
  };
  const changed = JSON.stringify(fx) !== JSON.stringify(FX_DEFAULT);
  const sub = "ml-1 border-l border-line pl-4";
  return (
    <Section
      title="재생 효과"
      right={
        changed ? (
          <Button size="sm" variant="ghost" className="-mr-2" onClick={() => set(FX_DEFAULT)}>
            초기화
          </Button>
        ) : undefined
      }
    >
      <p className="-mt-1 text-sm text-desc">{live ? "재생 중인 테이크에 바로 적용돼요." : "재생을 시작하면 적용돼요."}</p>
      <div>
        <Field label="프레임 스텝" help="애니메이션처럼 끊어지는 느낌">
          <Switch label="프레임 스텝" checked={fx.step !== "off"} onChange={(v) => set({ step: v ? { every: 2 } : "off" })} />
        </Field>
        {fx.step !== "off" && (
          <div className={cx(sub, "flex h-11 items-center justify-between")}>
            <span className="text-sm text-fg">간격</span>
            <Segmented size="sm" value={stepKey(fx.step)} options={STEP_OPTS} onChange={(k) => set({ step: stepMode(k) })} />
          </div>
        )}
        <Field label="스무딩" help="앞뒤 프레임을 평균해요">
          <Switch label="스무딩" checked={fx.smooth} onChange={(v) => set({ smooth: v })} />
        </Field>
        {fx.smooth && (
          <div className={sub}>
            <Slide label="창 크기" value={fx.smooth_window} text={`${fx.smooth_window} 프레임`} min={3} max={31} onChange={(v) => set({ smooth_window: v })} />
            <Slide label="강도" value={fx.smooth_strength} text={fx.smooth_strength.toFixed(2)} min={0} max={1} step={0.01} onChange={(v) => set({ smooth_strength: v })} />
          </div>
        )}
        <Field label="노이즈 제거" help="One Euro 필터">
          <Switch label="노이즈 제거" checked={fx.denoise} onChange={(v) => set({ denoise: v })} />
        </Field>
        {fx.denoise && (
          <div className={sub}>
            <Slide
              label="cutoff"
              help="낮을수록 더 많이 걸러요"
              value={fx.denoise_min_cutoff}
              text={fx.denoise_min_cutoff.toFixed(2)}
              min={0.05}
              max={10}
              step={0.01}
              log
              onChange={(v) => set({ denoise_min_cutoff: v })}
            />
            <Slide
              label="beta"
              help="높을수록 빠른 움직임을 덜 걸러요"
              value={fx.denoise_beta}
              text={fx.denoise_beta.toFixed(2)}
              min={0}
              max={1}
              step={0.01}
              onChange={(v) => set({ denoise_beta: v })}
            />
          </div>
        )}
        {fx.smooth && fx.denoise && (
          <div className="flex min-h-10 items-center justify-between gap-4 py-1">
            <span className="text-fg">순서</span>
            <Segmented
              size="sm"
              value={fx.denoise_first ? 1 : 0}
              options={[
                [0, "스무딩 먼저"],
                [1, "노이즈 제거 먼저"],
              ]}
              onChange={(v) => set({ denoise_first: v === 1 })}
            />
          </div>
        )}
      </div>
    </Section>
  );
}

// ---------------------------------------------------------------------------------------
// Player: transport and lane timeline
// ---------------------------------------------------------------------------------------

function Player({ ps }: { ps: PlayerStatus }) {
  const fps = useApp((s) => s.settings?.recording.fps ?? 60);
  const looping = useRec((s) => s.looping);
  const speed = useRec((s) => s.speed);
  const range = useRec((s) => s.range);

  const toggle = useCallback(() => {
    const p = useApp.getState().tel?.player;
    if (!p) return;
    if (p.playing) send({ cmd: "pause" });
    else {
      if (p.finished) send({ cmd: "seek", ms: useRec.getState().range?.[0] ?? p.start_ms });
      send({ cmd: "play" });
    }
  }, []);

  // Space plays and pauses unless the user is typing.
  useEffect(() => {
    const typing = (e: KeyboardEvent) => !!(e.target as HTMLElement)?.closest?.("input,textarea,select,[contenteditable=true]");
    const down = (e: KeyboardEvent) => {
      if (e.code !== "Space" || e.repeat || e.ctrlKey || e.altKey || typing(e)) return;
      e.preventDefault();
      toggle();
    };
    // Keeps a focused button from also clicking on Space.
    const up = (e: KeyboardEvent) => e.code === "Space" && !typing(e) && e.preventDefault();
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
    };
  }, [toggle]);

  const setRange = (r: [number, number] | null) => {
    useRec.setState({ range: r });
    send({ cmd: "loop_range", range: r });
  };
  const pos = ps.position_ms;

  return (
    <div className="shrink-0 border-t border-line-strong bg-panel">
      <div className="flex h-14 items-center gap-1 px-5">
        <IconButton label="처음으로" onClick={() => send({ cmd: "seek", ms: range?.[0] ?? ps.start_ms })}>
          <SkipBack size={16} />
        </IconButton>
        <button
          title={ps.playing ? "일시정지 (Space)" : "재생 (Space)"}
          aria-label={ps.playing ? "일시정지" : "재생"}
          onClick={toggle}
          className="mx-1 flex size-9 items-center justify-center rounded-full bg-fg text-frame transition-colors hover:bg-white"
        >
          {ps.playing ? <Pause size={16} className="fill-current" /> : <Play size={16} className="ml-0.5 fill-current" />}
        </button>
        <IconButton label="재생 정지 · 실시간 입력으로 돌아가요" onClick={() => api.stopPlayback().catch((e) => toast(errText(e), "error"))}>
          <Square size={14} />
        </IconButton>
        <span className="mx-3 h-5 w-px bg-line-strong" />
        <span className="num text-lg font-semibold text-fg">{timecode((pos - ps.start_ms) / 1000, fps)}</span>
        <span className="num ml-1.5 text-sm text-fg-3">/ {timecode((ps.end_ms - ps.start_ms) / 1000, fps)}</span>
        <span className="ml-3 max-w-[200px] truncate text-sm text-fg-3">{ps.take}</span>
        {ps.finished && <span className="ml-2 shrink-0 text-sm text-fg-3">끝까지 재생했어요</span>}
        <span className="mx-3 h-5 w-px bg-line-strong" />
        <button
          onClick={() => {
            useRec.setState({ looping: !looping });
            send({ cmd: "loop", on: !looping });
          }}
          aria-pressed={looping}
          className={cx(
            "flex h-7 items-center gap-1.5 rounded-full px-3 text-sm font-medium transition-colors",
            looping ? "bg-tab text-fg" : "bg-raised text-muted hover:text-fg-2",
          )}
        >
          <Repeat size={14} /> 반복
        </button>
        <Button size="sm" variant="ghost" title="구간 시작을 지금 위치로" className="ml-1 w-7 px-0 font-medium" onClick={() => setRange([pos, Math.max(range?.[1] ?? ps.end_ms, pos + 1)])}>
          A
        </Button>
        <Button size="sm" variant="ghost" title="구간 끝을 지금 위치로" className="w-7 px-0 font-medium" onClick={() => setRange([Math.min(range?.[0] ?? ps.start_ms, pos - 1), pos])}>
          B
        </Button>
        {range && (
          <span className="ml-1 flex items-center gap-1 rounded-md border border-line-strong py-0.5 pr-1 pl-2.5 text-xs text-fg-2">
            <span className="num">
              {duration(range[0] - ps.start_ms)} – {duration(range[1] - ps.start_ms)}
            </span>
            <button title="구간 해제" aria-label="구간 해제" onClick={() => setRange(null)} className="flex size-5 items-center justify-center rounded-full text-fg-3 hover:bg-white/10 hover:text-fg-2">
              <X size={12} />
            </button>
          </span>
        )}
        <div className="flex-1" />
        <span className="mr-2 text-sm text-fg-3">속도</span>
        <Segmented
          size="sm"
          value={speed}
          options={[
            [0.5, "0.5×"],
            [1, "1×"],
            [2, "2×"],
          ]}
          onChange={(v) => {
            useRec.setState({ speed: v });
            send({ cmd: "speed", speed: v });
          }}
        />
      </div>
      <Timeline ps={ps} range={range} />
    </div>
  );
}

const HEAD_W = 200;
const PAD = 12;

function Timeline({ ps, range }: { ps: PlayerStatus; range: [number, number] | null }) {
  const scene = useApp((s) => s.scene);
  const curves = useCurves((s) => s.on);
  const ref = useRef<HTMLDivElement>(null);
  const [w, setW] = useState(0);
  const lastSeek = useRef(0);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const m = () => setW(el.clientWidth);
    m();
    const ro = new ResizeObserver(m);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const inner = Math.max(1, w - PAD * 2);
  const span = Math.max(1, ps.end_ms - ps.start_ms);
  const xOf = (t: number) => PAD + ((t - ps.start_ms) / span) * inner;
  const seekAt = (clientX: number, force = false) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    const now = performance.now();
    if (!force && now - lastSeek.current < 30) return;
    lastSeek.current = now;
    const f = Math.min(1, Math.max(0, (clientX - r.left - PAD) / inner));
    send({ cmd: "seek", ms: ps.start_ms + f * span });
  };
  const scrub = {
    onPointerDown: (e: React.PointerEvent<HTMLDivElement>) => {
      e.currentTarget.setPointerCapture(e.pointerId);
      seekAt(e.clientX, true);
    },
    onPointerMove: (e: React.PointerEvent<HTMLDivElement>) => e.buttons & 1 && seekAt(e.clientX),
    onPointerUp: (e: React.PointerEvent<HTMLDivElement>) => seekAt(e.clientX, true),
  };

  // Ruler: the smallest step that leaves 80px between labels; precision follows the step.
  const secs = span / 1000;
  const step = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120].find((s) => (s * inner) / secs >= 80) ?? 300;
  const dec = step >= 1 ? 0 : step >= 0.5 ? 1 : 2;
  const ticks: number[] = [];
  if (w > 0) for (let t = 0; t <= secs + 1e-6 && ticks.length < 500; t += step) ticks.push(t);
  const head = xOf(ps.position_ms);
  const gutter = "[scrollbar-gutter:stable]";

  return (
    <div className="select-none">
      <div className={cx("flex overflow-hidden border-t border-line", gutter)}>
        <div style={{ width: HEAD_W }} className="flex h-7 shrink-0 items-center border-r border-line pr-3 pl-4">
          <TimelineHead ps={ps} />
        </div>
        <div ref={ref} {...scrub} className="relative h-7 min-w-0 flex-1 cursor-pointer overflow-hidden bg-well">
          {range && <span className="absolute top-0 h-[3px] rounded-b-sm bg-fg-2" style={{ left: xOf(range[0]), width: Math.max(1, xOf(range[1]) - xOf(range[0])) }} />}
          {ticks.map((t) => {
            const x = xOf(ps.start_ms + t * 1000);
            return (
              <div key={t}>
                <span className="absolute top-3.5 bottom-0 w-px bg-white/15" style={{ left: x }} />
                <span className="num absolute top-0.5 text-[11px] text-fg-4" style={{ left: x + 4 }}>
                  {t.toFixed(dec)}s
                </span>
                {[1, 2, 3].map((k) => {
                  const xm = xOf(ps.start_ms + (t + (step / 4) * k) * 1000);
                  return xm < PAD + inner ? <span key={k} className="absolute top-5 bottom-0 w-px bg-white/8" style={{ left: xm }} /> : null;
                })}
              </div>
            );
          })}
          <span className="pointer-events-none absolute top-0 bottom-0 w-px bg-fg" style={{ left: head }} />
          <svg className="pointer-events-none absolute top-0" style={{ left: head - 5 }} width={11} height={7}>
            <path d="M0,0 H11 L5.5,7 Z" fill="var(--color-fg)" />
          </svg>
        </div>
      </div>
      {curves ? (
        <CurveView ps={ps} range={range} width={w} pad={PAD} grid={ticks.map((t) => ps.start_ms + t * 1000)} scrub={scrub} headWidth={HEAD_W} />
      ) : (
      <div className={cx("max-h-[180px] overflow-y-auto", gutter)}>
        {ps.tracks.map((tr, i) => {
          // Tracks are named after the actor they were recorded from; performer_id is the
          // body source's id, not the actor's, so match by name for the actor's colour.
          const color = actorColor(scene, scene?.actors.find((a) => a.name === tr.name)?.id ?? -1, i);
          const tip = `${tr.frames.toLocaleString()} 프레임 → ${tr.targets.join(", ") || "—"}`;
          return (
            <div key={i} className="flex h-9 border-t border-line">
              <div style={{ width: HEAD_W }} className="flex shrink-0 items-center gap-2.5 border-r border-line pr-2" title={tip}>
                <span className="h-full w-[3px] shrink-0" style={{ background: color }} />
                <span className={cx("min-w-0 flex-1 truncate pl-1.5 text-sm", tr.muted ? "text-fg-3 line-through decoration-fg-4" : "text-fg")}>{tr.name}</span>
                {tr.error && (
                  <span title={tr.error} className="text-err">
                    <TriangleAlert size={14} />
                  </span>
                )}
                <IconButton
                  label={tr.muted ? "이 트랙을 다시 보내요" : "이 트랙을 보내지 않아요"}
                  className="size-7"
                  onClick={() => send({ cmd: "mute", track: i, muted: !tr.muted })}
                >
                  {tr.muted ? <EyeOff size={14} /> : <Eye size={14} />}
                </IconButton>
              </div>
              <div {...scrub} className="relative min-w-0 flex-1 cursor-pointer overflow-hidden bg-well">
                {range && <span className="absolute inset-y-0 bg-white/[0.05]" style={{ left: xOf(range[0]), width: Math.max(1, xOf(range[1]) - xOf(range[0])) }} />}
                <span
                  className="absolute inset-y-[7px] rounded-md"
                  style={{ left: xOf(ps.start_ms), width: Math.max(2, xOf(ps.end_ms) - xOf(ps.start_ms)), background: color, opacity: tr.muted ? 0.18 : 0.55 }}
                />
                <span className="pointer-events-none absolute top-0 bottom-0 w-px bg-fg" style={{ left: head }} />
              </div>
            </div>
          );
        })}
      </div>
      )}
    </div>
  );
}
