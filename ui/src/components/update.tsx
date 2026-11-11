// 사이드바 맨 아래 버전 줄. 새 버전이 있으면 Codex처럼 "업데이트 가능 1.0.0 → 1.1.0"으로 바뀌고,
// 누르면 VS Code 업데이트 카드처럼 버전, 날짜, 노트와 다운로드 버튼이 뜬다.

import { useRef, useState } from "react";
import { ArrowUpCircle, ExternalLink } from "lucide-react";
import { api } from "../lib/api";
import { hasUpdate, skipVersion, useUpdate } from "../lib/update";
import { Popover } from "../pages/actors-parts";
import { Button, cx } from "./ui";

// 이번 실행 동안만 숨기기
let laterFor: string | null = null;

// rail: 사이드바를 접었을 때. 새 버전이 있을 때만 아이콘 하나가 남는다
export function SidebarVersion({ version, rail }: { version?: string; rail?: boolean }) {
  const status = useUpdate((s) => s.status);
  const [open, setOpen] = useState(false);
  const [, rerender] = useState(0);
  const btn = useRef<HTMLButtonElement>(null);
  if (!hasUpdate(status) || laterFor === status.latest.version) {
    return rail ? null : <div className="mt-3 px-2 text-xs text-fg-4">v{version ?? status?.current}</div>;
  }
  const r = status.latest;
  const date = r.published_at ? new Date(r.published_at).toLocaleDateString("ko-KR", { month: "long", day: "numeric" }) : null;
  const notes = r.notes.split("\n").map((l) => l.trim()).filter(Boolean).slice(0, 6);
  return (
    <div className="relative mt-2">
      <button
        ref={btn}
        onClick={() => setOpen((o) => !o)}
        title={rail ? `업데이트 가능 ${status.current} → ${r.version}` : undefined}
        className={cx("flex h-8 items-center gap-2 rounded-lg text-left transition-colors duration-100 hover:bg-hover", rail ? "w-8 justify-center" : "w-full px-2")}
      >
        <ArrowUpCircle size={15} className="shrink-0 text-accent" />
        {!rail && (
          <>
            <span className="font-medium text-fg-2">업데이트 가능</span>
            <span className="num ml-auto text-xs text-fg-4">
              {status.current} → {r.version}
            </span>
          </>
        )}
      </button>
      {open && (
        <Popover onClose={() => setOpen(false)} anchor={btn} className="absolute bottom-full left-0 mb-2 w-[300px] p-0">
          <div className="px-4 pt-3.5 pb-3">
            <div className="flex items-baseline justify-between gap-3">
              <span className="font-medium text-fg">Orvit Protocol {r.version}</span>
              {date && <span className="text-xs text-fg-4">{date}</span>}
            </div>
            <div className="num mt-1 text-sm text-fg-3">지금 쓰는 버전 {status.current}</div>
            {notes.length > 0 && (
              <ul className="mt-3 flex flex-col gap-1 text-sm text-fg-2">
                {notes.map((n, i) => (
                  <li key={i} className="break-keep">
                    {n.replace(/^[-*]\s*/, "")}
                  </li>
                ))}
              </ul>
            )}
            <div className="mt-4 flex items-center gap-2">
              <Button variant="primary" size="sm" onClick={() => api.openPath(r.download_url ?? r.url)}>
                다운로드
              </Button>
              {r.url && (
                <Button variant="ghost" size="sm" icon={<ExternalLink size={13} />} onClick={() => api.openPath(r.url)}>
                  릴리스 노트
                </Button>
              )}
            </div>
          </div>
          <div className="flex items-center justify-between border-t border-line-3 px-4 py-2 text-xs">
            <button className="text-fg-3 hover:text-fg-2" onClick={() => void skipVersion(r.version).then(() => setOpen(false))}>
              이 버전 건너뛰기
            </button>
            <button
              className="text-fg-3 hover:text-fg-2"
              onClick={() => {
                laterFor = r.version;
                setOpen(false);
                rerender((n) => n + 1);
              }}
            >
              나중에
            </button>
          </div>
        </Popover>
      )}
    </div>
  );
}
