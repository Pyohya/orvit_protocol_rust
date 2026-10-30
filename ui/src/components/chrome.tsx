// 타이틀 바, 토스트, 로그인/허브/빈 화면에서 같이 쓰는 캐릭터 그림

import { type ReactNode, useEffect, useState } from "react";
import { Copy, Minus, Square, X } from "lucide-react";
import { win } from "../lib/api";
import { useApp } from "../lib/store";
import { cx, StatusDot } from "./ui";
import logo from "../assets/logo-mark.png";
import leftOpen from "../assets/login/left_open.png";
import leftClose from "../assets/login/left_close.png";
import rightOpen from "../assets/login/right_open.png";
import rightClose from "../assets/login/right_close.png";

export const MASCOT = { leftOpen, leftClose, rightOpen, rightClose };

// 44px. 빈 곳 드래그로 창 이동, 더블클릭으로 최대화
export function TitleBar({ left, right }: { left?: ReactNode; right?: ReactNode }) {
  const [max, setMax] = useState(false);
  useEffect(() => {
    win.isMaximized().then(setMax);
    const r = () => win.isMaximized().then(setMax);
    window.addEventListener("resize", r);
    return () => window.removeEventListener("resize", r);
  }, []);
  return (
    <header data-tauri-drag-region className="flex h-11 shrink-0 items-center gap-2 pl-4 select-none">
      <div className="pointer-events-none flex items-center gap-2">
        <img src={logo} alt="" className="size-[18px]" />
        <span className="font-semibold text-fg">Orvit</span>
      </div>
      {left}
      <div data-tauri-drag-region className="h-full flex-1" />
      {right}
      <div className="flex h-full">
        <WinButton label="최소화" onClick={() => win.minimize()}>
          <Minus size={15} strokeWidth={1.5} />
        </WinButton>
        <WinButton label={max ? "이전 크기로" : "최대화"} onClick={() => win.toggleMaximize()}>
          {max ? <Copy size={13} strokeWidth={1.5} className="-scale-x-100" /> : <Square size={12} strokeWidth={1.5} />}
        </WinButton>
        <WinButton label="닫기" danger onClick={() => win.close()}>
          <X size={16} strokeWidth={1.5} />
        </WinButton>
      </div>
    </header>
  );
}

function WinButton({ label, danger, onClick, children }: { label: string; danger?: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button
      title={label}
      aria-label={label}
      onClick={onClick}
      className={cx("flex h-full w-12 items-center justify-center text-fg-3 transition-colors", danger ? "hover:bg-[#c42b1c] hover:text-white" : "hover:bg-hover hover:text-fg-2")}
    >
      {children}
    </button>
  );
}

export function Toasts() {
  const toasts = useApp((s) => s.toasts);
  return (
    <div className="pointer-events-none fixed right-4 bottom-10 z-[60] flex w-[380px] flex-col gap-2">
      {toasts.map((t) => (
        <div key={t.id} className="animate-pop-in flex items-start gap-2.5 rounded-xl bg-menu px-3.5 py-3 shadow-menu">
          <StatusDot health={t.kind === "error" ? "error" : "live"} className="mt-1.5" />
          <span className="text-fg-2">{t.text}</span>
        </div>
      ))}
    </div>
  );
}

// 캐릭터 말풍선 (꼬리는 왼쪽 아래)
export function Bubble({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={cx(className?.includes("absolute") ? "" : "relative", "w-max rounded-xl bg-menu px-3 py-1.5 text-sm text-fg-2 shadow-menu", className)}>
      {children}
      <span className="absolute -bottom-[6px] left-4 size-2.5 rotate-45 border-r border-b border-[#3f4044] bg-menu" />
    </div>
  );
}

// 빈 화면, 오류용 캐릭터. 패널 아래 가장자리에 걸쳐서 아래가 잘린다
export function MascotPeek({ side = "left", cover = false, size = 120 }: { side?: "left" | "right"; cover?: boolean; size?: number }) {
  const src = side === "left" ? (cover ? leftClose : leftOpen) : cover ? rightClose : rightOpen;
  return <img src={src} alt="" style={{ height: size }} className="pointer-events-none select-none" />;
}
