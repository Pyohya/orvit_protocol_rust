// Settings, laid out like Linear's: while open, its own sidebar replaces the app sidebar
// (SettingsSidebar, rendered by the workspace) and the page is a centred column of grouped
// rows. Every edit goes through editSettings and is saved shortly after.

import { useEffect, useState, type ReactNode } from "react";
import { create } from "zustand";
import { ChevronLeft, Clapperboard, FolderInput, FolderOpen, Info, KeyRound, Radio, Search, Send, Terminal } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import { shortPath } from "../lib/format";
import type { ApiStatus, Settings as SettingsT } from "../lib/types";
import { Button, Card, cx, IconButton, Input, NumberInput, Segmented, Select, StatusDot, Switch } from "../components/ui";

type Category = "output" | "vrchat" | "recording" | "api" | "import" | "account" | "info";

const CATEGORIES: { key: Category; group: string; label: string; sub: string; icon: ReactNode; words: string }[] = [
  { key: "output", group: "공통", label: "출력", sub: "모든 씬의 VMC 출력에 함께 적용돼요.", icon: <Send size={15} />, words: "대상 IP 좌우 반전 상태 루트 패킷 전송률 바디 얼굴" },
  { key: "vrchat", group: "공통", label: "VRChat 트래커", sub: "VRChat OSC 트래커로 포즈를 보내요.", icon: <Radio size={15} />, words: "OSC 트래커 포트 액터" },
  { key: "recording", group: "공통", label: "녹화", sub: "테이크를 저장하는 위치와 프레임 수예요.", icon: <Clapperboard size={15} />, words: "폴더 FPS 테이크" },
  { key: "api", group: "연동", label: "로컬 API", sub: "스크립트와 AI 에이전트가 이 앱을 제어하는 HTTP API예요.", icon: <Terminal size={15} />, words: "HTTP API 포트 토큰 CLI MCP 에이전트 원격 자동화" },
  { key: "import", group: "데이터", label: "이전 버전 가져오기", sub: "예전 Orvit(Electron)의 설정과 씬을 옮겨 와요.", icon: <FolderInput size={15} />, words: "Electron 가져오기 마이그레이션" },
  { key: "account", group: "Orvit", label: "계정과 라이선스", sub: "로그인한 계정과 이 PC의 라이선스예요.", icon: <KeyRound size={15} />, words: "계정 로그인 로그아웃 라이선스 키 등록 해제" },
  { key: "info", group: "Orvit", label: "정보", sub: "버전과 데이터 폴더예요.", icon: <Info size={15} />, words: "버전 데이터 폴더 포터블" },
];

export const useSettingsNav = create<{ cat: Category; query: string }>(() => ({ cat: "output", query: "" }));

// kept so the notes are still there after switching category
let lastNotes: string[] = [];

/// Replaces the app sidebar while settings are open, like Linear's "Back to app" sidebar.
export function SettingsSidebar({ onBack }: { onBack: () => void }) {
  const { cat, query } = useSettingsNav();
  const q = query.trim().toLowerCase();
  const list = CATEGORIES.filter((c) => !q || `${c.label} ${c.words}`.toLowerCase().includes(q));
  const groups = [...new Set(list.map((c) => c.group))];
  return (
    <nav className="flex w-[228px] shrink-0 flex-col px-3 pt-1 pb-3">
      <button
        onClick={onBack}
        className="flex h-7 w-max items-center gap-1.5 rounded-full pr-3 pl-1.5 font-medium text-muted transition-colors hover:bg-hover hover:text-fg-2"
      >
        <ChevronLeft size={15} />
        앱으로 돌아가기
      </button>
      <div className="relative mt-3">
        <Search size={15} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-fg-2" />
        <input
          value={query}
          onChange={(e) => useSettingsNav.setState({ query: e.target.value })}
          placeholder="설정 검색…"
          className="h-7 w-full rounded-lg border border-line-strong bg-well pr-2 pl-8 text-sm text-fg-2 shadow-low outline-none placeholder:text-fg-4 focus:border-[#5e69d1]"
        />
      </div>
      <div className="mt-2 flex flex-col gap-px">
        {groups.map((g) => (
          <div key={g} className="flex flex-col gap-px">
            <div className="mt-5 mb-1 px-2.5 text-sm font-medium text-muted">{g}</div>
            {list
              .filter((c) => c.group === g)
              .map((c) => {
                const on = c.key === cat;
                return (
                  <button
                    key={c.key}
                    onClick={() => useSettingsNav.setState({ cat: c.key })}
                    className={cx(
                      "flex h-7 items-center gap-2 rounded-lg pr-2 pl-2.5 text-left font-medium transition-colors duration-100",
                      on ? "bg-selected text-fg" : "text-muted hover:bg-hover hover:text-fg-2",
                    )}
                  >
                    <span className={on ? "text-fg" : "text-muted"}>{c.icon}</span>
                    {c.label}
                  </button>
                );
              })}
          </div>
        ))}
        {list.length === 0 && <div className="mt-5 px-2.5 text-sm text-fg-3">맞는 설정이 없어요</div>}
      </div>
    </nav>
  );
}

export default function Settings() {
  const settings = useApp((s) => s.settings);
  const cat = useSettingsNav((s) => s.cat);
  const current = CATEGORIES.find((c) => c.key === cat)!;
  return (
    <div className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto w-full max-w-[640px] pt-14 pb-24">
        <h1 className="text-2xl font-semibold text-fg">{current.label}</h1>
        <p className="mt-1 text-desc">{current.sub}</p>
        {settings && cat === "output" && <Output s={settings} />}
        {settings && cat === "vrchat" && <VrChat s={settings} />}
        {settings && cat === "recording" && <Recording s={settings} />}
        {settings && cat === "api" && <LocalApi s={settings} />}
        {cat === "import" && <Import />}
        {cat === "account" && <AccountSettings />}
        {cat === "info" && <About />}
      </div>
    </div>
  );
}

/// A titled group of rows on a card, like Linear's settings sections.
function Group({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section className="mt-10">
      {title && <h2 className="mb-4 text-lg font-medium text-fg">{title}</h2>}
      <Card>{children}</Card>
    </section>
  );
}

/// Label and description on the left, control on the right, hairline between rows.
function Row({ label, help, children, dim }: { label: string; help?: string; children?: ReactNode; dim?: boolean }) {
  return (
    <div
      className={cx(
        "relative flex min-h-[66px] items-center justify-between gap-6 p-4 transition-opacity",
        "after:absolute after:inset-x-4 after:bottom-0 after:h-px after:bg-edge-soft last:after:hidden",
        dim && "pointer-events-none opacity-45",
      )}
    >
      <div className="min-w-0">
        <div className="font-medium text-fg">{label}</div>
        {help && <div className="mt-0.5 text-sm break-keep text-desc">{help}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-2">{children}</div>
    </div>
  );
}

function Output({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const o = s.output;
  return (
    <>
      <Group title="일반">
        <Row label="기본 대상 IP" help="액터 출력에 호스트를 적지 않으면 이 주소로 보내요.">
          <Input
            value={o.target_host}
            onChange={(e) => edit((d) => void (d.output.target_host = e.target.value))}
            placeholder="127.0.0.1"
            className="num w-44"
          />
        </Row>
        <Row label="좌우 반전" help="모든 액터의 포즈를 거울처럼 뒤집어 보내요.">
          <Switch checked={o.mirror} onChange={(v) => edit((d) => void (d.output.mirror = v))} label="좌우 반전" />
        </Row>
        <Row label="상태 메시지 보내기" help="/VMC/Ext/OK와 /VMC/Ext/T를 함께 보내요. 대부분의 수신 앱이 연결 표시에 써요.">
          <Switch checked={o.send_status} onChange={(v) => edit((d) => void (d.output.send_status = v))} label="상태 메시지 보내기" />
        </Row>
        <Row label="루트 위치 보내기" help="켜면 수신 앱이 모델 위치를 이 위치로 옮겨요.">
          <Switch checked={o.send_root} onChange={(v) => edit((d) => void (d.output.send_root = v))} label="루트 위치 보내기" />
        </Row>
      </Group>
      <Group title="전송">
          <Row label="최대 패킷 크기" help="이보다 큰 번들은 나눠 보내요. MTU(1500 B)를 넘기지 않는 게 안전해요.">
            {o.max_datagram > 1472 && <span className="text-sm text-warn">네트워크에서 쪼개질 수 있어요</span>}
            <NumberInput value={o.max_datagram} min={512} max={65000} suffix="B" onChange={(v) => edit((d) => void (d.output.max_datagram = v))} />
          </Row>
          <RateField
            label="바디 최대 전송률"
            help="들어오는 속도보다 낮게 묶어 수신 앱의 부하를 줄여요."
            value={o.max_body_rate}
            fallback={120}
            max={400}
            onChange={(v) => edit((d) => void (d.output.max_body_rate = v))}
          />
          <RateField
            label="얼굴 최대 전송률"
            help="얼굴 블렌드쉐이프를 보내는 속도의 상한이에요."
            value={o.max_face_rate}
            fallback={60}
            max={120}
            onChange={(v) => edit((d) => void (d.output.max_face_rate = v))}
          />
      </Group>
    </>
  );
}

/// Zero means unlimited.
function RateField({
  label,
  help,
  value,
  fallback,
  max,
  onChange,
}: {
  label: string;
  help: string;
  value: number;
  fallback: number;
  max: number;
  onChange: (v: number) => void;
}) {
  const limited = value > 0;
  return (
    <Row label={label} help={help}>
      {limited && <NumberInput value={value} min={1} max={max} suffix="Hz" onChange={onChange} />}
      <Segmented
        size="sm"
        value={limited ? "on" : "off"}
        options={[
          ["off", "제한 없음"],
          ["on", "상한"],
        ]}
        onChange={(v) => onChange(v === "on" ? fallback : 0)}
      />
    </Row>
  );
}

function VrChat({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const actors = useApp((st) => st.scene?.actors ?? []);
  const v = s.vrchat;
  const options: [number, string][] = [[-1, "선택 안 함"], ...actors.map((a): [number, string] => [a.id, a.name])];
  return (
    <Group title="VRChat OSC">
      <Row label="VRChat OSC 트래커 보내기" help="엉덩이, 가슴, 발, 무릎, 팔꿈치 위치를 /tracking/trackers로 보내요.">
        <Switch checked={v.enabled} onChange={(x) => edit((d) => void (d.vrchat.enabled = x))} label="VRChat OSC 트래커 보내기" />
      </Row>
      <Row label="대상" help="VRChat이 OSC를 받는 주소와 포트예요. 보통 127.0.0.1:9000이에요." dim={!v.enabled}>
          <Input
            value={v.host}
            onChange={(e) => edit((d) => void (d.vrchat.host = e.target.value))}
            placeholder="127.0.0.1"
            className="num w-36"
          />
          <span className="text-fg-4">:</span>
          <NumberInput value={v.port} min={1} max={65535} onChange={(x) => edit((d) => void (d.vrchat.port = x))} />
      </Row>
      <Row label="액터" help="이 액터의 포즈를 트래커로 보내요." dim={!v.enabled}>
          <Select
            value={v.actor ?? -1}
            options={options}
            onChange={(x) => edit((d) => void (d.vrchat.actor = x < 0 ? null : x))}
            className="w-48"
          />
      </Row>
    </Group>
  );
}

function Recording({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const fallback = useApp((st) => st.recordingsDir);
  const r = s.recording;
  const pick = async () => {
    const dir = await api.pickFolder();
    if (dir) edit((d) => void (d.recording.dir = dir));
  };
  return (
    <Group title="녹화">
      <Row label="저장 폴더" help="비워 두면 기본 폴더에 저장해요.">
        <Input
          value={r.dir}
          onChange={(e) => edit((d) => void (d.recording.dir = e.target.value))}
          placeholder={fallback ? shortPath(fallback, 34) : "기본 폴더"}
          className="w-56"
          title={r.dir || fallback}
        />
        <Button onClick={pick}>폴더 선택…</Button>
        <IconButton label="폴더 열기" onClick={() => api.openPath(r.dir || fallback)} disabled={!(r.dir || fallback)}>
          <FolderOpen size={16} />
        </IconButton>
      </Row>
      <Row label="녹화 FPS" help="테이크에 저장하는 프레임 수예요. 입력이 이보다 느리면 그대로 저장해요.">
        <Segmented
          size="sm"
          value={r.fps}
          options={[
            [30, "30"],
            [60, "60"],
            [120, "120"],
          ]}
          onChange={(x) => edit((d) => void (d.recording.fps = x))}
        />
        <NumberInput value={r.fps} min={1} max={240} suffix="fps" onChange={(x) => edit((d) => void (d.recording.fps = x))} />
      </Row>
    </Group>
  );
}

function LocalApi({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const [status, setStatus] = useState<ApiStatus | null>(null);
  const a = s.api;
  // 설정 저장(150 ms 뒤)과 다시 열기가 끝난 뒤에 읽는다
  useEffect(() => {
    let alive = true;
    const t = setTimeout(() => api.apiStatus().then((x) => alive && setStatus(x)).catch(() => {}), 400);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [a.enabled, a.port]);
  const dataDir = status?.token_file.replace(/[\\/][^\\/]*$/, "") ?? "";
  return (
    <>
      <Group title="HTTP API">
        <Row label="로컬 API 켜기" help="이 PC(127.0.0.1)에서만 열려요. 다른 PC에서는 접속할 수 없어요.">
          <Switch checked={a.enabled} onChange={(v) => edit((d) => void (d.api.enabled = v))} label="로컬 API 켜기" />
        </Row>
        <Row label="포트" help="기본은 9989예요. 바꾸면 바로 다시 열어요." dim={!a.enabled}>
          <NumberInput value={a.port} min={1} max={65535} onChange={(v) => edit((d) => void (d.api.port = v))} />
        </Row>
        <Row label="상태" help={status?.error ?? undefined}>
          {status && (
            <span className="flex items-center gap-2 text-sm text-fg-2">
              <StatusDot health={status.running ? "live" : status.error ? "error" : "off"} />
              <span className="num">{status.running ? status.url : status.error ? "열지 못했어요" : "꺼져 있어요"}</span>
            </span>
          )}
        </Row>
      </Group>
      <Group title="토큰">
        <Row
          label="토큰 파일"
          help={`${status?.token_file ?? "agent-api.token"} · 요청마다 Authorization: Bearer <토큰> 헤더가 필요해요. CLI와 MCP는 이 파일을 알아서 읽어요.`}
        >
          <Button icon={<FolderOpen size={15} />} onClick={() => api.openPath(dataDir)} disabled={!dataDir}>
            폴더 열기
          </Button>
        </Row>
      </Group>
      <Group title="CLI와 MCP">
        <Row label="명령줄" help="orvit status, orvit scenes open <이름>, orvit record start처럼 실행 중인 앱을 제어해요." />
        <Row label="MCP 서버" help="AI 에이전트 설정에 command: orvit, args: [mcp]를 넣으면 이 앱을 도구로 써요. 자세한 건 docs/api.md에 있어요." />
      </Group>
    </>
  );
}

function Import() {
  const toast = useApp((s) => s.toast);
  const [notes, setNotes] = useState(lastNotes);
  const [busy, setBusy] = useState(false);
  const run = async () => {
    const dir = await api.pickFolder();
    if (!dir) return;
    setBusy(true);
    try {
      const n = await api.importLegacy(dir);
      lastNotes = n;
      setNotes(n);
      const ws = await api.workspace();
      useApp.setState({ settings: ws.settings, scene: ws.scene, issues: ws.issues, recordingsDir: ws.recordings_dir });
      await useApp.getState().refreshScenes();
      toast(`가져오기를 마쳤어요. 씬 ${useApp.getState().scenes.length}개 ✦`, "ok");
    } catch (e) {
      toast(`가져오지 못했어요: ${errText(e)}`, "error");
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <Group title="가져오기">
        <Row
          label="예전 Orvit(Electron)의 설정, 씬, 손가락 모델"
          help="설치판은 보통 %APPDATA%\handprotokol, 개발 실행은 예전 프로젝트 폴더에 있어요."
        >
          <Button onClick={run} disabled={busy}>
            {busy ? "가져오는 중…" : "폴더 선택…"}
          </Button>
        </Row>
      </Group>
      {notes.length > 0 && (
        <Group title="가져오며 확인할 점">
          <ul className="space-y-1 px-4 py-3">
            {notes.map((n, i) => (
              <li key={i} className="flex items-start gap-2.5 py-1 text-sm text-fg-2">
                <StatusDot health="waiting" className="mt-1.5" />
                <span className="select-text">{n}</span>
              </li>
            ))}
          </ul>
        </Group>
      )}
    </>
  );
}

function AccountSettings() {
  const account = useApp((s) => s.account);
  const setAccount = useApp((s) => s.setAccount);
  const date = (s: number) => (s ? new Date(s * 1000).toLocaleString("ko-KR") : "—");
  const mask = (k: string) => k.split("-").map((p, i, a) => (i === 0 || i === a.length - 1 ? p : "****")).join("-");
  if (!account.email)
    return (
      <Group title="계정">
        <Row label="로그인하지 않았어요" help="씬을 만들거나 열려면 로그인과 라이선스 등록이 필요해요.">
          <Button variant="primary" onClick={() => useApp.setState({ auth: "login", pending: null })}>
            로그인
          </Button>
        </Row>
      </Group>
    );
  return (
    <>
      <Group title="계정">
        <Row label="이메일">
          <span className="text-fg-2">{account.email}</span>
        </Row>
        <Row label="로그인한 날짜">
          <span className="num text-fg-2">{date(account.signed_in_at)}</span>
        </Row>
        <Row label="로그아웃" help="열려 있는 씬은 그대로 두고, 다음에 씬을 열 때 다시 로그인해요.">
          <Button variant="danger" onClick={async () => setAccount(await api.signOut())}>
            로그아웃
          </Button>
        </Row>
      </Group>
      <Group title="라이선스">
        <Row label="상태" help={account.license ? undefined : "등록해야 씬을 만들거나 열 수 있어요."}>
          <span className={account.license ? "text-fg-2" : "text-fg-3"}>{account.license?.edition ?? "등록 안 됨"}</span>
        </Row>
        {account.license && (
          <>
            <Row label="키">
              <span className="num tracking-wider text-fg-2">{mask(account.license.key)}</span>
            </Row>
            <Row label="등록한 날짜">
              <span className="num text-fg-2">{date(account.license.activated_at)}</span>
            </Row>
          </>
        )}
        <Row label={account.license ? "이 PC에서 해제" : "라이선스 등록"} help={account.license ? "다른 PC로 옮길 때 먼저 해제해요." : "구매 메일로 받은 키를 입력해요."}>
          {account.license ? (
            <Button onClick={async () => setAccount(await api.deactivate())}>해제</Button>
          ) : (
            <Button variant="primary" onClick={() => useApp.setState({ auth: "license", pending: null })}>
              등록
            </Button>
          )}
        </Row>
      </Group>
      <p className="mt-4 text-sm text-desc">지금은 개발용 임시 계정과 라이선스예요. 판매 전에 라이선스 서버 확인으로 바꿔야 해요.</p>
    </>
  );
}

function About() {
  const info = useApp((s) => s.info);
  if (!info) return null;
  return (
    <Group title="Orvit Protocol">
      <Row label="버전">
        <span className="num text-fg-2">{info.version}</span>
      </Row>
      <Row label="데이터 폴더" help={info.data_dir}>
        <Button icon={<FolderOpen size={15} />} onClick={() => api.openPath(info.data_dir)}>
          폴더 열기
        </Button>
      </Row>
      <Row
        label="포터블 모드"
        help={info.portable ? "실행 파일 옆 폴더에 설정과 씬을 저장해요." : "사용자 폴더(AppData)에 설정과 씬을 저장해요."}
      >
        <span className={cx("text-sm", info.portable ? "text-fg-2" : "text-fg-3")}>{info.portable ? "켜짐" : "꺼짐"}</span>
      </Row>
    </Group>
  );
}
