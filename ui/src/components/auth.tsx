// 로그인(가입), 라이선스 등록 모달. 계정은 Neon Auth, 라이선스는 라이선스 서버 (crates/orvit-app/src/account)

import { useEffect, useState } from "react";
import { Check, Eye, EyeOff, X } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import type { Account, License } from "../lib/types";
import { day, planLabel, seatText } from "./account";
import { Bubble, MASCOT } from "./chrome";
import { Button, cx, IconButton, Input } from "./ui";
import logo from "../assets/logo-mark.png";

function Backdrop({ children }: { children: React.ReactNode }) {
  return <div className="animate-fade-in fixed inset-x-0 top-11 bottom-0 z-50 flex items-center justify-center bg-black/60">{children}</div>;
}

function Field({
  label,
  value,
  onChange,
  type = "text",
  placeholder,
  autoFocus,
  onFocus,
  onBlur,
  right,
  code,
}: {
  label: string;
  value: string;
  onChange(v: string): void;
  type?: string;
  placeholder: string;
  autoFocus?: boolean;
  onFocus?(): void;
  onBlur?(): void;
  right?: React.ReactNode;
  /** 메일로 받은 숫자 코드 칸 */
  code?: boolean;
}) {
  return (
    <label className="flex h-12 items-center gap-4 px-4">
      <span className="w-14 shrink-0 text-fg-3">{label}</span>
      <input
        autoFocus={autoFocus}
        type={type}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onFocus={onFocus}
        onBlur={onBlur}
        placeholder={placeholder}
        inputMode={code ? "numeric" : undefined}
        autoComplete={code ? "one-time-code" : undefined}
        className={cx("min-w-0 flex-1 bg-transparent text-fg-2 outline-none placeholder:text-fg-4", code && "font-mono tracking-[0.3em]")}
      />
      {right}
    </label>
  );
}

// bilibili 로그인 화면 참고. 비밀번호 칸에 포커스가 있으면 캐릭터가 눈을 가린다
export function LoginModal() {
  const { account, setAccount, authDone, authCancel } = useApp();
  const [mode, setMode] = useState<"login" | "signup">("login");
  const [email, setEmail] = useState(account.last_email ?? "");
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [pwFocus, setPwFocus] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [code, setCode] = useState("");
  const [resent, setResent] = useState(false);
  const signup = mode === "signup";
  // 가입 확인을 켜 두면 가입(또는 확인 안 한 계정의 로그인) 뒤에 메일로 받은 코드를 넣는다
  const verifying = !!account.verify_email;

  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const submit = () => {
    return run(async () => {
      const a = await (signup ? api.signUp(email, password) : api.signIn(email, password));
      setAccount(a);
      if (a.verify_email) {
        setCode("");
        setResent(false);
      } else authDone();
    });
  };
  const verify = () =>
    run(async () => {
      setAccount(await api.verifyEmail(code));
      authDone();
    });
  const resend = () =>
    run(async () => {
      await api.resendCode();
      setResent(true);
    });
  const back = () =>
    run(async () => {
      setAccount(await api.cancelVerify());
      setCode("");
      setMode("login");
    });
  const switchTo = (m: "login" | "signup") => {
    setMode(m);
    setError(null);
  };
  const line = error
    ? "어라, 다시 해 볼까요?"
    : busy
      ? "확인하는 중…"
      : verifying
        ? "메일함을 열어 봐요!"
        : pwFocus
          ? "안 봐요, 안 봐!"
          : signup
            ? "처음이군요, 반가워요!"
            : "어서 와요!";
  const eye = (
    <button type="button" onClick={() => setShow(!show)} className="text-fg-3 hover:text-fg-2" title={show ? "비밀번호 가리기" : "비밀번호 보기"}>
      {show ? <Eye size={16} /> : <EyeOff size={16} />}
    </button>
  );

  return (
    <Backdrop>
      {/* 가입은 비밀번호 조건 줄만큼(24px) 키운다. 아래 캐릭터가 문구를 가리지 않게 */}
      <div className={cx("animate-pop-in relative w-[800px] overflow-hidden rounded-xl bg-raised shadow-pop", signup && !verifying ? "h-[564px]" : "h-[540px]")}>
        <IconButton label="닫기" onClick={authCancel} className="absolute top-3 right-3 z-10">
          <X size={16} />
        </IconButton>
        <div className="flex h-full">
          <div className="flex w-[330px] flex-col px-10 pt-12">
            <img src={logo} alt="" className="size-11" />
            <div className="mt-5 text-xl font-semibold text-fg">Orvit Protocol</div>
            <p className="mt-2 text-desc">
              모션캡처를 VTuber 앱으로,
              <br />
              지연 없이 VMC로 보내요.
            </p>
            <p className="mt-3 text-sm text-fg-3">Warudo · VSeeFace · Unity · VRChat</p>
          </div>
          <div className="my-12 w-px bg-line" />
          {verifying ? (
            <form
              className="flex flex-1 flex-col px-11 pt-11"
              onSubmit={(e) => {
                e.preventDefault();
                verify();
              }}
            >
              <h2 className="text-lg font-semibold text-fg">메일 확인</h2>
              <p className="mt-1 text-desc break-keep">{account.verify_email}로 보낸 6자리 코드를 넣어 주세요. 메일이 안 보이면 스팸함도 봐 주세요.</p>
              <div className="mt-6 overflow-hidden rounded-lg border border-line-strong bg-well shadow-low transition-colors focus-within:border-[#5e69d1]">
                <Field autoFocus code label="코드" value={code} onChange={(v) => setCode(v.replace(/\D/g, "").slice(0, 6))} placeholder="6자리 숫자" />
              </div>
              <div className="mt-5 grid grid-cols-2 gap-3">
                <Button type="button" size="lg" variant="secondary" onClick={back} disabled={busy}>
                  처음으로
                </Button>
                <Button type="submit" size="lg" variant="primary" disabled={busy || code.length !== 6}>
                  확인
                </Button>
              </div>
              {error && <p className="mt-3 text-sm break-keep text-err">{error}</p>}
              <button type="button" className="mt-3 self-start text-sm text-link hover:underline disabled:opacity-50" onClick={resend} disabled={busy}>
                {resent ? "새 코드를 보냈어요" : "코드 다시 받기"}
              </button>
              <p className="mt-5 text-xs leading-relaxed text-desc">코드는 15분 동안 쓸 수 있어요.</p>
            </form>
          ) : (
            <form
              className="flex flex-1 flex-col px-11 pt-11"
              onSubmit={(e) => {
                e.preventDefault();
                submit();
              }}
            >
              <h2 className="text-lg font-semibold text-fg">{signup ? "회원가입" : "로그인"}</h2>
              <p className="mt-1 text-desc">{signup ? "가입한 계정으로 홈페이지에도 로그인해요." : "씬을 만들고 열려면 로그인해요."}</p>
              <div className="mt-6 overflow-hidden rounded-lg border border-line-strong bg-well shadow-low transition-colors focus-within:border-[#5e69d1]">
                <Field autoFocus={!email} label="이메일" value={email} onChange={setEmail} placeholder="이메일을 입력하세요" />
                <div className="h-px bg-line" />
                <Field
                  autoFocus={!!email}
                  label="비밀번호"
                  type={show ? "text" : "password"}
                  value={password}
                  onChange={setPassword}
                  onFocus={() => setPwFocus(true)}
                  onBlur={() => setPwFocus(false)}
                  placeholder="비밀번호를 입력하세요"
                  right={eye}
                />
              </div>
              {/* 조건은 처음부터 보이고, 맞추면 동그라미가 체크로 바뀐다 (확인 칸 대신 눈 버튼으로 친 것을 본다) */}
              {signup && (
                <p className={cx("mt-2 flex items-center gap-1.5 text-xs transition-colors", [...password].length >= 8 ? "text-fg-2" : "text-fg-4")}>
                  {[...password].length >= 8 ? <Check size={13} strokeWidth={2.5} /> : <span className="size-[11px] rounded-full border-[1.5px] border-current" />}
                  8자 이상
                </p>
              )}
              <div className="mt-5 grid grid-cols-2 gap-3">
                <Button type="button" size="lg" variant="secondary" onClick={() => switchTo(signup ? "login" : "signup")} disabled={busy}>
                  {signup ? "로그인으로" : "회원가입"}
                </Button>
                <Button type="submit" size="lg" variant="primary" disabled={busy}>
                  {signup ? "가입하기" : "로그인"}
                </Button>
              </div>
              {error && <p className="mt-3 text-sm break-keep text-err">{error}</p>}
              {!signup && account.site && (
                <button type="button" className="mt-3 self-start text-sm text-link hover:underline" onClick={() => api.openPath(`${account.site}/forgot-password`)}>
                  비밀번호를 잊었어요
                </button>
              )}
              <p className="mt-5 text-xs leading-relaxed text-desc">
                {signup ? "가입하면" : "로그인하면"} 이용약관과 개인정보 처리방침에 동의하는 것으로 봐요.
              </p>
            </form>
          )}
        </div>
        <Peek side="left" cover={pwFocus} />
        <Peek side="right" cover={pwFocus} />
        <Bubble className="absolute bottom-[196px] left-[188px] w-max">{line}</Bubble>
      </div>
    </Backdrop>
  );
}

function Peek({ side, cover }: { side: "left" | "right"; cover: boolean }) {
  const [open, closed] = side === "left" ? [MASCOT.leftOpen, MASCOT.leftClose] : [MASCOT.rightOpen, MASCOT.rightClose];
  const pos = side === "left" ? "left-0" : "right-0";
  return (
    <div className={cx("pointer-events-none absolute bottom-0 h-[210px] w-[233px]", pos)}>
      <img src={open} alt="" className={cx("absolute bottom-0 transition-opacity duration-150", pos, cover ? "opacity-0" : "opacity-100")} />
      <img src={closed} alt="" className={cx("absolute bottom-0 transition-opacity duration-150", pos, cover ? "opacity-100" : "opacity-0")} />
    </div>
  );
}

function licenseState(l: License): string | null {
  if (l.status === "suspended") return "정지됨";
  if (l.status === "revoked") return "취소됨";
  if (l.expires_at && l.expires_at * 1000 <= Date.now()) return "기간 끝남";
  return null;
}

export function LicenseModal() {
  const { account, setAccount, authDone, authCancel } = useApp();
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // 이 계정에 이미 있는 라이선스. 다른 PC에서 쓰던 것도 키 없이 고를 수 있다
  const [owned, setOwned] = useState<License[]>([]);
  const [confirm, setConfirm] = useState<string | null>(null);
  const load = () =>
    api
      .licenses()
      .then(setOwned)
      .catch(() => setOwned([]));
  useEffect(() => {
    void load();
  }, []);

  const act = async (f: () => Promise<Account>) => {
    setBusy(true);
    setError(null);
    try {
      const a = await f();
      setAccount(a);
      if (a.licensed) authDone();
    } catch (e) {
      setError(errText(e));
      // 자리가 찼으면 어느 PC가 쓰고 있는지 바로 보이게
      void load();
    } finally {
      setBusy(false);
    }
  };
  const release = async (id: string) => {
    setConfirm(null);
    setBusy(true);
    try {
      setAccount(await api.release(id));
      await load();
      setError(null);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const format = (k: string) =>
    k
      .toUpperCase()
      .replace(/[^A-Z0-9]/g, "")
      .slice(0, 16)
      .match(/.{1,4}/g)
      ?.join("-") ?? "";

  return (
    <Backdrop>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void act(() => api.activate(key));
        }}
        className="animate-pop-in relative w-[480px] rounded-xl bg-raised p-6 shadow-pop"
      >
        <IconButton label="닫기" type="button" onClick={authCancel} className="absolute top-3 right-3">
          <X size={16} />
        </IconButton>
        <h2 className="text-lg font-semibold text-fg">라이선스 등록</h2>
        <p className="mt-1 text-desc">
          {account.email}로 로그인했어요.{" "}
          <button
            type="button"
            className="text-link hover:underline"
            onClick={async () => {
              setAccount(await api.signOut());
              useApp.setState({ auth: "login" });
            }}
          >
            다른 계정
          </button>
        </p>

        {owned.length > 0 && (
          <>
            <div className="mt-6 text-sm font-medium text-fg">이 계정의 라이선스</div>
            <div className="mt-2 max-h-[232px] divide-y divide-edge-soft overflow-y-auto rounded-lg bg-well shadow-low">
              {owned.map((l) => {
                const state = licenseState(l);
                const full = l.activations.length >= l.seats;
                return (
                  <div key={l.id} className="px-3 py-2.5">
                    <div className="flex h-7 items-center gap-3">
                      <span className="min-w-0 flex-1 truncate text-fg-2">
                        {planLabel(l.plan)} <span className="num text-fg-3">{l.key_hint.slice(-4)}</span>
                      </span>
                      <span className="text-sm text-fg-3">{state ?? `${seatText(l)}${l.expires_at ? ` · ${day(l.expires_at)}까지` : ""}`}</span>
                      {!state && !full && (
                        <Button type="button" size="sm" variant="primary" disabled={busy} onClick={() => act(() => api.activateOwned(l.id))}>
                          이 PC에 등록
                        </Button>
                      )}
                    </div>
                    {!state && full &&
                      l.activations.map((x) => (
                        <div key={x.id} className="flex h-8 items-center gap-3 pl-3 text-sm">
                          <span className="min-w-0 flex-1 truncate text-fg-3">
                            {x.machine_name || "이름 없는 PC"} · 마지막 확인 {day(x.last_seen_at)}
                          </span>
                          {confirm === x.id ? (
                            <Button type="button" size="sm" variant="danger" disabled={busy} onClick={() => release(x.id)}>
                              해제할까요?
                            </Button>
                          ) : (
                            <Button type="button" size="sm" disabled={busy} onClick={() => setConfirm(x.id)}>
                              해제
                            </Button>
                          )}
                        </div>
                      ))}
                  </div>
                );
              })}
            </div>
            {owned.some((l) => !licenseState(l) && l.activations.length >= l.seats) && (
              <p className="mt-2 text-sm break-keep text-desc">자리가 다 찼어요. 더 안 쓰는 PC를 해제하면 이 PC에 등록할 수 있어요.</p>
            )}
          </>
        )}

        <label className="mt-6 block text-sm font-medium text-fg">{owned.length > 0 ? "새 라이선스 키" : "라이선스 키"}</label>
        <Input
          autoFocus
          value={key}
          onChange={(e) => setKey(format(e.target.value))}
          placeholder="XXXX-XXXX-XXXX-XXXX"
          className="num mt-2 h-9 w-full tracking-wider"
        />
        {error && <p className="mt-2 text-sm break-keep text-err">{error}</p>}
        <p className="mt-3 text-sm break-keep text-desc">구매 메일로 받은 키를 입력해요. 등록한 키는 이 계정에 남아서, 다른 PC에서는 키 없이 고를 수 있어요.</p>
        <div className="mt-6 flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={authCancel}>
            나중에
          </Button>
          <Button type="submit" variant="primary" disabled={busy || key.length < 19}>
            등록
          </Button>
        </div>
      </form>
    </Backdrop>
  );
}
