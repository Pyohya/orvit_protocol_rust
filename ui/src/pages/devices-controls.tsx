// 장치/소품 인스펙터 폼 조각

import { type ReactNode, useEffect, useRef, useState } from "react";
import { ChevronRight, FolderOpen } from "lucide-react";
import { cx, IconButton, Input, StatusDot } from "../components/ui";
import { hz, rateClass } from "../lib/format";
import type { Discovered } from "../lib/types";

// 펼친 그룹. 장치를 바꿔도 유지
const opened = new Map<string, boolean>();

// 접히는 그룹. right는 헤더 줄에 붙고 눌러도 안 접힌다
export function Fold({
  id,
  title,
  open: initial = true,
  right,
  children,
}: {
  id: string;
  title: string;
  open?: boolean;
  right?: ReactNode;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(() => opened.get(id) ?? initial);
  const toggle = () => {
    opened.set(id, !open);
    setOpen(!open);
  };
  return (
    <section className="border-t border-line first:border-t-0">
      <div className="flex h-12 items-center gap-3">
        <button onClick={toggle} className="group flex h-full flex-1 items-center gap-2 text-left">
          <ChevronRight size={15} className={cx("text-fg-4 transition-transform duration-150 group-hover:text-fg-3", open && "rotate-90")} />
          <span className="font-medium text-fg-3 group-hover:text-fg-2">{title}</span>
        </button>
        {right}
      </div>
      {open && <div className="space-y-1 pb-5">{children}</div>}
    </section>
  );
}

// 경로처럼 긴 값용 세로 배치
export function StackField({ label, help, children }: { label: string; help?: string; children: ReactNode }) {
  return (
    <div className="space-y-2 py-1.5">
      <div>
        <div className="text-fg">{label}</div>
        {help && <div className="text-sm text-desc">{help}</div>}
      </div>
      {children}
    </div>
  );
}

// blur/Enter에서 반영. 치다 만 IP가 엔진으로 가지 않게
export function TextField({
  value,
  onChange,
  placeholder,
  className,
  list,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  className?: string;
  list?: string;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current && document.activeElement !== ref.current) ref.current.value = value;
  }, [value]);
  const commit = () => {
    const v = ref.current?.value.trim() ?? "";
    if (v !== value) onChange(v);
  };
  return (
    <Input
      ref={ref}
      defaultValue={value}
      placeholder={placeholder}
      spellCheck={false}
      list={list}
      onBlur={commit}
      onKeyDown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
      className={className}
    />
  );
}

// 경로 + 찾아보기 버튼
export function PathField({
  value,
  onChange,
  placeholder,
  pick,
  pickLabel,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder: string;
  pick: () => Promise<string | null>;
  pickLabel: string;
}) {
  return (
    <div className="flex items-center gap-1.5">
      <TextField value={value} onChange={onChange} placeholder={placeholder} className="flex-1" />
      <IconButton
        label={pickLabel}
        onClick={async () => {
          const p = await pick().catch(() => null);
          if (p) onChange(p);
        }}
      >
        <FolderOpen size={16} />
      </IconButton>
    </div>
  );
}

// 값 표시가 붙은 슬라이더
export function Range({
  value,
  onChange,
  min,
  max,
  step = 0.01,
  digits = 2,
  suffix = "",
  disabled,
}: {
  value: number;
  onChange: (v: number) => void;
  min: number;
  max: number;
  step?: number;
  digits?: number;
  suffix?: string;
  disabled?: boolean;
}) {
  const pct = ((Math.min(max, Math.max(min, value)) - min) / (max - min)) * 100;
  return (
    <div className={cx("flex items-center gap-3", disabled && "pointer-events-none opacity-40")}>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(Number(e.target.value))}
        style={{ background: `linear-gradient(to right, var(--color-fg-3) ${pct}%, rgb(255 255 255 / 0.1) ${pct}%)` }}
        className={cx(
          "h-1 w-32 cursor-pointer appearance-none rounded-full outline-none",
          "[&::-webkit-slider-thumb]:size-3.5 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full",
          "[&::-webkit-slider-thumb]:bg-fg [&::-webkit-slider-thumb]:shadow-[0_1px_3px_rgb(0_0_0/0.5)]",
          "focus-visible:[&::-webkit-slider-thumb]:ring-2 focus-visible:[&::-webkit-slider-thumb]:ring-accent/50",
        )}
      />
      <span className="num w-[58px] text-right text-sm text-fg-2">
        {value.toFixed(digits)}
        {suffix && <span className="text-fg-3">{suffix}</span>}
      </span>
    </div>
  );
}

// 소스에 지금 보이는 대상 (퍼포머, 기기, 트래커). rate가 없으면 레이트 열 생략
export function FoundList({ items, rate, empty }: { items: Discovered[]; rate?: (id: number) => number; empty: string }) {
  if (!items.length) return <p className="py-1 text-sm text-fg-3">{empty}</p>;
  const cols = rate ? "grid-cols-[12px_40px_minmax(0,1fr)_minmax(0,0.8fr)_56px]" : "grid-cols-[40px_minmax(0,1fr)_minmax(0,0.8fr)]";
  return (
    <div className="overflow-hidden rounded-lg border border-line">
      <div className={cx("grid h-8 items-center gap-x-3 border-b border-line px-3 text-xs text-fg-4", cols)}>
        {rate && <span />}
        <span>#</span>
        <span>이름</span>
        <span>정보</span>
        {rate && <span className="text-right">레이트</span>}
      </div>
      {items.map((d) => {
        const r = rate?.(d.id) ?? 0;
        return (
          <div key={d.id} className={cx("grid h-9 items-center gap-x-3 border-b border-line px-3 text-sm last:border-b-0", cols)}>
            {rate && <StatusDot health={r > 0.5 ? "live" : "waiting"} />}
            <span className="num text-fg-3">{d.id}</span>
            <span className="truncate text-fg">{d.name}</span>
            <span className="truncate text-fg-3">{d.detail}</span>
            {rate && <span className={cx("num text-right", rateClass(r))}>{hz(r)}</span>}
          </div>
        );
      })}
    </div>
  );
}
