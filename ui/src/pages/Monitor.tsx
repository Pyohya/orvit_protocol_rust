// 모니터: 포트로 들어오는 VMC 분석, 테스트 신호 보내기

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Info, RotateCcw, Search } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import { bytes } from "../lib/format";
import type { MonitorStats } from "../lib/types";
import { PageHeader } from "../screens/Workspace";
import { MascotPeek } from "../components/chrome";
import { Button, cx, Empty, IconButton, Input, NumberInput, Segmented, StatusDot, type Health } from "../components/ui";

type Tab = "stats" | "bones" | "blends" | "packets" | "addresses";

const ARKIT_52 = [
  "browDownLeft", "browDownRight", "browInnerUp", "browOuterUpLeft", "browOuterUpRight", "cheekPuff", "cheekSquintLeft",
  "cheekSquintRight", "eyeBlinkLeft", "eyeBlinkRight", "eyeLookDownLeft", "eyeLookDownRight", "eyeLookInLeft", "eyeLookInRight",
  "eyeLookOutLeft", "eyeLookOutRight", "eyeLookUpLeft", "eyeLookUpRight", "eyeSquintLeft", "eyeSquintRight", "eyeWideLeft",
  "eyeWideRight", "jawForward", "jawLeft", "jawOpen", "jawRight", "mouthClose", "mouthDimpleLeft", "mouthDimpleRight",
  "mouthFrownLeft", "mouthFrownRight", "mouthFunnel", "mouthLeft", "mouthLowerDownLeft", "mouthLowerDownRight", "mouthPressLeft",
  "mouthPressRight", "mouthPucker", "mouthRight", "mouthRollLower", "mouthRollUpper", "mouthShrugLower", "mouthShrugUpper",
  "mouthSmileLeft", "mouthSmileRight", "mouthStretchLeft", "mouthStretchRight", "mouthUpperUpLeft", "mouthUpperUpRight",
  "noseSneerLeft", "noseSneerRight", "tongueOut",
];
const ARKIT_INDEX = new Map(ARKIT_52.map((n, i) => [n.toLowerCase(), i]));

const MTU = 1472;

// 예전 모니터 기본값
let lastPort = 39540;
let lastTarget = "127.0.0.1:39539";
let lastTab: Tab = "stats";

export default function Monitor() {
  const toast = useApp((s) => s.toast);
  const [port, setPort] = useState(lastPort);
  const [running, setRunning] = useState(false);
  const [stats, setStats] = useState<MonitorStats | null>(null);
  const [target, setTarget] = useState(lastTarget);
  const [testing, setTesting] = useState(false);
  const [tab, setTabState] = useState<Tab>(lastTab);
  const [filter, setFilter] = useState("");

  const setTab = (t: Tab) => {
    lastTab = t;
    setTabState(t);
  };

  // 모니터와 테스트 신호는 Rust 쪽에서 돌아서 페이지를 나가도 계속된다
  useEffect(() => {
    api.monitorStats().then((s) => {
      if (!s) return;
      setStats(s);
      setPort(s.port);
      setRunning(true);
    });
    api.testSignalRunning().then(setTesting);
  }, []);

  useEffect(() => {
    if (!running) return;
    let alive = true;
    const poll = async () => {
      const s = await api.monitorStats().catch(() => null);
      if (!alive) return;
      setStats(s);
      if (!s) setRunning(false);
    };
    poll();
    const id = setInterval(poll, 250);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, [running]);

  const start = async () => {
    try {
      lastPort = port;
      await api.monitorStart(port);
      setRunning(true);
    } catch (e) {
      toast(errText(e), "error");
    }
  };
  const stop = async () => {
    await api.monitorStop();
    setRunning(false);
    setStats(null);
  };
  const reset = async () => {
    await api.monitorReset();
    setStats(await api.monitorStats());
  };
  const sendTest = async () => {
    try {
      lastTarget = target;
      await api.testSignalStart(target.trim());
      setTesting(true);
    } catch (e) {
      toast(`테스트 신호를 시작하지 못했어요: ${errText(e)}`, "error");
    }
  };
  const stopTest = async () => {
    await api.testSignalStop();
    setTesting(false);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="모니터" sub="들어오는 VMC를 분석하거나 테스트 신호를 보내요" />

      <div className="flex shrink-0 flex-wrap items-center gap-x-6 gap-y-3 px-6 py-4">
        <div className="flex items-center gap-2">
          <span className="text-sm text-fg-3">수신 포트</span>
          {running ? (
            <Input value={port} readOnly disabled className="num w-20 text-right" />
          ) : (
            <NumberInput value={port} min={1} max={65535} onChange={setPort} />
          )}
          {running ? (
            <>
              <Button onClick={stop}>수신 중지</Button>
              <IconButton label="통계 초기화" onClick={reset}>
                <RotateCcw size={15} />
              </IconButton>
            </>
          ) : (
            <Button variant="primary" onClick={start}>
              수신 시작
            </Button>
          )}
        </div>
        <span className="h-5 w-px bg-line-strong" />
        <div className="flex items-center gap-2">
          <span
            className="flex items-center gap-1 text-sm text-fg-3"
            title="장비 없이 팔을 흔드는 아바타를 보내요. Warudo·VSeeFace·Unity에서 아바타가 움직이면 수신 설정은 정상이에요."
          >
            테스트 신호
            <Info size={13} className="text-fg-4" />
          </span>
          <Input
            value={target}
            disabled={testing}
            onChange={(e) => setTarget(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && !testing && sendTest()}
            placeholder="127.0.0.1:39539"
            className="num w-40"
          />
          {testing ? (
            <>
              <Button onClick={stopTest}>신호 중지</Button>
              <span className="flex items-center gap-2 pl-1 text-sm text-fg-2">
                <StatusDot health="live" />
                60 fps로 보내는 중
              </span>
            </>
          ) : (
            <Button onClick={sendTest}>신호 보내기</Button>
          )}
        </div>
      </div>

      {!running || !stats ? (
        <div className="flex flex-1 items-center justify-center pb-16">
          <Empty title="아직 듣고 있는 포트가 없어요 (・ω・)" art={<MascotPeek side="left" size={110} />}>
            수신을 시작하면 이 포트로 들어오는 VMC를 분석해요. 액터의 출력 대상에 이 포트를 추가하면 실제로 나가는 데이터를 확인할 수 있어요.
          </Empty>
        </div>
      ) : stats.error ? (
        <div className="flex flex-1 items-center justify-center pb-16">
          <Empty title="앗, 포트를 열 수 없어요" art={<MascotPeek side="right" cover size={110} />}>
            <span className="text-err">{stats.error}</span>
            <br />
            다른 프로그램이 이 포트를 쓰고 있지 않은지 확인하고, 포트를 바꿔 다시 시작해 주세요.
          </Empty>
        </div>
      ) : (
        <Live stats={stats} tab={tab} setTab={setTab} filter={filter} setFilter={setFilter} />
      )}
    </div>
  );
}

function Live({
  stats,
  tab,
  setTab,
  filter,
  setFilter,
}: {
  stats: MonitorStats;
  tab: Tab;
  setTab: (t: Tab) => void;
  filter: string;
  setFilter: (f: string) => void;
}) {
  const age = stats.last_packet_ms;
  const [health, text]: [Health, string] =
    age == null
      ? ["waiting", `${stats.port} 포트에서 기다리는 중이에요`]
      : age < 1000
        ? ["live", `${stats.port} 포트에서 받는 중`]
        : ["stale", `${stats.port} 포트 · 마지막 패킷 ${ageText(age)} 전`];
  const n = (r: Record<string, unknown>) => Object.keys(r).length;
  const tabs: [Tab, string][] = [
    ["stats", "통계"],
    ["bones", `본 ${n(stats.bones) + n(stats.trackers)}`],
    ["blends", `블렌드쉐이프 ${n(stats.blends)}`],
    ["packets", "패킷"],
    ["addresses", `OSC 주소 ${n(stats.addresses)}`],
  ];
  const hint: Partial<Record<Tab, string>> = { bones: "본 이름 검색", blends: "블렌드쉐이프 검색", addresses: "주소 검색" };
  const f = filter.trim().toLowerCase();

  return (
    <>
      <div className="flex h-10 shrink-0 items-center gap-4 px-6">
        <Segmented value={tab} options={tabs} onChange={setTab} />
        <span className="flex items-center gap-2 text-sm text-fg-2">
          <StatusDot health={health} />
          {text}
        </span>
        <div className="flex-1" />
        {hint[tab] && (
          <div className="relative">
            <Search size={14} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-fg-4" />
            <Input value={filter} onChange={(e) => setFilter(e.target.value)} placeholder={hint[tab]} className="w-56 pl-8" />
          </div>
        )}
      </div>
      <div className="mt-3 min-h-0 flex-1">
        {tab === "stats" && <StatsTab s={stats} />}
        {tab === "bones" && <BonesTab s={stats} f={f} />}
        {tab === "blends" && <BlendsTab s={stats} f={f} />}
        {tab === "packets" && <PacketsTab s={stats} />}
        {tab === "addresses" && <AddressesTab s={stats} f={f} />}
      </div>
    </>
  );
}

function ageText(ms: number) {
  if (ms < 60_000) return `${Math.round(ms / 1000)}초`;
  if (ms < 3_600_000) return `${Math.floor(ms / 60_000)}분`;
  return `${Math.floor(ms / 3_600_000)}시간`;
}

function Scroll({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cx("h-full overflow-y-auto px-6 pb-6", className)}>{children}</div>;
}

function StatsTab({ s }: { s: MonitorStats }) {
  const setPage = useApp((st) => st.setPage);
  const fps = s.frame_gap_ms > 0 ? 1000 / s.frame_gap_ms : 0;
  const over = s.max_datagram > MTU;
  const rows: { label: string; value: string; tone?: "warn" | "err"; note?: ReactNode }[] = [
    { label: "수신", value: `${Math.round(s.pps)} pkt/s` },
    { label: "총 패킷", value: s.datagrams.toLocaleString() },
    { label: "총 데이터", value: bytes(s.bytes) },
    {
      label: "최대 패킷",
      value: `${s.max_datagram.toLocaleString()} B`,
      tone: over ? "warn" : undefined,
      note: over ? (
        <>
          MTU({MTU} B)를 넘어 네트워크에서 쪼개져요.{" "}
          <button className="text-fg-3 hover:text-fg-2" onClick={() => setPage("settings")}>
            설정 → 출력
          </button>
          에서 최대 패킷 크기를 줄여 주세요.
        </>
      ) : (
        `MTU(${MTU} B) 이하라 쪼개지지 않아요`
      ),
    },
    { label: "바디 프레임", value: fps > 0 ? `${fps.toFixed(1)} fps` : "—" },
    { label: "프레임 간격", value: `평균 ${s.frame_gap_ms.toFixed(1)} ms · 최대 ${s.frame_gap_max_ms.toFixed(1)} ms` },
    { label: "끊김", value: s.stutters.toLocaleString(), tone: s.stutters > 0 ? "warn" : undefined, note: "프레임 간격이 평균의 2.5배를 넘은 횟수" },
    { label: "손상 패킷", value: s.malformed.toLocaleString(), tone: s.malformed > 0 ? "err" : undefined, note: "OSC로 읽을 수 없는 패킷" },
    { label: "트래커", value: Object.keys(s.trackers).length.toString() },
  ];
  return (
    <Scroll>
      <div className="max-w-[880px] divide-y divide-line rounded-card bg-card shadow-card px-5">
        {rows.map((r) => (
          <div key={r.label} className="grid min-h-11 grid-cols-[120px_240px_1fr] items-center gap-4 py-2">
            <span className="text-sm text-fg-3">{r.label}</span>
            <span className={cx("num", r.tone === "warn" ? "text-warn" : r.tone === "err" ? "text-err" : "text-fg-2")}>{r.value}</span>
            <span className={cx("text-sm", r.tone === "warn" ? "text-warn" : r.tone === "err" ? "text-err" : "text-desc")}>{r.note}</span>
          </div>
        ))}
      </div>
    </Scroll>
  );
}

const fix = (v: number) => (v < 0 ? "" : "+") + v.toFixed(3);

function TableHead({ cols, children }: { cols: string; children: ReactNode }) {
  return (
    <div className={cx("sticky top-0 z-[1] grid h-8 items-center gap-4 border-b border-line bg-panel px-3 text-xs text-fg-4", cols)}>
      {children}
    </div>
  );
}

function Row({ cols, children, dense }: { cols: string; children: ReactNode; dense?: boolean }) {
  return <div className={cx("grid items-center gap-4 rounded-lg px-3 text-sm hover:bg-hover", dense ? "h-7" : "h-8", cols)}>{children}</div>;
}

function Note({ children }: { children: ReactNode }) {
  return <div className="py-10 text-center text-sm text-fg-3">{children}</div>;
}

const BONE_COLS = "grid-cols-[minmax(140px,1fr)_220px_290px_80px]";

function BonesTab({ s, f }: { s: MonitorStats; f: string }) {
  const bones = Object.entries(s.bones).filter(([k]) => k.toLowerCase().includes(f));
  const trackers = Object.entries(s.trackers).filter(([k]) => k.toLowerCase().includes(f));
  return (
    <Scroll className="[&>*]:max-w-[960px]">
      <TableHead cols={BONE_COLS}>
        <span>본</span>
        <span>위치 x y z</span>
        <span>회전 x y z w</span>
        <span className="text-right">수신</span>
      </TableHead>
      {bones.map(([name, [count, v]]) => (
        <Row key={name} cols={BONE_COLS}>
          <span className="truncate text-fg">{name}</span>
          <span className="font-mono text-xs whitespace-pre text-fg-2">{`${fix(v[0])} ${fix(v[1])} ${fix(v[2])}`}</span>
          <span className="font-mono text-xs whitespace-pre text-fg-2">{`${fix(v[3])} ${fix(v[4])} ${fix(v[5])} ${fix(v[6])}`}</span>
          <span className="num text-right text-fg-3">{count.toLocaleString()}</span>
        </Row>
      ))}
      {trackers.length > 0 && (
        <>
          <div className="mt-4 flex h-8 items-center gap-2 px-3 text-xs text-fg-4">
            트래커 <span className="num">{trackers.length}</span>
          </div>
          {trackers.map(([name, p]) => (
            <Row key={name} cols={BONE_COLS}>
              <span className="truncate text-fg">{name}</span>
              <span className="font-mono text-xs whitespace-pre text-fg-2">{`${fix(p[0])} ${fix(p[1])} ${fix(p[2])}`}</span>
            </Row>
          ))}
        </>
      )}
      {!bones.length && !trackers.length && <Note>{f ? "검색에 맞는 본이 없어요" : "아직 받은 본이 없어요"}</Note>}
    </Scroll>
  );
}

function BlendsTab({ s, f }: { s: MonitorStats; f: string }) {
  // ARKit 순서 먼저, 나머지는 뒤에
  const names = useMemo(() => {
    const all = Object.keys(s.blends);
    const ark = all.filter((k) => ARKIT_INDEX.has(k.toLowerCase())).sort((a, b) => ARKIT_INDEX.get(a.toLowerCase())! - ARKIT_INDEX.get(b.toLowerCase())!);
    const rest = all.filter((k) => !ARKIT_INDEX.has(k.toLowerCase()));
    return [...ark, ...rest];
  }, [s.blends]);
  const shown = names.filter((k) => k.toLowerCase().includes(f));
  if (!shown.length)
    return (
      <Scroll>
        <Note>{f ? "검색에 맞는 블렌드쉐이프가 없어요" : "아직 받은 블렌드쉐이프가 없어요"}</Note>
      </Scroll>
    );
  const half = Math.ceil(shown.length / 2);
  const cols = [shown.slice(0, half), shown.slice(half)];
  return (
    <Scroll>
      <div className="grid grid-cols-2 gap-x-10">
        {cols.map((col, ci) => (
          <div key={ci}>
            {col.map((k) => {
              const v = s.blends[k];
              const live = Math.abs(v) > 0.005;
              return (
                <div key={k} className="flex h-7 items-center gap-3 rounded-md px-2 hover:bg-hover">
                  <span className={cx("w-44 shrink-0 truncate text-sm", live ? "text-fg" : "text-fg-3")}>{k}</span>
                  <span className="relative h-1 flex-1 overflow-hidden rounded-full bg-white/6">
                    <span
                      className={cx("absolute inset-y-0 left-0 rounded-full", live ? "bg-fg-3" : "bg-transparent")}
                      style={{ width: `${Math.min(1, Math.max(0, v)) * 100}%` }}
                    />
                  </span>
                  <span className={cx("num w-10 shrink-0 text-right text-sm", live ? "text-fg-2" : "text-fg-4")}>{v.toFixed(2)}</span>
                </div>
              );
            })}
          </div>
        ))}
      </div>
    </Scroll>
  );
}

const PACKET_COLS = "grid-cols-[80px_170px_80px_64px_minmax(200px,1fr)]";

function PacketsTab({ s }: { s: MonitorStats }) {
  const ref = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  useLayoutEffect(() => {
    if (stick.current && ref.current) ref.current.scrollTop = ref.current.scrollHeight;
  }, [s.packets]);
  return (
    <div
      ref={ref}
      onScroll={(e) => {
        const el = e.currentTarget;
        stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
      className="h-full overflow-y-auto px-6 pb-6"
    >
      <TableHead cols={PACKET_COLS}>
        <span className="text-right">시각 (초)</span>
        <span>출발지</span>
        <span className="text-right">크기</span>
        <span className="text-right">메시지</span>
        <span>첫 주소</span>
      </TableHead>
      {s.packets.length === 0 && <Note>아직 받은 패킷이 없어요</Note>}
      {s.packets.map((p, i) => (
        <Row key={i} cols={PACKET_COLS} dense>
          <span className="num text-right text-fg-3">{p.t.toFixed(3)}</span>
          <span className="num truncate text-fg-2">{p.from}</span>
          <span className={cx("num text-right", p.size > MTU ? "text-warn" : "text-fg-2")}>{p.size.toLocaleString()} B</span>
          <span className="num text-right text-fg-2">{p.messages}</span>
          <span className="truncate font-mono text-xs text-fg">{p.first}</span>
        </Row>
      ))}
    </div>
  );
}

const ADDR_COLS = "grid-cols-[minmax(240px,1fr)_120px]";

function AddressesTab({ s, f }: { s: MonitorStats; f: string }) {
  const rows = Object.entries(s.addresses).filter(([k]) => k.toLowerCase().includes(f));
  return (
    <Scroll>
      <div className="max-w-[760px]">
        <TableHead cols={ADDR_COLS}>
          <span>OSC 주소</span>
          <span className="text-right">메시지 수</span>
        </TableHead>
        {rows.map(([addr, n]) => (
          <Row key={addr} cols={ADDR_COLS}>
            <span className="truncate font-mono text-xs text-fg">{addr}</span>
            <span className="num text-right text-fg-3">{n.toLocaleString()}</span>
          </Row>
        ))}
        {!rows.length && <Note>{f ? "검색에 맞는 주소가 없어요" : "아직 받은 메시지가 없어요"}</Note>}
      </div>
    </Scroll>
  );
}
