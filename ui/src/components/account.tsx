// 계정과 라이선스 화면. 허브의 "계정" 탭과 설정의 "계정과 라이선스"가 같이 쓴다.
// 라이선스 확인과 오프라인 유예는 crates/orvit-app/src/account/mod.rs.

import { useState } from "react";
import { api } from "../lib/api";
import { ago } from "../lib/format";
import { errText, useApp } from "../lib/store";
import type { Activation, Account, License } from "../lib/types";
import { Group, Row } from "../pages/settings-parts";
import { Button, Modal, StatusDot } from "./ui";

export const day = (s: number | null) => (s ? new Date(s * 1000).toLocaleDateString("ko-KR") : "—");

const PLAN: Record<string, string> = { standard: "스탠다드" };
export const planLabel = (p: string) => PLAN[p] ?? p;

export function seatText(l: License) {
  return `PC ${l.activations.length}/${l.seats}대`;
}

/** 등록, 해제처럼 서버에 가는 버튼. 실패하면 토스트로 */
function useAct() {
  const setAccount = useApp((s) => s.setAccount);
  const toast = useApp((s) => s.toast);
  const [busy, setBusy] = useState<string | null>(null);
  const run = async (key: string, f: () => Promise<Account>, done?: string) => {
    setBusy(key);
    try {
      setAccount(await f());
      if (done) toast(done, "ok");
    } catch (e) {
      toast(errText(e), "error");
    } finally {
      setBusy(null);
    }
  };
  return { busy, run };
}

function licenseLine(a: Account): { health: "live" | "waiting" | "error"; text: string } {
  if (a.licensed && a.offline) return { health: "waiting", text: "오프라인으로 쓰는 중" };
  if (a.licensed) return { health: "live", text: "사용 중" };
  if (a.problem) return { health: "error", text: a.problem };
  return { health: "waiting", text: "등록 안 됨" };
}

export function AccountPanel() {
  const account = useApp((s) => s.account);
  const setAccount = useApp((s) => s.setAccount);
  const { busy, run } = useAct();
  const [release, setRelease] = useState<Activation | "this" | null>(null);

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

  const lic = account.license;
  const line = licenseLine(account);
  const others = lic?.activations.filter((x) => !x.this_machine) ?? [];
  return (
    <>
      <Group title="계정">
        <Row label="이메일">
          <span className="text-fg-2">{account.email}</span>
        </Row>
        {account.site && (
          <Row label="웹에서 관리" help="홈페이지에서도 라이선스를 보고, 키를 넣고, PC를 해제할 수 있어요.">
            <Button onClick={() => api.openPath(`${account.site}/account`)}>열기</Button>
          </Row>
        )}
        <Row label="로그아웃" help="로그아웃해도 이 PC의 라이선스 등록은 남아요. 다른 PC로 옮기려면 먼저 아래에서 해제해요.">
          <Button variant="danger" onClick={async () => setAccount(await api.signOut())}>
            로그아웃
          </Button>
        </Row>
      </Group>

      <Group title="라이선스">
        <Row label="상태" help={account.licensed ? undefined : "등록해야 씬을 만들거나 열 수 있어요."}>
          <span className="flex items-center gap-2 text-fg-2">
            <StatusDot health={line.health} />
            <span className="max-w-[320px] text-right break-keep">{line.text}</span>
          </span>
        </Row>
        {lic && (
          <>
            <Row label="플랜">
              <span className="text-fg-2">
                {planLabel(lic.plan)} · {seatText(lic)}
              </span>
            </Row>
            <Row label="키">
              <span className="num tracking-wider text-fg-2">{lic.key_hint}</span>
            </Row>
            <Row label="기간">
              <span className="num text-fg-2">{lic.expires_at ? `${day(lic.expires_at)}까지` : "기간 없음"}</span>
            </Row>
          </>
        )}
        {account.activation_id && (
          <Row
            label="마지막 확인"
            help={
              account.offline
                ? `라이선스 서버에 닿지 않아요. ${day(account.valid_until)}까지는 인터넷 없이도 씬을 열 수 있어요.`
                : `켜 둔 동안 6시간마다 확인해요. 연결이 끊겨도 ${day(account.valid_until)}까지는 그대로 쓸 수 있어요.`
            }
          >
            <span className="num text-fg-3">{account.checked_at ? ago(account.checked_at) : "—"}</span>
            <Button size="sm" disabled={busy !== null} onClick={() => run("refresh", api.refreshAccount)}>
              다시 확인
            </Button>
          </Row>
        )}
        {account.activation_id ? (
          <Row label="이 PC에서 해제" help="다른 PC로 옮길 때 먼저 해제해요. 열려 있는 씬은 그대로예요.">
            <Button disabled={busy !== null} onClick={() => setRelease("this")}>
              해제
            </Button>
          </Row>
        ) : (
          <Row label="라이선스 등록" help="구매 메일로 받은 키를 입력하거나, 이 계정의 라이선스를 골라요.">
            <Button variant="primary" onClick={() => useApp.setState({ auth: "license", pending: null })}>
              등록
            </Button>
          </Row>
        )}
      </Group>

      {lic && lic.activations.length > 0 && (
        <Group title="이 라이선스를 쓰는 PC">
          {lic.activations.map((x) => (
            <Row
              key={x.id}
              label={x.this_machine ? `${x.machine_name} (이 PC)` : x.machine_name || "이름 없는 PC"}
              help={`${day(x.activated_at)}에 등록 · 마지막 확인 ${ago(x.last_seen_at)}`}
            >
              {!x.this_machine && (
                <Button size="sm" disabled={busy !== null} onClick={() => setRelease(x)}>
                  해제
                </Button>
              )}
            </Row>
          ))}
        </Group>
      )}
      {others.length > 0 && <p className="mt-4 text-sm break-keep text-desc">손에 없는 PC(고장, 포맷)는 여기서 해제하면 그 자리를 다른 PC에 쓸 수 있어요.</p>}

      <ReleaseDialog
        target={release}
        machine={account.machine_name}
        onClose={() => setRelease(null)}
        onConfirm={(t) => {
          setRelease(null);
          if (t === "this") void run("this", api.deactivate, "이 PC의 라이선스 등록을 해제했어요.");
          else void run(t.id, () => api.release(t.id), `${t.machine_name}의 등록을 해제했어요.`);
        }}
      />
    </>
  );
}

function ReleaseDialog({
  target,
  machine,
  onClose,
  onConfirm,
}: {
  target: Activation | "this" | null;
  machine: string;
  onClose(): void;
  onConfirm(t: Activation | "this"): void;
}) {
  if (!target) return null;
  const name = target === "this" ? machine : target.machine_name;
  return (
    <Modal open onClose={onClose} width={420}>
      <div className="p-6">
        <h2 className="text-lg font-semibold text-fg">{target === "this" ? "이 PC에서 해제" : "다른 PC 해제"}</h2>
        <p className="mt-2 break-keep text-desc">
          {target === "this"
            ? `${name}에서 라이선스 등록을 풀어요. 열려 있는 씬은 그대로 두고, 다음에 씬을 열 때부터 다시 등록해야 해요.`
            : `${name}의 등록을 풀어요. 그 PC는 다음에 서버와 연결될 때부터 씬을 새로 열 수 없어요.`}
        </p>
        <div className="mt-6 flex justify-end gap-2">
          <Button variant="ghost" onClick={onClose}>
            취소
          </Button>
          <Button variant="danger" onClick={() => onConfirm(target)}>
            해제
          </Button>
        </div>
      </div>
    </Modal>
  );
}
