// 개요의 목록들: 액터, 소품, 고른 액터의 출력, 입력 장치
// 카드로 나누지 않고 한 줄에 하나씩 적는다. 숫자는 지금 값만 보여 주고, 30초 안에 떨어진 적이 있을 때만 그 값을 덧붙인다

import { Plus } from "lucide-react";
import { useApp } from "../lib/store";
import { DEVICES, enabled, health, rate, statusText } from "../lib/devices";
import type { Actor, Settings, Telemetry } from "../lib/types";
import { cx, type Health, StatusDot } from "../components/ui";
import { actorColor, Swatch } from "./actors-parts";
import { type Slot, slotHealth, slotRate, slotSource, useHistory } from "./overview-data";

const STATUS: Record<Health, string> = {
  live: "수신 중",
  waiting: "신호 없음",
  stale: "끊김",
  error: "오류",
  off: "설정 필요",
};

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
            className={cx("flex h-14 w-full items-center gap-3 rounded-lg px-3 text-left transition-colors duration-100", sel ? "bg-selected" : "hover:bg-hover")}
          >
            <Swatch color={actorColor(scene, a.id, i)} />
            <span className="min-w-0 flex-1">
              <span className={cx("block truncate font-medium", a.enabled ? "text-fg" : "text-fg-3")}>{a.name || "이름 없음"}</span>
              <span className="num block truncate text-sm text-fg-3">{a.enabled ? `:${a.outputs[0]?.port ?? "—"}` : "출력 꺼짐"}</span>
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

const SLOT_ROWS: [Slot, string][] = [
  ["body", "바디"],
  ["face", "얼굴"],
  ["left", "왼손"],
  ["right", "오른손"],
];

// 슬롯별 막대: 초록 수신 중, 노랑 끊김, 흐림 미지정
function SlotTicks({ actor, settings, tel }: { actor: Actor; settings: Settings; tel: Telemetry | null }) {
  return (
    <span className="flex shrink-0 items-center gap-[3px]">
      {SLOT_ROWS.map(([slot, label]) => {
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

const ROW = "grid h-10 items-center gap-x-4 border-b border-line px-1 text-left last:border-b-0";

// 지금 값. 지난 30초 안에 지금의 90% 아래로 떨어진 적이 있으면 그때 값을 노랑으로 덧붙인다.
// 처음 그 수준에 올라오기 전의 값(신호가 막 붙는 동안)은 떨어진 게 아니라서 세지 않는다
function Rate({ hist, value, unit }: { hist: string; value: number; unit: string }) {
  const data = useHistory(hist);
  const level = value * 0.9;
  const reached = data.findIndex((v) => v >= level);
  const since = reached < 0 ? [] : data.slice(reached);
  const low = since.length >= 4 ? Math.min(...since) : value;
  const dipped = value >= 0.5 && low < level;
  return (
    <span className="num flex items-baseline justify-end gap-2 whitespace-nowrap">
      {dipped && (
        <span className="text-xs text-warn" title="지난 30초 동안 가장 낮았던 값">
          최저 {Math.round(low)}
        </span>
      )}
      <span className={value >= 0.5 ? "text-fg-2" : "text-fg-4"}>{value >= 0.5 ? `${Math.round(value)} ${unit}` : "—"}</span>
    </span>
  );
}

// 고른 액터의 출력. 연결 카드 아래에 한 줄로
export function OutputRow({ actor, settings, tel }: { actor: Actor; settings: Settings; tel: Telemetry | null }) {
  const at = tel?.actors.find((x) => x.id === actor.id);
  const paused = tel?.output_paused ?? false;
  const sending = !paused && (tel?.playback_active || (tel?.pps ?? 0) > 0.5);
  const out: Health = tel?.last_send_error ? "error" : paused ? "waiting" : !actor.enabled ? "off" : sending ? "live" : "off";
  const main = actor.outputs[0];
  return (
    <div className={cx(ROW, "grid-cols-[10px_52px_minmax(0,1.3fr)_minmax(0,1fr)_132px]")}>
      <StatusDot health={out} />
      <span className="text-fg-3">출력</span>
      <span className="num truncate text-fg">
        {main ? `${main.host || settings.output.target_host}:${main.port}` : "대상 없음"}
        {actor.outputs.length > 1 && <span className="text-fg-3"> 외 {actor.outputs.length - 1}곳</span>}
      </span>
      <span className={cx("num truncate text-sm", out === "error" ? "text-err" : paused ? "text-warn" : "text-fg-3")}>
        {tel?.last_send_error ? tel.last_send_error : paused ? "일시정지됨" : at?.on_playback ? "테이크 재생 중" : at ? `보낸 프레임 ${at.frames_sent.toLocaleString()}` : "보내는 것 없음"}
      </span>
      <span title="모든 액터를 합친 송출량">
        <Rate hist="pps" value={paused ? 0 : (tel?.pps ?? 0)} unit="pkt/s" />
      </span>
    </div>
  );
}

// 켜 둔 입력 장치. 꺼진 것은 아래 한 줄로 이름만
export function DeviceRows({ settings, tel }: { settings: Settings; tel: Telemetry | null }) {
  const cols = "grid-cols-[10px_minmax(0,1.3fr)_minmax(0,1fr)_minmax(0,1.3fr)_132px]";
  const on = DEVICES.filter((k) => enabled(k.key, settings));
  const off = DEVICES.filter((k) => !enabled(k.key, settings));
  const open = (key: string) => useApp.setState({ focusDevice: key, page: "devices" });
  return (
    <div>
      {on.map((k) => {
        const h = health(k, settings, tel);
        return (
          <button key={k.key} onClick={() => open(k.key)} className={cx(ROW, cols, "w-full transition-colors duration-100 hover:bg-hover")}>
            <StatusDot health={h} />
            <span className="truncate text-fg">{k.name}</span>
            <span className="truncate text-sm text-fg-3">{k.protocol}</span>
            <span className={cx("truncate text-sm", h === "error" ? "text-err" : h === "waiting" ? "text-warn" : "text-fg-3")}>{statusText(k, settings, tel)}</span>
            <Rate hist={`dev:${k.key}`} value={rate(k, tel)} unit="Hz" />
          </button>
        );
      })}
      {on.length === 0 && <div className="flex h-10 items-center px-1 text-fg-3">켜 둔 입력 장치가 없어요.</div>}
      {off.length > 0 && (
        <div className="flex h-9 items-center gap-3 px-1 text-sm text-fg-4">
          꺼짐
          {off.map((k) => (
            <button key={k.key} onClick={() => open(k.key)} className="text-fg-3 hover:text-fg-2">
              {k.name}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
