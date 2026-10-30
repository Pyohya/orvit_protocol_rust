// 공통 컨트롤. 크기는 docs/design.md 기준

import {
  type ButtonHTMLAttributes,
  type InputHTMLAttributes,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, X } from "lucide-react";

export function cx(...c: (string | false | null | undefined)[]) {
  return c.filter(Boolean).join(" ");
}

type Variant = "primary" | "brand" | "secondary" | "ghost" | "danger";

// Linear처럼 버튼은 전부 pill
const VARIANT: Record<Variant, string> = {
  primary: "bg-brand text-white shadow-low hover:bg-brand-hover",
  brand: "bg-brand text-white shadow-low hover:bg-brand-hover",
  secondary: "bg-fill text-fg-2 shadow-control hover:bg-fill-hover hover:text-fg",
  ghost: "text-fg-3 hover:bg-hover hover:text-fg-2",
  danger: "bg-fill text-err shadow-control hover:bg-fill-hover",
};

export function Button({
  variant = "secondary",
  size = "md",
  icon,
  className,
  children,
  ...p
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: "sm" | "md" | "lg"; icon?: ReactNode }) {
  const h = size === "sm" ? "h-7 px-3 text-sm gap-1.5" : size === "lg" ? "h-10 px-5 gap-2" : "h-8 px-3.5 gap-1.5";
  return (
    <button
      {...p}
      className={cx(
        "inline-flex shrink-0 items-center justify-center rounded-full font-medium whitespace-nowrap transition-colors duration-100",
        "disabled:pointer-events-none disabled:opacity-40",
        h,
        VARIANT[variant],
        className,
      )}
    >
      {icon}
      {children}
    </button>
  );
}

export function IconButton({
  label,
  active,
  className,
  children,
  ...p
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string; active?: boolean }) {
  return (
    <button
      {...p}
      title={label}
      aria-label={label}
      className={cx(
        "inline-flex size-8 shrink-0 items-center justify-center rounded-full transition-colors duration-100",
        active ? "bg-selected text-fg" : "text-fg-3 hover:bg-hover hover:text-fg-2",
        "disabled:pointer-events-none disabled:opacity-40",
        className,
      )}
    >
      {children}
    </button>
  );
}

export function Input({ className, ...p }: InputHTMLAttributes<HTMLInputElement> & { ref?: React.Ref<HTMLInputElement> }) {
  return (
    <input
      {...p}
      className={cx(
        "h-8 min-w-0 rounded-lg border border-line-strong bg-well px-3 text-fg-2 shadow-low placeholder:text-fg-4",
        "outline-none transition-colors focus:border-[#5e69d1] disabled:opacity-50",
        className,
      )}
    />
  );
}

// blur나 Enter에서 반영. 안 그러면 395 치는 중에 3부터 들어간다
export function NumberInput({
  value,
  onChange,
  min,
  max,
  step = 1,
  className,
  suffix,
}: {
  value: number;
  onChange: (v: number) => void;
  min?: number;
  max?: number;
  step?: number;
  className?: string;
  suffix?: string;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current && document.activeElement !== ref.current) ref.current.value = String(value);
  }, [value]);
  const commit = () => {
    const v = Number(ref.current?.value);
    if (!Number.isFinite(v)) return;
    const c = Math.min(max ?? Infinity, Math.max(min ?? -Infinity, v));
    if (c !== value) onChange(c);
    if (ref.current) ref.current.value = String(c);
  };
  return (
    <span className="inline-flex items-center gap-1.5">
      <Input
        ref={ref}
        defaultValue={value}
        inputMode="decimal"
        step={step}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.currentTarget as HTMLInputElement).blur()}
        className={cx("num w-20 text-right", className)}
      />
      {suffix && <span className="text-sm text-fg-3">{suffix}</span>}
    </span>
  );
}

export function Switch({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <button
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className={cx(
        "relative inline-flex h-5 w-[30px] shrink-0 items-center rounded-full transition-colors duration-150",
        checked ? "bg-brand" : "bg-switch-off",
      )}
    >
      <span
        className={cx(
          "inline-block size-4 rounded-full bg-white shadow transition-transform duration-150",
          checked ? "translate-x-3" : "translate-x-0.5",
        )}
      />
    </button>
  );
}

export function Checkbox({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children?: ReactNode }) {
  return (
    <label className="inline-flex cursor-pointer items-center gap-2 text-fg-2">
      <span
        onClick={() => onChange(!checked)}
        className={cx(
          "inline-flex size-3.5 items-center justify-center rounded-[3px] border transition-colors",
          checked ? "border-brand bg-brand" : "border-check hover:border-fg-3",
        )}
      >
        {checked && (
          <svg viewBox="0 0 12 12" className="size-2.5 text-white">
            <path d="M2.5 6.2 5 8.5l4.5-5" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
          </svg>
        )}
      </span>
      {children && <span onClick={() => onChange(!checked)}>{children}</span>}
    </label>
  );
}

export function Segmented<T extends string | number>({
  value,
  options,
  onChange,
  size = "md",
}: {
  value: T;
  options: [T, string][];
  onChange: (v: T) => void;
  size?: "sm" | "md";
}) {
  return (
    <div className="inline-flex gap-1.5">
      {options.map(([v, label]) => (
        <button
          key={String(v)}
          onClick={() => onChange(v)}
          className={cx(
            "rounded-full px-2.5 text-sm font-medium transition-colors duration-100",
            size === "sm" ? "h-7" : "h-8",
            v === value ? "bg-tab text-fg" : "bg-raised text-muted hover:text-fg-2",
          )}
        >
          {label}
        </button>
      ))}
    </div>
  );
}

// [값, 라벨, 흐린 힌트(선택)]
export type SelectOption<T> = [T, string] | [T, string, string];

// Linear 드롭다운 실측값으로 만든 콤보박스 (docs/design.md)
export function Select<T extends string | number>({
  value,
  options,
  onChange,
  className,
  placeholder = "선택",
  disabled,
  title,
}: {
  value: T;
  options: SelectOption<T>[];
  onChange: (v: T) => void;
  className?: string;
  placeholder?: string;
  disabled?: boolean;
  title?: string;
}) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [pos, setPos] = useState<{ left: number; top: number; width: number; maxHeight: number; up: boolean } | null>(null);
  const typed = useRef({ text: "", at: 0 });
  const index = options.findIndex(([v]) => v === value);
  const current = options[index];

  const place = () => {
    const r = trigger.current?.getBoundingClientRect();
    if (!r) return;
    const want = Math.min(options.length * 32 + 8, 320);
    const below = window.innerHeight - r.bottom - 12;
    const up = below < Math.min(want, 200) && r.top > below;
    const maxHeight = Math.max(120, Math.min(want, up ? r.top - 12 : below));
    setPos({ left: r.left, top: up ? r.top - 4 - Math.min(want, maxHeight) : r.bottom + 4, width: r.width, maxHeight, up });
  };
  const show = (at = index) => {
    if (disabled) return;
    setActive(Math.max(0, at));
    place();
    setOpen(true);
  };
  const close = (refocus = true) => {
    setOpen(false);
    if (refocus) trigger.current?.focus();
  };
  const pick = (i: number) => {
    const o = options[i];
    if (o && o[0] !== value) onChange(o[0]);
    close();
  };

  useLayoutEffect(() => {
    if (!open) return;
    list.current?.focus();
    list.current?.querySelector<HTMLElement>(`[data-i="${active}"]`)?.scrollIntoView({ block: "nearest" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);
  useEffect(() => {
    if (!open) return;
    list.current?.querySelector<HTMLElement>(`[data-i="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active, open]);
  useEffect(() => {
    if (!open) return;
    const outside = (e: MouseEvent) => {
      const t = e.target as Node;
      if (!list.current?.contains(t) && !trigger.current?.contains(t)) close(false);
    };
    const move = (e: Event) => {
      if (list.current?.contains(e.target as Node)) return;
      place();
    };
    window.addEventListener("mousedown", outside);
    window.addEventListener("resize", move);
    window.addEventListener("scroll", move, true);
    return () => {
      window.removeEventListener("mousedown", outside);
      window.removeEventListener("resize", move);
      window.removeEventListener("scroll", move, true);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  // 타이핑으로 항목 이동
  const jump = (key: string) => {
    const now = Date.now();
    typed.current = { text: (now - typed.current.at < 700 ? typed.current.text : "") + key.toLowerCase(), at: now };
    const q = typed.current.text;
    const from = open ? active : index;
    for (let k = 1; k <= options.length; k++) {
      const i = (from + (q.length > 1 ? k - 1 : k)) % options.length;
      if (options[i][1].toLowerCase().startsWith(q)) return i;
    }
    return -1;
  };

  const onTriggerKey = (e: ReactKeyboardEvent) => {
    if (["Enter", " ", "ArrowDown", "ArrowUp"].includes(e.key)) {
      e.preventDefault();
      show(e.key === "ArrowUp" && index < 0 ? options.length - 1 : index);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const i = jump(e.key);
      if (i >= 0 && options[i][0] !== value) onChange(options[i][0]);
    }
  };
  const onListKey = (e: ReactKeyboardEvent) => {
    const last = options.length - 1;
    if (e.key === "ArrowDown") setActive((i) => Math.min(last, i + 1));
    else if (e.key === "ArrowUp") setActive((i) => Math.max(0, i - 1));
    else if (e.key === "Home") setActive(0);
    else if (e.key === "End") setActive(last);
    else if (e.key === "Enter" || e.key === " ") pick(active);
    else if (e.key === "Escape") close();
    else if (e.key === "Tab") close(false);
    else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const i = jump(e.key);
      if (i >= 0) setActive(i);
      return;
    } else return;
    if (e.key !== "Tab") e.preventDefault();
    e.stopPropagation();
  };

  return (
    <>
      <button
        ref={trigger}
        type="button"
        role="combobox"
        aria-expanded={open}
        aria-haspopup="listbox"
        aria-controls={open ? `${id}-list` : undefined}
        disabled={disabled}
        title={title}
        onClick={() => (open ? close(false) : show())}
        onKeyDown={onTriggerKey}
        className={cx(
          "relative inline-flex h-[30px] min-w-0 items-center rounded-lg bg-fill pr-7 pl-2.5 text-left text-fg-2 shadow-control outline-none transition-colors",
          "hover:bg-fill-hover focus-visible:shadow-[0_0_0_1px_#5e69d1] disabled:pointer-events-none disabled:opacity-45",
          open && "bg-fill-hover",
          className,
        )}
      >
        <span className="min-w-0 truncate">
          {current ? (
            <>
              {current[1]}
              {current[2] && <span className="ml-1 text-desc">{current[2]}</span>}
            </>
          ) : (
            <span className="text-fg-4">{placeholder}</span>
          )}
        </span>
        <ChevronDown size={14} className="pointer-events-none absolute right-2 text-fg-2" />
      </button>
      {open &&
        pos &&
        createPortal(
          <div
            ref={list}
            id={`${id}-list`}
            role="listbox"
            tabIndex={-1}
            aria-activedescendant={`${id}-${active}`}
            onKeyDown={onListKey}
            style={{ left: pos.left, top: pos.top, minWidth: pos.width, maxHeight: pos.maxHeight }}
            className={cx(
              "fixed z-[80] max-w-[420px] overflow-y-auto rounded-xl bg-menu py-1 shadow-menu outline-none",
              pos.up ? "origin-bottom" : "origin-top",
              "animate-pop-in",
            )}
          >
            {options.map(([v, label, hint], i) => {
              const chosen = v === value;
              return (
                <div
                  key={String(v)}
                  id={`${id}-${i}`}
                  data-i={i}
                  role="option"
                  aria-selected={chosen}
                  onMouseMove={() => active !== i && setActive(i)}
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => pick(i)}
                  className={cx(
                    "relative flex h-8 cursor-default items-center pr-[35px] pl-3 whitespace-nowrap text-item",
                    "before:absolute before:inset-y-0 before:right-1 before:left-1 before:-z-10 before:rounded-lg",
                    i === active && "before:bg-menu-hi",
                  )}
                >
                  <span className="relative truncate">
                    {label}
                    {hint && <span className="ml-1 text-hint">{hint}</span>}
                  </span>
                  {chosen && <Check size={15} className="absolute right-3 text-item" />}
                </div>
              );
            })}
          </div>,
          document.body,
        )}
    </>
  );
}

export type Health = "off" | "waiting" | "live" | "stale" | "error";

const HEALTH_LABEL: Record<Health, string> = { off: "꺼짐", waiting: "대기", live: "수신 중", stale: "끊김", error: "오류" };

// 채움 = 수신 중, 빈 원 = 대기/꺼짐, X = 오류
export function StatusDot({ health, className }: { health: Health; className?: string }) {
  if (health === "error")
    return (
      <svg viewBox="0 0 10 10" className={cx("size-2.5 shrink-0 text-err", className)} aria-label={HEALTH_LABEL[health]}>
        <path d="M2 2l6 6M8 2 2 8" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
      </svg>
    );
  const style: Record<Exclude<Health, "error">, string> = {
    live: "bg-ok",
    stale: "bg-warn",
    waiting: "border-[1.5px] border-warn",
    off: "border-[1.5px] border-fg-4",
  };
  return <span aria-label={HEALTH_LABEL[health]} className={cx("inline-block size-2 shrink-0 rounded-full", style[health], className)} />;
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="rounded-sm bg-fill px-1.5 py-px font-sans text-xs text-fg-3 shadow-control">{children}</kbd>;
}

// 제목 + 내용 묶음 (박스 없음)
export function Section({ title, right, children, className }: { title: string; right?: ReactNode; children: ReactNode; className?: string }) {
  return (
    <section className={cx("space-y-3", className)}>
      <div className="flex h-6 items-center justify-between">
        <h3 className="text-sm font-medium text-muted">{title}</h3>
        {right}
      </div>
      {children}
    </section>
  );
}

// 왼쪽 라벨, 오른쪽 컨트롤
export function Field({ label, help, children }: { label: string; help?: string; children: ReactNode }) {
  return (
    <div className="flex min-h-10 items-center justify-between gap-6 py-1">
      <div className="min-w-0">
        <div className="font-medium text-fg">{label}</div>
        {help && <div className="mt-0.5 text-sm break-keep text-desc">{help}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-2">{children}</div>
    </div>
  );
}

export function Card({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={cx("rounded-card bg-card shadow-card", className)}>{children}</div>;
}

export function Modal({
  open,
  onClose,
  width = 420,
  children,
  closable = true,
}: {
  open: boolean;
  onClose?: () => void;
  width?: number;
  children: ReactNode;
  closable?: boolean;
}) {
  useEffect(() => {
    if (!open || !closable) return;
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose?.();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [open, closable, onClose]);
  if (!open) return null;
  return (
    <div className="animate-fade-in fixed inset-x-0 top-11 bottom-0 z-50 flex items-center justify-center bg-black/60">
      <div style={{ width }} className="animate-pop-in relative rounded-xl bg-raised shadow-pop">
        {closable && onClose && (
          <IconButton label="닫기" onClick={onClose} className="absolute top-3 right-3">
            <X size={16} />
          </IconButton>
        )}
        {children}
      </div>
    </div>
  );
}

export function Empty({ title, children, art }: { title: string; children?: ReactNode; art?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 py-12 text-center">
      {art}
      <div className="font-medium text-fg-3">{title}</div>
      {children && <div className="max-w-sm text-sm break-keep text-desc">{children}</div>}
    </div>
  );
}
