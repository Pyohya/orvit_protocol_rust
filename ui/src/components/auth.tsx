// 로그인, 라이선스 등록 모달. 아직 검증 없이 뭘 넣어도 통과 (crates/orvit-app/src/account.rs)

import { useState } from "react";
import { Eye, EyeOff, X } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import { Bubble, MASCOT } from "./chrome";
import { Button, cx, IconButton, Input } from "./ui";
import logo from "../assets/logo-mark.png";

function Backdrop({ children }: { children: React.ReactNode }) {
  return <div className="animate-fade-in fixed inset-x-0 top-11 bottom-0 z-50 flex items-center justify-center bg-black/60">{children}</div>;
}

// bilibili 로그인 화면 참고. 비밀번호 칸에 포커스가 있으면 캐릭터가 눈을 가린다
export function LoginModal() {
  const { setAccount, authDone, authCancel } = useApp();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [pwFocus, setPwFocus] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    setBusy(true);
    try {
      setAccount(await api.signIn(email, password));
      authDone();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };
  const line = error ? "어라, 다시 해 볼까요?" : pwFocus ? "안 봐요, 안 봐!" : "어서 와요!";

  return (
    <Backdrop>
      <div className="animate-pop-in relative h-[540px] w-[800px] overflow-hidden rounded-xl bg-raised shadow-pop">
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
          <form
            className="flex flex-1 flex-col px-11 pt-11"
            onSubmit={(e) => {
              e.preventDefault();
              submit();
            }}
          >
            <h2 className="text-lg font-semibold text-fg">로그인</h2>
            <p className="mt-1 text-desc">씬을 만들고 열려면 로그인해요.</p>
            <div className="mt-6 overflow-hidden rounded-lg border border-line-strong bg-well shadow-low transition-colors focus-within:border-[#5e69d1]">
              <label className="flex h-12 items-center gap-4 px-4">
                <span className="w-14 shrink-0 text-fg-3">이메일</span>
                <input
                  autoFocus
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  placeholder="이메일을 입력하세요"
                  className="min-w-0 flex-1 bg-transparent text-fg-2 outline-none placeholder:text-fg-4"
                />
              </label>
              <div className="h-px bg-line" />
              <label className="flex h-12 items-center gap-4 px-4">
                <span className="w-14 shrink-0 text-fg-3">비밀번호</span>
                <input
                  type={show ? "text" : "password"}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  onFocus={() => setPwFocus(true)}
                  onBlur={() => setPwFocus(false)}
                  placeholder="비밀번호를 입력하세요"
                  className="min-w-0 flex-1 bg-transparent text-fg-2 outline-none placeholder:text-fg-4"
                />
                <button type="button" onClick={() => setShow(!show)} className="text-fg-3 hover:text-fg-2" title={show ? "비밀번호 가리기" : "비밀번호 보기"}>
                  {show ? <Eye size={16} /> : <EyeOff size={16} />}
                </button>
              </label>
            </div>
            <div className="mt-5 grid grid-cols-2 gap-3">
              <Button type="button" size="lg" variant="secondary" onClick={submit} disabled={busy}>
                회원가입
              </Button>
              <Button type="submit" size="lg" variant="primary" disabled={busy}>
                로그인
              </Button>
            </div>
            {error && <p className="mt-3 text-sm text-err">{error}</p>}
            <p className="mt-5 text-xs leading-relaxed text-desc">
              개발용 임시 로그인이에요. 서버 확인 없이 통과하고, 비워 두고 눌러도 돼요. 로그인하면 이용약관과 개인정보 처리방침에 동의하는 것으로 봐요.
            </p>
          </form>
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

export function LicenseModal() {
  const { account, setAccount, authDone, authCancel } = useApp();
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const submit = async () => {
    try {
      setAccount(await api.activate(key));
      authDone();
    } catch (e) {
      setError(errText(e));
    }
  };
  const format = (k: string) =>
    k
      .toUpperCase()
      .replace(/[^A-Z0-9]/g, "")
      .match(/.{1,4}/g)
      ?.join("-") ?? "";
  return (
    <Backdrop>
      <form
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
        className="animate-pop-in relative w-[440px] rounded-xl bg-raised p-6 shadow-pop"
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
        <label className="mt-6 block text-sm font-medium text-fg">라이선스 키</label>
        <Input
          autoFocus
          value={key}
          onChange={(e) => setKey(format(e.target.value))}
          placeholder="XXXX-XXXX-XXXX-XXXX"
          className="num mt-2 h-9 w-full tracking-wider"
        />
        {error && <p className="mt-2 text-sm text-err">{error}</p>}
        <p className="mt-3 text-sm break-keep text-desc">구매 메일로 받은 키를 입력해요. 지금은 개발용이라 키 없이 눌러도 임시 라이선스로 등록돼요.</p>
        <div className="mt-6 flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={authCancel}>
            나중에
          </Button>
          <Button type="submit" variant="primary">
            등록
          </Button>
        </div>
      </form>
    </Backdrop>
  );
}
