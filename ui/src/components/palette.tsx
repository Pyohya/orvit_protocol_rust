// 빠른 이동 (Ctrl+K). 화면, 액터, 장치, 동작을 이름으로 찾아 바로 간다

import { type KeyboardEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Search } from "lucide-react";
import { cx, Kbd } from "./ui";

export interface Command {
  id: string;
  group: string;
  label: string;
  /** 오른쪽에 흐리게 붙는 설명 */
  hint?: string;
  keys?: string;
  icon?: ReactNode;
  run(): void;
}

export function Palette({ commands, onClose }: { commands: Command[]; onClose(): void }) {
  const [q, setQ] = useState("");
  const [active, setActive] = useState(0);
  const list = useRef<HTMLDivElement>(null);

  const found = useMemo(() => {
    const words = q.toLowerCase().split(/\s+/).filter(Boolean);
    if (!words.length) return commands;
    return commands.filter((c) => {
      const text = `${c.label} ${c.group} ${c.hint ?? ""}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  }, [q, commands]);

  useEffect(() => setActive(0), [q]);
  useEffect(() => {
    list.current?.querySelector(`[data-i="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const run = (c: Command | undefined) => {
    if (!c) return;
    onClose();
    c.run();
  };
  const onKey = (e: KeyboardEvent) => {
    // 한글 조합 중의 Enter는 글자 확정이라 넘긴다
    if (e.nativeEvent.isComposing) return;
    if (e.key === "ArrowDown") setActive((i) => Math.min(found.length - 1, i + 1));
    else if (e.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
    else if (e.key === "Enter") run(found[active]);
    else if (e.key === "Escape") onClose();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  let group = "";
  return createPortal(
    <div className="animate-fade-in fixed inset-0 z-[70] flex items-start justify-center bg-black/45 pt-[14vh]" onMouseDown={onClose}>
      <div className="animate-pop-in w-[580px] overflow-hidden rounded-xl bg-menu shadow-pop" onMouseDown={(e) => e.stopPropagation()}>
        <div className="flex h-12 items-center gap-3 border-b border-line-3 px-4">
          <Search size={16} className="shrink-0 text-hint" />
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            onKeyDown={onKey}
            placeholder="화면, 액터, 장치, 동작 찾기"
            spellCheck={false}
            className="h-full min-w-0 flex-1 bg-transparent text-fg outline-none placeholder:text-fg-3"
          />
          <Kbd>Esc</Kbd>
        </div>
        <div ref={list} className="max-h-[392px] overflow-y-auto p-1">
          {found.length === 0 && <div className="flex h-16 items-center justify-center text-sm text-hint">'{q.trim()}'에 맞는 것이 없어요</div>}
          {found.map((c, i) => {
            const head = c.group !== group;
            group = c.group;
            return (
              <div key={c.id}>
                {head && <div className={cx("px-2.5 pb-1 text-xs text-hint", i === 0 ? "pt-1.5" : "pt-3")}>{c.group}</div>}
                <button
                  data-i={i}
                  onMouseMove={() => active !== i && setActive(i)}
                  onClick={() => run(c)}
                  className={cx("flex h-9 w-full items-center gap-2.5 rounded-lg px-2.5 text-left text-item", i === active && "bg-menu-hi")}
                >
                  <span className="flex w-4 shrink-0 justify-center text-hint">{c.icon}</span>
                  <span className="min-w-0 truncate">{c.label}</span>
                  {c.hint && <span className="min-w-0 truncate text-sm text-hint">{c.hint}</span>}
                  {c.keys && <span className="num ml-auto shrink-0 text-xs text-hint">{c.keys}</span>}
                </button>
              </div>
            );
          })}
        </div>
      </div>
    </div>,
    document.body,
  );
}
