// 설정 > AI 에이전트, 로컬 API, 업데이트와 정보

import { useEffect, useState } from "react";
import { Check, ChevronDown, Copy, Eye, EyeOff, FolderOpen, RefreshCw } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import { checkNow, skipVersion, useUpdate } from "../lib/update";
import type { AgentClient, ApiStatus, CliPathStatus, Settings as SettingsT } from "../lib/types";
import { Button, cx, IconButton, Modal, NumberInput, StatusDot, Switch } from "../components/ui";
import { Group, Row } from "./settings-parts";
import claudeLogo from "../assets/agents/claude.svg";
import cursorLogo from "../assets/agents/cursor.svg";
import geminiLogo from "../assets/agents/googlegemini.svg";
import lmstudioLogo from "../assets/agents/lmstudio.svg";
import openaiLogo from "../assets/agents/openai.svg";
import vscodeLogo from "../assets/agents/visualstudiocode.svg";
import windsurfLogo from "../assets/agents/windsurf.svg";
import zedLogo from "../assets/agents/zedindustries.svg";

function useCopy(): [string | null, (key: string, text: string) => void] {
  const [copied, setCopied] = useState<string | null>(null);
  const copy = (key: string, text: string) => {
    void navigator.clipboard.writeText(text).then(() => {
      setCopied(key);
      setTimeout(() => setCopied((c) => (c === key ? null : c)), 1500);
    });
  };
  return [copied, copy];
}

function CopyButton({ copied, onClick, label = "복사" }: { copied: boolean; onClick: () => void; label?: string }) {
  return (
    <IconButton label={copied ? "복사했어요" : label} onClick={onClick}>
      {copied ? <Check size={15} className="text-ok" /> : <Copy size={15} />}
    </IconButton>
  );
}

function Code({ children }: { children: string }) {
  return (
    <pre className="num overflow-x-auto rounded-lg border border-line-strong bg-well px-3 py-2.5 font-mono text-[12.5px] leading-5 whitespace-pre text-fg-2">
      {children}
    </pre>
  );
}

// AI 에이전트

// 로고는 simple-icons(CC0) 글리프. 브랜드색 타일 위에 흰색으로 찍는다
const LOGOS: Record<string, { src: string; bg: string }> = {
  "claude-code": { src: claudeLogo, bg: "#D97757" },
  "claude-desktop": { src: claudeLogo, bg: "#D97757" },
  codex: { src: openaiLogo, bg: "#0d0d0d" },
  cursor: { src: cursorLogo, bg: "#0d0d0d" },
  vscode: { src: vscodeLogo, bg: "#007ACC" },
  windsurf: { src: windsurfLogo, bg: "#0B100F" },
  gemini: { src: geminiLogo, bg: "#8E75B2" },
  zed: { src: zedLogo, bg: "#084CCF" },
  lmstudio: { src: lmstudioLogo, bg: "#0d0d0d" },
};

function AgentLogo({ id, dim }: { id: string; dim?: boolean }) {
  const logo = LOGOS[id];
  if (!logo) return <span className="size-8 shrink-0 rounded-lg bg-fill" />;
  const mask = `url("${logo.src}") center / contain no-repeat`;
  return (
    <span
      className={cx("flex size-8 shrink-0 items-center justify-center rounded-lg shadow-control", dim && "opacity-45")}
      style={{ background: logo.bg }}
    >
      <span className="size-[17px] bg-white" style={{ mask, WebkitMask: mask }} />
    </span>
  );
}

export function Agents({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const toast = useApp((st) => st.toast);
  const [list, setList] = useState<AgentClient[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [copied, copy] = useCopy();

  useEffect(() => {
    api.agents().then(setList).catch(() => setList([]));
  }, []);

  const act = async (c: AgentClient, connect: boolean) => {
    setBusy(c.id);
    try {
      const next = connect ? await api.agentConnect(c.id) : await api.agentDisconnect(c.id);
      setList((l) => l?.map((x) => (x.id === c.id ? next : x)) ?? null);
      toast(connect ? `${c.name}에 연결했어요. ${next.restart_hint}` : `${c.name}에서 Orvit을 뺐어요.`, "ok");
    } catch (e) {
      toast(errText(e), "error");
      setOpen(c.id);
    } finally {
      setBusy(null);
    }
  };

  // 설치된 앱이 위로
  const sorted = [...(list ?? [])].sort((a, b) => Number(b.installed || b.connected) - Number(a.installed || a.connected));

  return (
    <>
      {!s.api.enabled && (
        <Group>
          <Row label="로컬 API가 꺼져 있어요" help="에이전트는 로컬 API로 이 앱을 움직여요. 켜야 연결한 도구가 동작해요.">
            <Button variant="primary" onClick={() => edit((d) => void (d.api.enabled = true))}>
              켜기
            </Button>
          </Row>
        </Group>
      )}
      <Group title="코드 에이전트">
        {list === null && <div className="h-[66px]" />}
        {sorted.map((c) => (
          <AgentRow
            key={c.id}
            c={c}
            busy={busy === c.id}
            open={open === c.id}
            onToggle={() => setOpen((o) => (o === c.id ? null : c.id))}
            onConnect={() => act(c, true)}
            onDisconnect={() => act(c, false)}
            copied={copied === c.id}
            onCopy={() => copy(c.id, c.snippet)}
          />
        ))}
      </Group>
      <p className="mt-3 text-sm break-keep text-desc">
        연결하면 각 앱 설정에 orvit 항목 하나만 넣어요. 고치기 전 파일은 같은 폴더에 .orvit.bak으로 남겨요. 토큰은 넣지 않아요. MCP 서버가 실행될 때 이 PC의 토큰 파일을 읽어요.
      </p>
    </>
  );
}

function AgentRow({
  c,
  busy,
  open,
  onToggle,
  onConnect,
  onDisconnect,
  copied,
  onCopy,
}: {
  c: AgentClient;
  busy: boolean;
  open: boolean;
  onToggle: () => void;
  onConnect: () => void;
  onDisconnect: () => void;
  copied: boolean;
  onCopy: () => void;
}) {
  const state = c.connected && !c.outdated ? "connected" : c.outdated ? "outdated" : c.installed ? "installed" : "missing";
  const line = {
    connected: "연결됨",
    outdated: "다른 위치의 orvit을 가리키고 있어요. 다시 연결해 주세요.",
    installed: "설치됨",
    missing: "이 PC에서 찾지 못했어요",
  }[state];
  return (
    <div className="relative after:absolute after:inset-x-4 after:bottom-0 after:h-px after:bg-edge-soft last:after:hidden">
      <div className="flex min-h-[66px] items-center justify-between gap-6 p-4">
        <div className="flex min-w-0 items-center gap-3">
          <AgentLogo id={c.id} dim={state === "missing"} />
          <div className="min-w-0">
            <div className="font-medium text-fg">{c.name}</div>
            <div className={cx("mt-0.5 flex items-center gap-1.5 text-sm", state === "missing" ? "text-fg-4" : "text-desc")}>
              {state === "connected" && <StatusDot health="live" />}
              {state === "outdated" && <StatusDot health="waiting" />}
              {line}
            </div>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {state === "connected" ? (
            <Button variant="ghost" onClick={onDisconnect} disabled={busy}>
              연결 해제
            </Button>
          ) : (
            <Button onClick={onConnect} disabled={busy}>
              {busy ? "연결 중…" : state === "outdated" ? "다시 연결" : "연결"}
            </Button>
          )}
          <IconButton label="직접 설정" active={open} onClick={onToggle}>
            <ChevronDown size={16} className={cx("transition-transform duration-150", open && "rotate-180")} />
          </IconButton>
        </div>
      </div>
      {open && (
        <div className="-mt-1 flex flex-col gap-2 px-4 pb-4">
          {c.error && <div className="text-sm break-keep text-err">{c.error}</div>}
          <div className="flex items-center justify-between gap-3">
            <span className="min-w-0 truncate text-sm text-fg-3" title={c.config_path ?? undefined}>
              {c.id === "claude-code" ? "터미널에서 실행" : c.config_path}
            </span>
            <CopyButton copied={copied} onClick={onCopy} />
          </div>
          <Code>{c.snippet}</Code>
          <div className="text-sm text-fg-4">{c.restart_hint}</div>
        </div>
      )}
    </div>
  );
}

// 로컬 API

export function LocalApi({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const toast = useApp((st) => st.toast);
  const [status, setStatus] = useState<ApiStatus | null>(null);
  const [token, setToken] = useState<string | null>(null);
  const [shown, setShown] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [cli, setCli] = useState<CliPathStatus | null>(null);
  const [copied, copy] = useCopy();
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
  useEffect(() => {
    api.apiToken().then(setToken).catch(() => {});
    api.cliPath().then(setCli).catch(() => {});
  }, []);

  const dataDir = status?.token_file.replace(/[\\/][^\\/]*$/, "") ?? "";
  // orv_7K2M ••••••• J6ZB
  const masked = token ? `${token.slice(0, 8)} ••••••• ${token.slice(-4)}` : "";

  const rotate = async () => {
    setConfirm(false);
    try {
      setToken(await api.apiTokenRotate());
      setShown(true);
      toast("새 토큰을 만들었어요. 예전 토큰은 이제 안 돼요.", "ok");
    } catch (e) {
      toast(errText(e), "error");
    }
  };
  const setPath = async (on: boolean) => {
    try {
      setCli(await api.cliPathSet(on));
      toast(on ? "PATH에 넣었어요. 새로 여는 터미널부터 orvit 명령을 쓸 수 있어요." : "PATH에서 뺐어요.", "ok");
    } catch (e) {
      toast(errText(e), "error");
    }
  };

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
        <Row label="API 토큰" help="스크립트는 Bearer 토큰으로 보내요. CLI와 MCP는 알아서 읽어요.">
          <span className="num font-mono text-[13px] text-fg-2 select-all">{shown ? token : masked}</span>
          <IconButton label={shown ? "가리기" : "보기"} onClick={() => setShown((v) => !v)} disabled={!token}>
            {shown ? <EyeOff size={15} /> : <Eye size={15} />}
          </IconButton>
          <CopyButton copied={copied === "token"} onClick={() => token && copy("token", token)} />
        </Row>
        <Row label="새로 만들기" help="토큰이 밖으로 새었을 때만 바꾸세요. 지금 토큰을 넣어 둔 스크립트는 고쳐야 해요.">
          <Button icon={<RefreshCw size={14} />} onClick={() => setConfirm(true)} disabled={!token}>
            새로 만들기
          </Button>
        </Row>
        <Row label="토큰 파일" help={status?.token_file ?? "agent-api.token"}>
          <Button icon={<FolderOpen size={15} />} onClick={() => api.openPath(dataDir)} disabled={!dataDir}>
            폴더 열기
          </Button>
        </Row>
      </Group>

      <Group title="명령줄">
        <Row
          label="터미널에서 orvit 쓰기"
          help={
            cli?.shadowed_by
              ? `PATH에서 다른 orvit.exe(${cli.shadowed_by})가 먼저 잡혀요.`
              : "켜면 사용자 PATH에 이 앱 폴더를 넣어요. 새로 여는 터미널에서 orvit status, orvit record start를 바로 쓸 수 있어요."
          }
        >
          <Switch checked={!!cli?.installed} onChange={setPath} label="터미널에서 orvit 쓰기" />
        </Row>
        <div className="flex flex-col gap-2 px-4 pt-1 pb-4">
          <div className="flex items-center justify-between">
            <span className="text-sm text-fg-3">써 보기</span>
            <CopyButton copied={copied === "cli"} onClick={() => copy("cli", "orvit status")} />
          </div>
          <Code>{"orvit status\norvit record start\norvit connect codex"}</Code>
        </div>
      </Group>

      <Modal open={confirm} onClose={() => setConfirm(false)}>
        <div className="p-6">
          <div className="text-lg font-medium text-fg">토큰을 새로 만들까요?</div>
          <p className="mt-2 text-sm break-keep text-desc">
            지금 토큰은 바로 쓸 수 없게 돼요. CLI와 연결한 에이전트는 다음 실행부터 새 토큰을 알아서 읽고, 토큰을 직접 넣은 스크립트만 바꾸면 돼요.
          </p>
          <div className="mt-6 flex justify-end gap-2">
            <Button variant="ghost" onClick={() => setConfirm(false)}>
              취소
            </Button>
            <Button variant="primary" onClick={rotate}>
              새로 만들기
            </Button>
          </div>
        </div>
      </Modal>
    </>
  );
}

// 업데이트

function ago(sec: number | null): string {
  if (!sec) return "아직 확인하지 않았어요";
  const d = Math.max(0, Date.now() / 1000 - sec);
  if (d < 60) return "방금 확인했어요";
  if (d < 3600) return `${Math.floor(d / 60)}분 전에 확인했어요`;
  if (d < 86400) return `${Math.floor(d / 3600)}시간 전에 확인했어요`;
  return `${new Date(sec * 1000).toLocaleDateString("ko-KR", { month: "long", day: "numeric" })}에 확인했어요`;
}

export function Updates({ s }: { s: SettingsT }) {
  const edit = useApp((st) => st.editSettings);
  const { status, checking } = useUpdate();
  const r = status?.latest;
  const has = !!status?.available && !!r;
  const check = () => void checkNow().catch(() => {});

  let label = "최신 버전이에요";
  let help = ago(status?.checked_at ?? null);
  if (status?.error) {
    label = "확인하지 못했어요";
    help = status.error;
  } else if (has) {
    label = `새 버전 ${r.version}이 있어요`;
    help = r.published_at ? `${new Date(r.published_at).toLocaleDateString("ko-KR", { year: "numeric", month: "long", day: "numeric" })} 공개` : help;
  }

  return (
    <Group title="업데이트">
      <Row label="지금 쓰는 버전">
        <span className="num text-fg-2">{status?.current}</span>
      </Row>
      <Row label={label} help={help}>
        {has ? (
          <>
            <Button variant="ghost" onClick={() => api.openPath(r.url)}>
              릴리스 노트
            </Button>
            <Button variant="primary" onClick={() => api.openPath(r.download_url ?? r.url)}>
              다운로드
            </Button>
          </>
        ) : (
          <Button icon={<RefreshCw size={14} className={cx(checking && "animate-spin")} />} onClick={check} disabled={checking}>
            {checking ? "확인 중…" : "지금 확인"}
          </Button>
        )}
      </Row>
      {has && r.notes && (
        <div className="px-4 pb-4">
          <ul className="flex flex-col gap-1 rounded-lg bg-well px-3.5 py-3 text-sm break-keep text-fg-2">
            {r.notes
              .split("\n")
              .map((l) => l.trim().replace(/^[-*]\s*/, ""))
              .filter(Boolean)
              .map((l, i) => (
                <li key={i}>{l}</li>
              ))}
          </ul>
        </div>
      )}
      {status?.skipped && (
        <Row label="이 버전은 건너뛰었어요" help="사이드바에 알림을 띄우지 않아요.">
          <Button variant="ghost" onClick={() => void skipVersion(null)}>
            다시 알리기
          </Button>
        </Row>
      )}
      <Row label="자동으로 확인" help="켜 두면 앱을 켤 때와 6시간마다 확인해요. 새 버전이 있으면 사이드바에 알려 줘요.">
        <Switch checked={s.update.auto_check} onChange={(v) => edit((d) => void (d.update.auto_check = v))} label="자동으로 확인" />
      </Row>
    </Group>
  );
}
