// 레이트 스파크라인 (최근 30초). 전부 오른쪽 정렬이라 시간축이 같다

import { useLayoutEffect, useRef, useState } from "react";
import { cx } from "../components/ui";
import { SAMPLE_MS, SAMPLES } from "./overview-data";

export function Sparkline({
  data,
  unit,
  floor = 10,
  height = 32,
  surface = "var(--color-card)",
  focusable = true,
  className,
}: {
  data: number[];
  unit: string;
  // y축 최소 범위. 0.4 Hz 같은 값이 칸을 꽉 채우지 않게
  floor?: number;
  height?: number;
  // 끝점 테두리용 배경색
  surface?: string;
  // 다른 컨트롤 안에 들어갈 때 false (포커스는 바깥이 가짐)
  focusable?: boolean;
  className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [w, setW] = useState(0);
  const [hover, setHover] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => setW(e.contentRect.width));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const pad = 5;
  const top = Math.max(floor, ...data) * 1.15;
  const step = w > 0 ? (w - pad * 2) / (SAMPLES - 1) : 0;
  const offset = SAMPLES - data.length;
  const x = (i: number) => pad + (offset + i) * step;
  const y = (v: number) => pad + (height - pad * 2) * (1 - Math.max(0, v) / top);
  const last = data.length - 1;
  const live = data.length > 0 && data[last] > 0.5;
  const line = data.map((v, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`).join("");
  const base = height - pad;
  const stroke = data.some((v) => v > 0.5) ? "var(--color-fg-3)" : "var(--color-fg-4)";

  const pick = (clientX: number) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r || !step || !data.length) return;
    const i = Math.round((clientX - r.left - pad) / step) - offset;
    setHover(Math.min(last, Math.max(0, i)));
  };
  const shown = hover ?? null;
  const ago = shown != null ? ((last - shown) * SAMPLE_MS) / 1000 : 0;

  return (
    <div
      ref={ref}
      tabIndex={focusable ? 0 : undefined}
      aria-label={`최근 30초 ${unit}, 지금 ${Math.round(data[last] ?? 0)} ${unit}`}
      onPointerMove={(e) => pick(e.clientX)}
      onPointerLeave={() => setHover(null)}
      onFocus={() => data.length && setHover(last)}
      onBlur={() => setHover(null)}
      className={cx("relative min-w-0 outline-none", className)}
      style={{ height }}
    >
      {w > 0 && (
        <svg width={w} height={height} className="block overflow-visible">
          <line x1={pad} x2={w - pad} y1={base + 0.5} y2={base + 0.5} stroke="var(--color-line-strong)" strokeWidth={1} />
          {data.length > 1 && <path d={line} fill="none" stroke={stroke} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />}
          {shown != null && (
            <line x1={x(shown)} x2={x(shown)} y1={pad - 2} y2={base} stroke="var(--color-fg-4)" strokeWidth={1} />
          )}
          {live && shown == null && <circle cx={x(last)} cy={y(data[last])} r={4} fill="var(--color-fg-2)" stroke={surface} strokeWidth={2} />}
          {shown != null && <circle cx={x(shown)} cy={y(data[shown])} r={4} fill="var(--color-fg)" stroke={surface} strokeWidth={2} />}
        </svg>
      )}
      {shown != null && (
        <div
          className="pointer-events-none absolute bottom-full z-20 mb-1.5 -translate-x-1/2 rounded-lg bg-menu px-2 py-1 text-xs whitespace-nowrap shadow-menu"
          style={{ left: Math.min(Math.max(x(shown), 36), w - 36) }}
        >
          <span className="num font-medium text-fg">
            {Math.round(data[shown])} {unit}
          </span>
          <span className="ml-1.5 text-fg-3">{ago < 0.25 ? "지금" : `${ago.toFixed(ago < 10 ? 1 : 0)}초 전`}</span>
        </div>
      )}
    </div>
  );
}
