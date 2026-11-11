// 액터/녹화 페이지 공용: 액터 색, 팝오버, 슬라이더

import { type ReactNode, type RefObject, useEffect, useRef } from "react";
import { cx } from "../components/ui";
import type { Scene } from "../lib/types";

// 액터 색. 상태색, 브랜드색과 안 겹치게 고름. 얇은 줄, 연결선, 타임라인 클립에만 쓰고 글자 배경으로는 안 쓴다
export const ACTOR_COLORS = ["#c98a5a", "#4fa5a0", "#9a8ad0", "#c4a64e", "#6a9cd6", "#b47ab8", "#a2ae5a", "#a39e93"];

// id 말고 씬 안 순서로 색을 정한다. id가 커져도 색이 안 바뀌게
export function actorColor(scene: Scene | null, id: number, fallback = 0): string {
  const i = scene?.actors.findIndex((a) => a.id === id) ?? -1;
  return ACTOR_COLORS[(i >= 0 ? i : fallback) % ACTOR_COLORS.length];
}

// 액터 색 표시. 상태 점(동그라미)과 헷갈리지 않게 네모로 그린다
export function Swatch({ color, className }: { color: string; className?: string }) {
  return <span className={cx("inline-block size-2 shrink-0 rounded-[2.5px]", className)} style={{ background: color }} />;
}

// 바깥 클릭이나 Esc로 닫히는 메뉴. anchor 클릭은 무시해서 연 버튼으로 다시 닫을 수 있다
export function Popover({
  onClose,
  anchor,
  className,
  style,
  children,
}: {
  onClose(): void;
  anchor?: RefObject<HTMLElement | null>;
  className?: string;
  style?: React.CSSProperties;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const down = (e: MouseEvent) => {
      const t = e.target as Node;
      if (ref.current?.contains(t) || anchor?.current?.contains(t)) return;
      close.current();
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && close.current();
    window.addEventListener("mousedown", down);
    window.addEventListener("keydown", key);
    return () => {
      window.removeEventListener("mousedown", down);
      window.removeEventListener("keydown", key);
    };
  }, [anchor]);
  return (
    <div
      ref={ref}
      style={style}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      className={cx("animate-pop-in z-40 rounded-xl bg-menu p-1 shadow-menu", className)}
    >
      {children}
    </div>
  );
}

export function PopItem({
  icon,
  danger,
  disabled,
  onClick,
  children,
  right,
}: {
  icon?: ReactNode;
  danger?: boolean;
  disabled?: boolean;
  onClick(): void;
  children: ReactNode;
  right?: ReactNode;
}) {
  return (
    <button
      disabled={disabled}
      onClick={onClick}
      className={cx(
        "flex h-8 w-full items-center gap-2.5 rounded-lg px-2.5 text-left text-sm disabled:pointer-events-none disabled:opacity-40",
        danger ? "text-err hover:bg-menu-hi" : "text-item hover:bg-menu-hi",
      )}
    >
      {icon && <span className={cx("flex w-4 justify-center", !danger && "text-hint")}>{icon}</span>}
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {right}
    </button>
  );
}

// log면 로그 눈금 (min > 0)
export function Range({
  value,
  min,
  max,
  step = 1,
  log,
  onChange,
  className,
  label,
}: {
  value: number;
  min: number;
  max: number;
  step?: number;
  log?: boolean;
  onChange(v: number): void;
  className?: string;
  label?: string;
}) {
  const clamp = (v: number) => Math.min(max, Math.max(min, v));
  const pos = Math.min(1, Math.max(0, log ? Math.log(clamp(value) / min) / Math.log(max / min) : (clamp(value) - min) / (max - min)));
  const pct = `${(pos * 100).toFixed(2)}%`;
  return (
    <input
      type="range"
      aria-label={label}
      min={0}
      max={1000}
      step={1}
      value={Math.round(pos * 1000)}
      onChange={(e) => {
        const p = Number(e.target.value) / 1000;
        const raw = log ? min * Math.pow(max / min, p) : min + p * (max - min);
        const v = clamp(Math.round(raw / step) * step);
        onChange(Number(v.toFixed(6)));
      }}
      style={{ background: `linear-gradient(to right, var(--color-fg-3) ${pct}, rgb(255 255 255 / 0.1) ${pct})` }}
      className={cx(
        "h-1 w-28 cursor-pointer appearance-none rounded-full outline-none",
        "[&::-webkit-slider-thumb]:size-3.5 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full",
        "[&::-webkit-slider-thumb]:bg-white [&::-webkit-slider-thumb]:shadow-[0_1px_3px_rgb(0_0_0/0.5)]",
        "focus-visible:[&::-webkit-slider-thumb]:ring-2 focus-visible:[&::-webkit-slider-thumb]:ring-accent/60",
        className,
      )}
    />
  );
}
