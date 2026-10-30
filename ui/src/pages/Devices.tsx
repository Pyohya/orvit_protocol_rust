// 입력 장치 페이지. 선택은 store(focusDevice)에 둬서 페이지를 옮겨도 유지되고 개요에서 바로 열 수 있다

import { useEffect, useState } from "react";
import { Info, RotateCw } from "lucide-react";
import { PageHeader } from "../screens/Workspace";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import { DEVICES, type DeviceKind, type DeviceKey, address, discovered, enabled, health, rate, statusText, summary } from "../lib/devices";
import type { Settings, Telemetry } from "../lib/types";
import { hz, rateClass } from "../lib/format";
import { Button, cx, type Health, StatusDot, Switch } from "../components/ui";
import { ChingMuSettings, FaceSettings, FingerSettings, OptiTrackSettings, ViconSettings, VmcInSettings } from "./devices-settings";

const GROUPS = [...new Set(DEVICES.map((d) => d.group))];

const STATUS_COLOR: Record<Health, string> = {
  error: "text-err",
  waiting: "text-warn",
  stale: "text-warn",
  live: "text-fg-2",
  off: "text-fg-4",
};

export default function Devices() {
  const { settings, tel, focusDevice } = useApp();
  const [ips, setIps] = useState<string[]>([]);
  useEffect(() => {
    api.localIps().then(setIps).catch(() => {});
  }, []);
  if (!settings) return <PageHeader title="입력 장치" />;
  const sel = DEVICES.find((d) => d.key === focusDevice) ?? DEVICES[0];
  const sum = summary(settings, tel);
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="입력 장치" sub={`${sum.on}개 켜짐 · ${sum.live}개 수신 중`} />
      <div className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1 space-y-6 overflow-y-auto px-3 pt-4 pb-10">
          {GROUPS.map((g) => (
            <Group key={g} group={g} selected={sel.key} settings={settings} tel={tel} />
          ))}
        </div>
        <Inspector k={sel} settings={settings} tel={tel} ips={ips} />
      </div>
    </div>
  );
}

function Group({ group, selected, settings, tel }: { group: string; selected: DeviceKey; settings: Settings; tel: Telemetry | null }) {
  const members = DEVICES.filter((d) => d.group === group);
  const on = members.filter((d) => enabled(d.key, settings)).length;
  const live = members.filter((d) => health(d, settings, tel) === "live").length;
  const rank: Record<Health, number> = { off: 0, live: 1, waiting: 2, stale: 3, error: 4 };
  const worst = members.map((d) => health(d, settings, tel)).reduce<Health>((w, h) => (rank[h] > rank[w] ? h : w), "off");
  return (
    <section>
      <div className="flex h-8 items-center gap-2 px-3">
        <h3 className="text-sm font-medium text-muted">{group}</h3>
        <div className="flex-1" />
        {(worst === "error" || worst === "waiting" || worst === "stale") && <StatusDot health={worst} />}
        <span className="num text-sm text-fg-3">{on === 0 ? "꺼짐" : `${on}개 켜짐 · ${live}개 수신 중`}</span>
      </div>
      <div className="space-y-0.5">
        {members.map((k) => (
          <Row key={k.key} k={k} active={k.key === selected} settings={settings} tel={tel} />
        ))}
      </div>
    </section>
  );
}

function Row({ k, active, settings, tel }: { k: DeviceKind; active: boolean; settings: Settings; tel: Telemetry | null }) {
  const on = enabled(k.key, settings);
  const h = health(k, settings, tel);
  const r = rate(k, tel);
  const status = statusText(k, settings, tel);
  return (
    <button
      onClick={() => useApp.setState({ focusDevice: k.key })}
      className={cx(
        "relative grid h-14 w-full grid-cols-[14px_minmax(0,1.5fr)_minmax(0,1fr)_56px_minmax(0,1.1fr)] items-center gap-x-4 rounded-lg px-3 text-left transition-colors",
        active ? "bg-selected" : "hover:bg-hover",
      )}
    >
      <StatusDot health={h} />
      <span className="min-w-0">
        <span className={cx("block truncate font-medium", on ? "text-fg" : "text-fg-3")}>{k.name}</span>
        <span className={cx("block truncate text-sm", on ? "text-fg-3" : "text-fg-4")}>{k.protocol}</span>
      </span>
      <span className={cx("num truncate text-sm", on ? "text-fg-3" : "text-fg-4")}>{address(k.key, settings)}</span>
      <span className={cx("num text-right text-sm", on ? rateClass(r) : "text-fg-4")}>{hz(r)}</span>
      <span title={status} className={cx("truncate text-sm", STATUS_COLOR[h])}>
        {status}
      </span>
    </button>
  );
}

// 보내는 쪽 앱에 입력할 주소 (우리가 받는 입력만)
function setupHint(k: DeviceKey, s: Settings, ips: string[]): React.ReactNode {
  const ip = ips.length ? <span className="num font-medium text-fg-2">{ips.join(", ")}</span> : "이 PC의 IP";
  switch (k) {
    case "face":
      return (
        <>
          iPhone 앱에 PC 주소 {ip}, 포트 <span className="num font-medium text-fg-2">{s.face.listen_port}</span>를 입력해 주세요.
        </>
      );
    case "fingers":
      return (
        <>
          Hand Engine의 OSC 출력을 {ip} : <span className="num font-medium text-fg-2">{s.fingers.listen_port}</span>로 설정해 주세요.
        </>
      );
    case "optitrack":
      return "Motive의 Data Streaming에서 Skeleton 전송을 켜 주세요. SDK 없이 NatNet을 직접 받아요.";
    case "vmc_in":
      return "VSeeFace, XR Animator 같은 VMC 앱의 출력을 아래 포트로 보내 주세요.";
    default:
      return null;
  }
}

function Inspector({ k, settings, tel, ips }: { k: DeviceKind; settings: Settings; tel: Telemetry | null; ips: string[] }) {
  const { editSettings, toast } = useApp();
  const on = enabled(k.key, settings);
  const h = health(k, settings, tel);
  let sentence = statusText(k, settings, tel);
  if (h === "live") {
    const n = discovered(k, tel).length;
    if (n > 0) sentence += ` · ${k.noun} ${n}`;
    sentence += ` · ${hz(rate(k, tel))}`;
  }
  const detail = tel?.sources[k.key]?.detail ?? "";
  const hint = setupHint(k.key, settings, ips);
  const reconnect = async () => {
    try {
      await api.reconnect(k.key);
      toast(`${k.name} 연결을 다시 시작했어요`, "ok");
    } catch (e) {
      toast(errText(e), "error");
    }
  };
  const props = { s: settings, tel, edit: editSettings };
  return (
    <aside className="w-[460px] shrink-0 overflow-y-auto border-l border-line">
      <div className="px-6 pt-1 pb-10">
        <div className="flex items-start gap-3 pb-5">
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-lg font-semibold">{k.name}</h2>
            <div className="truncate text-sm text-fg-3">{k.protocol}</div>
          </div>
          {on && (
            <Button size="sm" icon={<RotateCw size={14} />} onClick={reconnect} title="연결을 끊고 다시 시작해요">
              재연결
            </Button>
          )}
          <label className="flex h-7 cursor-pointer items-center gap-2 pl-1 text-sm text-fg-3">
            사용
            <Switch checked={on} onChange={(v) => editSettings((s) => void (s[k.key].enabled = v))} label={`${k.name} 사용`} />
          </label>
        </div>

        <div className="mb-6 space-y-3 rounded-card bg-card shadow-card px-4 py-3.5">
          <div className="flex items-start gap-2.5">
            <StatusDot health={h} className="mt-[7px]" />
            <div className="min-w-0">
              <div className={cx(h === "error" ? "text-err" : on ? "text-fg" : "text-fg-3")}>{on ? sentence : "꺼져 있어요"}</div>
              {!on && <div className="text-sm text-desc">‘사용’을 켜면 바로 연결을 시작해요.</div>}
              {on && detail && h !== "error" && <div className="text-sm break-words text-desc">{detail}</div>}
            </div>
          </div>
          {hint && (
            <div className="flex items-start gap-2.5 border-t border-line pt-3 text-sm text-desc">
              <Info size={15} className="mt-0.5 shrink-0 text-fg-3" />
              <span className="break-keep">{hint}</span>
            </div>
          )}
        </div>

        {k.key === "chingmu" && <ChingMuSettings {...props} />}
        {k.key === "optitrack" && <OptiTrackSettings {...props} />}
        {k.key === "vicon" && <ViconSettings {...props} />}
        {k.key === "face" && <FaceSettings {...props} />}
        {k.key === "fingers" && <FingerSettings {...props} />}
        {k.key === "vmc_in" && <VmcInSettings {...props} />}
      </div>
    </aside>
  );
}
