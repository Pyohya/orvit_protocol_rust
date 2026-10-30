// 개요 카드들

import { Clapperboard, Plus } from "lucide-react";
import { useApp } from "../lib/store";
import { useSlate } from "../lib/slate";
import { DEVICES, enabled, health, rate, statusText } from "../lib/devices";
import { timecode } from "../lib/format";
import type { Actor, Settings, Telemetry } from "../lib/types";
import { Button, Card, cx, type Health, Kbd, StatusDot } from "../components/ui";
import { actorColor } from "./actors-parts";
import { Sparkline } from "./overview-charts";
import { type Slot, slotHealth, slotRate, slotSource, useHistory } from "./overview-data";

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

// 왼쪽 액터 목록
export function ActorList({
  actors,
  selected,
  settings,
  tel,
  onSelect,
  onAdd,
}: {
  actors: Actor[];
  selected: number | null;
  settings: Settings;
  tel: Telemetry | null;
  onSelect(id: number): void;
  onAdd(): void;
}) {
  const scene = useApp((s) => s.scene);
  return (
    <div className="space-y-px">
      {actors.map((a, i) => {
        const sel = a.id === selected;
        return (
          <button
            key={a.id}
            onClick={() => onSelect(a.id)}
            onDoubleClick={() => useApp.setState({ focusActor: a.id, page: "actors" })}
            title="두 번 누르면 액터 화면으로 가요"
            className={cx(
              "flex h-14 w-full items-center gap-3 rounded-lg pr-3 pl-2.5 text-left transition-colors duration-100",
              sel ? "bg-selected" : "hover:bg-hover",
            )}
          >
            <span className="h-8 w-[3px] shrink-0 rounded-full" style={{ background: actorColor(scene, a.id, i) }} />
            <span className="min-w-0 flex-1">
              <span className={cx("block truncate font-medium", a.enabled ? "text-fg" : "text-fg-3")}>{a.name || "이름 없음"}</span>
              <span className="num block truncate text-sm text-fg-3">
                {a.enabled ? `:${a.outputs[0]?.port ?? "—"}` : "출력 꺼짐"}
              </span>
            </span>
            <SlotTicks actor={a} settings={settings} tel={tel} />
          </button>
        );
      })}
      <button
        onClick={onAdd}
        className="flex h-10 w-full items-center gap-2.5 rounded-lg px-3 text-sm text-fg-3 transition-colors duration-100 hover:bg-hover hover:text-fg-2"
      >
        <Plus size={15} />
        액터 추가
      </button>
    </div>
  );
}

const TICKS: [Slot, string][] = [
  ["body", "바디"],
  ["face", "얼굴"],
  ["left", "왼손"],
  ["right", "오른손"],
];

// 슬롯별 막대: 초록 수신 중, 노랑 끊김, 흐림 미지정
function SlotTicks({ actor, settings, tel }: { actor: Actor; settings: Settings; tel: Telemetry | null }) {
  return (
    <span className="flex shrink-0 items-center gap-[3px]">
      {TICKS.map(([slot, label]) => {
        const h = slotHealth(actor, slot, settings, tel);
        return (
          <span
            key={slot}
            title={`${label}: ${slotSource(actor, slot, settings, tel) ?? "미지정"} · ${h === "live" ? `${Math.round(slotRate(actor, slot, tel))} Hz` : STATUS[h]}`}
            className={cx("h-3.5 w-1 rounded-full", h === "live" ? "bg-ok" : h === "waiting" ? "bg-warn" : "bg-line-strong")}
          />
        );
      })}
    </span>
  );
}

// 소품과 트래킹 상태
export function PropList({ settings, tel }: { settings: Settings; tel: Telemetry | null }) {
  const props = settings.props.props;
  if (!props.length)
    return (
      <button
        onClick={() => useApp.getState().setPage("props")}
        className="flex h-10 w-full items-center gap-2.5 rounded-lg px-3 text-sm text-fg-3 transition-colors duration-100 hover:bg-hover hover:text-fg-2"
      >
        <Plus size={15} />
        소품 추가
      </button>
    );
  return (
    <div className="space-y-px">
      {props.map((p) => {
        const t = tel?.props.find((x) => x.name === p.name);
        const h: Health = !settings.props.enabled ? "off" : t?.tracked ? "live" : p.source ? "waiting" : "off";
        return (
          <button
            key={p.id}
            onClick={() => useApp.getState().setPage("props")}
            className="flex h-9 w-full items-center gap-2.5 rounded-lg px-3 text-left transition-colors duration-100 hover:bg-hover"
          >
            <StatusDot health={h} />
            <span className="min-w-0 flex-1 truncate text-fg">{p.name}</span>
            <span className="num text-sm text-fg-3">{t?.tracked ? `${Math.round(t.hz)} Hz` : ""}</span>
          </button>
        );
      })}
    </div>
  );
}

// 출력: 선택한 액터 대상 + 전체 송출량
export function OutputCard({ actor, settings, tel }: { actor: Actor | null; settings: Settings; tel: Telemetry | null }) {
  const pps = useHistory("pps");
  const at = actor ? tel?.actors.find((x) => x.id === actor.id) : undefined;
  const paused = tel?.output_paused ?? false;
  const sending = !paused && (tel?.playback_active || (tel?.pps ?? 0) > 0.5);
  const h: Health = tel?.last_send_error ? "error" : paused ? "waiting" : sending ? "live" : "off";
  const main = actor?.outputs[0];
  const value = paused ? 0 : Math.round(tel?.pps ?? 0);
  return (
    <Card className="flex min-w-0 flex-col p-4">
      <div className="flex items-center gap-2">
        <span className="font-medium text-fg">출력</span>
        <StatusDot health={h} className="ml-auto" />
      </div>
      <div className="mt-1 flex min-w-0 items-baseline gap-2">
        <span className="num truncate text-fg-2">{main ? `${main.host || settings.output.target_host}:${main.port}` : "대상 없음"}</span>
        {actor && actor.outputs.length > 1 && <span className="num shrink-0 text-sm text-fg-3">+{actor.outputs.length - 1}</span>}
      </div>
      <div className="truncate text-sm text-fg-3">
        {paused ? "일시정지됨" : tel?.playback_active ? "테이크 재생 중" : at ? `보낸 프레임 ${at.frames_sent.toLocaleString()}` : "보내는 것 없음"}
      </div>
      <div className="mt-auto flex items-end gap-3 pt-4">
        <div className="w-[88px] shrink-0">
          <span className={cx("num text-xl font-semibold", value ? "text-fg" : "text-fg-4")}>{value || "—"}</span>
          <span className="ml-1 text-sm text-fg-3">pkt/s</span>
        </div>
        <Sparkline data={pps} unit="pkt/s" floor={30} height={44} className="flex-1" />
      </div>
    </Card>
  );
}

// 녹화 상태
export function RecordCard({ tel }: { tel: Telemetry | null }) {
  const fps = useApp((s) => s.settings?.recording.fps ?? 60);
  const scene = useApp((s) => s.scene);
  const slate = useSlate();
  const rec = tel?.recording;
  const go = () => useApp.getState().setPage("recording");
  return (
    <Card className="flex min-w-0 flex-col p-4">
      <div className="flex items-center gap-2">
        <span className="font-medium text-fg">녹화</span>
        {rec?.active ? (
          <span className="animate-rec ml-auto size-2 rounded-full bg-rec" aria-label="녹화 중" />
        ) : (
          <StatusDot health={tel?.playback_active ? "live" : "off"} className="ml-auto" />
        )}
      </div>
      {rec?.active ? (
        <>
          <div className="mt-1 truncate text-fg-2">{rec.take}</div>
          <div className="num truncate text-sm text-fg-3">
            {rec.actors.map((id) => scene?.actors.find((a) => a.id === id)?.name).filter(Boolean).join(", ") || "액터 없음"} · 샘플{" "}
            {rec.frames.toLocaleString()}
          </div>
          <div className="mt-auto flex items-end justify-between gap-3 pt-4">
            <span className="num text-xl font-semibold text-fg">{timecode(rec.elapsed_s, fps)}</span>
            <span className="text-sm text-fg-3">
              <Kbd>Ctrl+R</Kbd> 정지
            </span>
          </div>
        </>
      ) : tel?.playback_active ? (
        <>
          <div className="mt-1 truncate text-fg-2">{tel.player?.take ?? "테이크"}</div>
          <div className="text-sm text-fg-3">실시간 입력 대신 재생 중</div>
          <div className="mt-auto flex items-end justify-between gap-3 pt-4">
            <span className="num text-xl font-semibold text-fg">
              {timecode(((tel.player?.position_ms ?? 0) - (tel.player?.start_ms ?? 0)) / 1000, fps)}
            </span>
            <Button size="sm" variant="ghost" onClick={go}>
              녹화 화면
            </Button>
          </div>
        </>
      ) : (
        <>
          <div className="mt-1 truncate text-fg-2">대기 중</div>
          <div className="truncate text-sm text-fg-3">다음 테이크 · {slate.name.trim() || "씬 이름 + 시각"}</div>
          <div className="mt-auto flex items-end justify-between gap-3 pt-4">
            <span className="text-sm text-fg-3">
              <Kbd>Ctrl+R</Kbd> 녹화 시작
            </span>
            <Button size="sm" variant="secondary" icon={<Clapperboard size={14} />} onClick={go}>
              녹화 화면
            </Button>
          </div>
        </>
      )}
    </Card>
  );
}

// 입력 장치 6종 타일
export function DeviceTiles({ settings, tel }: { settings: Settings; tel: Telemetry | null }) {
  return (
    <div className="grid grid-cols-3 gap-3">
      {[...DEVICES].sort((a, b) => Number(enabled(b.key, settings)) - Number(enabled(a.key, settings))).map((k) => (
        <DeviceTile key={k.key} k={k} settings={settings} tel={tel} />
      ))}
    </div>
  );
}

function DeviceTile({ k, settings, tel }: { k: (typeof DEVICES)[number]; settings: Settings; tel: Telemetry | null }) {
  const data = useHistory(`dev:${k.key}`);
  const on = enabled(k.key, settings);
  const h = health(k, settings, tel);
  const r = rate(k, tel);
  return (
    <button
      onClick={() => useApp.setState({ focusDevice: k.key, page: "devices" })}
      className={cx(
        "flex min-w-0 flex-col rounded-xl border border-line-strong bg-card p-3.5 text-left transition-colors duration-100 hover:bg-raised",
        !on && "opacity-60",
      )}
    >
      <div className="flex w-full items-center gap-2">
        <StatusDot health={h} />
        <span className={cx("min-w-0 flex-1 truncate font-medium", on ? "text-fg" : "text-fg-3")}>{k.name}</span>
        <span className={cx("num shrink-0 text-sm", r >= 0.5 ? "text-fg-2" : "text-fg-4")}>{r >= 0.5 ? `${Math.round(r)} Hz` : "—"}</span>
      </div>
      <div className={cx("mt-0.5 truncate pl-4 text-sm", h === "error" ? "text-err" : h === "waiting" ? "text-warn" : "text-fg-3")}>
        {statusText(k, settings, tel)}
      </div>
      {on ? (
        <Sparkline data={data} unit="Hz" height={28} focusable={false} className="mt-2.5 w-full" />
      ) : (
        <div className="mt-2.5 flex h-7 items-center pl-4 text-sm text-fg-4">{k.group}</div>
      )}
    </button>
  );
}
