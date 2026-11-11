// 로그 페이지. 레벨 토글이 개수 표시를 겸한다

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Copy, FolderOpen, Search, Trash2, X } from "lucide-react";
import { api } from "../lib/api";
import { useApp } from "../lib/store";
import { useLogs } from "../lib/logs";
import type { LogLine } from "../lib/types";
import { PageHeader } from "../screens/Workspace";
import { Button, Checkbox, cx, Empty, IconButton, Input, StatusDot } from "../components/ui";

type Level = "error" | "warn" | "info" | "debug";

const LEVELS: { key: Level; label: string }[] = [
  { key: "error", label: "오류" },
  { key: "warn", label: "경고" },
  { key: "info", label: "정보" },
  { key: "debug", label: "디버그" },
];

const NAME: Record<LogLine["level"], string> = { error: "오류", warn: "경고", info: "정보", debug: "디버그", trace: "추적" };

const SHOW_MAX = 2000;

// format.clock()은 ko-KR에서 "1시 39분 43초"로 나와서 열이 너무 넓어진다
const hms = (secs: number) => {
  const d = new Date(secs * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
};

const levelOf = (l: LogLine): Level => (l.level === "trace" ? "debug" : l.level);

let lastOn: Record<Level, boolean> = { error: true, warn: true, info: true, debug: false };

export default function Logs() {
  const lines = useLogs((s) => s.lines);
  const markSeen = useLogs((s) => s.markSeen);
  const info = useApp((s) => s.info);
  const toast = useApp((s) => s.toast);
  const [on, setOnState] = useState(lastOn);
  const [query, setQuery] = useState("");
  const [follow, setFollow] = useState(true);
  const [selected, setSelected] = useState<number | null>(null);
  const search = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);

  // 페이지가 열려 있는 동안 온 건 읽은 걸로
  useEffect(() => markSeen(), [markSeen, lines.length]);

  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        search.current?.focus();
        search.current?.select();
      } else if (e.key === "Escape" && document.activeElement !== search.current) {
        setSelected(null);
      }
    };
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, []);

  const toggle = (l: Level) => {
    lastOn = { ...on, [l]: !on[l] };
    setOnState(lastOn);
  };

  const counts = useMemo(() => {
    const c: Record<Level, number> = { error: 0, warn: 0, info: 0, debug: 0 };
    for (const l of lines) c[levelOf(l)]++;
    return c;
  }, [lines]);

  const q = query.trim().toLowerCase();
  const shown = useMemo(() => {
    const f = lines.filter((l) => on[levelOf(l)] && (!q || l.message.toLowerCase().includes(q) || l.target.toLowerCase().includes(q)));
    return f.length > SHOW_MAX ? f.slice(-SHOW_MAX) : f;
  }, [lines, on, q]);

  useLayoutEffect(() => {
    if (follow && list.current) list.current.scrollTop = list.current.scrollHeight;
  }, [shown, follow]);

  const detail = selected == null ? null : lines.find((l) => l.seq === selected) ?? null;

  const copy = async (l: LogLine) => {
    try {
      await navigator.clipboard.writeText(`${hms(l.at)} ${NAME[l.level]} ${l.target} ${l.message}`);
      toast("클립보드에 복사했어요", "ok");
    } catch {
      toast("복사하지 못했어요", "error");
    }
  };

  const clear = async () => {
    await useLogs.getState().clear();
    setSelected(null);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="로그" sub={lines.length ? `${lines.length.toLocaleString()}줄` : undefined}>
        <Button variant="ghost" icon={<FolderOpen size={15} />} disabled={!info?.logs_dir} onClick={() => info && api.openPath(info.logs_dir)}>
          로그 폴더
        </Button>
        <IconButton label="목록 지우기" onClick={clear} disabled={!lines.length}>
          <Trash2 size={15} />
        </IconButton>
      </PageHeader>

      <div className="flex shrink-0 items-center gap-2 px-6 py-3">
        {LEVELS.map(({ key, label }) => (
          <LevelChip key={key} level={key} label={label} count={counts[key]} on={on[key]} onClick={() => toggle(key)} />
        ))}
        <div className="relative ml-3">
          <Search size={14} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-fg-4" />
          <Input ref={search} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="검색 (Ctrl+F)" className="w-64 pl-8" />
        </div>
        <div className="flex-1" />
        <Checkbox checked={follow} onChange={setFollow}>
          <span className="text-sm text-fg-3">자동 스크롤</span>
        </Checkbox>
      </div>

      <div className="mx-6 grid h-8 shrink-0 grid-cols-[20px_76px_180px_1fr] items-center gap-3 border-b border-line px-2 text-xs text-fg-4">
        <span />
        <span>시각</span>
        <span>출처</span>
        <span>내용</span>
      </div>

      <div
        ref={list}
        onScroll={(e) => {
          const el = e.currentTarget;
          const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
          if (atBottom !== follow) setFollow(atBottom);
        }}
        className="min-h-0 flex-1 overflow-y-auto px-6 py-1"
      >
        {shown.length === 0 ? (
          <Empty title={lines.length ? "필터에 맞는 로그가 없어요" : "로그가 없어요"}>
            {lines.length ? "다른 단계를 켜거나 검색어를 지워 보세요." : "앱이 남기는 기록이 여기에 쌓여요."}
          </Empty>
        ) : (
          shown.map((l) => <Row key={l.seq} line={l} active={l.seq === selected} onClick={() => setSelected(l.seq === selected ? null : l.seq)} />)
        )}
      </div>

      {detail && (
        <div className="flex h-[180px] shrink-0 flex-col border-t border-line bg-well/60">
          <div className="flex h-11 shrink-0 items-center gap-3 px-6">
            <Glyph level={detail.level} />
            <span className="num text-sm text-fg-3">{hms(detail.at)}</span>
            <span className={cx("text-sm font-medium", tone(detail.level))}>{NAME[detail.level]}</span>
            <span className="truncate text-sm text-fg-3">{detail.target}</span>
            <div className="flex-1" />
            <Button size="sm" variant="ghost" icon={<Copy size={14} />} onClick={() => copy(detail)}>
              복사
            </Button>
            <IconButton label="닫기 (Esc)" onClick={() => setSelected(null)} className="size-7">
              <X size={15} />
            </IconButton>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-4">
            <pre className="font-mono text-[13px] leading-relaxed break-words whitespace-pre-wrap text-fg-2 select-text">{detail.message}</pre>
          </div>
        </div>
      )}
    </div>
  );
}

function tone(l: LogLine["level"]) {
  return l === "error" ? "text-err" : l === "warn" ? "text-warn" : l === "info" ? "text-fg-2" : "text-fg-3";
}

function Glyph({ level }: { level: LogLine["level"] }) {
  if (level === "error") return <StatusDot health="error" />;
  if (level === "warn") return <StatusDot health="stale" />;
  // 정보와 디버그 줄은 표시 없이 비워 둔다. 점은 경고와 오류에만
  return <span className="inline-block size-1" />;
}

function LevelChip({ level, label, count, on, onClick }: { level: Level; label: string; count: number; on: boolean; onClick: () => void }) {
  const hot = on && count > 0 && (level === "error" || level === "warn");
  return (
    <button
      onClick={onClick}
      aria-pressed={on}
      className={cx(
        "flex h-7 items-center gap-1.5 rounded-full px-2.5 text-sm font-medium transition-colors duration-100",
        on ? "bg-tab text-fg" : "bg-raised text-muted hover:text-fg-2",
      )}
    >
      {hot && <span className={cx("size-1.5 rounded-full", level === "error" ? "bg-err" : "bg-warn")} />}
      {label}
      <span className={cx("num font-normal", on ? "text-fg-3" : "text-fg-4")}>{count.toLocaleString()}</span>
    </button>
  );
}

function Row({ line, active, onClick }: { line: LogLine; active: boolean; onClick: () => void }) {
  const first = line.message.split("\n", 1)[0];
  return (
    <div
      onClick={onClick}
      className={cx(
        "grid h-7 cursor-default grid-cols-[20px_76px_180px_1fr] items-center gap-3 rounded-md px-2 text-sm [contain-intrinsic-size:auto_28px] [content-visibility:auto]",
        active ? "bg-selected" : "hover:bg-hover",
      )}
    >
      <span className="flex justify-center">
        <Glyph level={line.level} />
      </span>
      <span className="num text-fg-3">{hms(line.at)}</span>
      <span className="truncate text-fg-3">{line.target}</span>
      <span className={cx("truncate", tone(line.level))}>{first}</span>
    </div>
  );
}
