// 개요의 연결 카드: 장비 사진, 소스, 상태, 30초 레이트

import { cx, type Health, StatusDot } from "../components/ui";
import { Sparkline } from "./overview-charts";
import { useHistory } from "./overview-data";

const STATUS: Record<Health, string> = {
  live: "수신 중",
  waiting: "신호 없음",
  stale: "끊김",
  error: "오류",
  off: "설정 필요",
};

// 입력 슬롯 카드: 장비 사진, 소스, 30초 레이트
export function SlotCard({
  title,
  image,
  imageHeight,
  health: h,
  source,
  detail,
  rows,
}: {
  title: string;
  image: string;
  imageHeight: number;
  health: Health;
  source: string | null;
  detail?: string | null;
  rows: { label?: string; hist: string; value: number }[];
}) {
  const status = source == null ? STATUS.off : h === "off" ? "출력 꺼짐" : STATUS[h];
  return (
    <div className="flex min-w-0 flex-col overflow-hidden rounded-xl border border-line-strong bg-card">
      <div className="flex h-[132px] items-center justify-center px-4 pt-3">
        <img
          src={image}
          alt=""
          draggable={false}
          style={{ height: imageHeight }}
          className={cx(
            "max-w-[72%] object-contain select-none transition-[opacity,filter] duration-300",
            h === "live" ? "opacity-100" : h === "waiting" ? "opacity-60" : "opacity-25 grayscale",
          )}
        />
      </div>
      <div className="flex flex-1 flex-col border-t border-line px-4 pt-3 pb-4">
        <div className="flex items-center gap-2">
          <span className="font-medium text-fg">{title}</span>
          <StatusDot health={h} className="ml-auto" />
        </div>
        <div className={cx("mt-1 truncate", source ? "text-fg-2" : "text-fg-4")} title={source ?? undefined}>
          {source ?? "미지정"}
        </div>
        <div className={cx("truncate text-sm", h === "waiting" ? "text-warn" : "text-fg-3")}>
          {status}
          {detail && source && <span className="text-fg-3"> · {detail}</span>}
        </div>
        <div className="mt-auto pt-4">
          {rows.length === 1 ? (
            <RateRow big {...rows[0]} />
          ) : (
            <div className="space-y-1.5">
              {rows.map((r) => (
                <RateRow key={r.hist} {...r} />
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function RateRow({ label, hist, value, big }: { label?: string; hist: string; value: number; big?: boolean }) {
  const data = useHistory(hist);
  const v = value >= 0.5 ? Math.round(value) : null;
  if (!big)
    return (
      <div className="flex items-center gap-3">
        <div className="flex w-[104px] shrink-0 items-baseline">
          <span className="w-11 text-sm text-fg-3">{label}</span>
          <span className={cx("num font-semibold", v == null ? "text-fg-4" : "text-fg")}>{v ?? "—"}</span>
          <span className="ml-1 text-sm text-fg-3">Hz</span>
        </div>
        <Sparkline data={data} unit="Hz" height={22} className="flex-1" />
      </div>
    );
  return (
    <div className="flex items-end gap-3">
      <div className="w-[72px] shrink-0">
        <span className={cx("num text-xl font-semibold", v == null ? "text-fg-4" : "text-fg")}>{v ?? "—"}</span>
        <span className="ml-1 text-sm text-fg-3">Hz</span>
      </div>
      <Sparkline data={data} unit="Hz" height={44} className="flex-1" />
    </div>
  );
}
