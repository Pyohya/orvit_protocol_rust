// 허브. 로그인 없이도 보이고, 씬을 만들거나 열 때 로그인과 라이선스를 먼저 묻는다 (store.requireLicense)

import { useEffect, useMemo, useRef, useState } from "react";
import { SidebarVersion } from "../components/update";
import { ChevronDown, Copy, FolderOpen, Layers, LogIn, MoreHorizontal, Pencil, Plus, Search, Trash2, UserRound } from "lucide-react";
import { api } from "../lib/api";
import { errText, useApp } from "../lib/store";
import type { SceneSummary } from "../lib/types";
import { Bubble, MASCOT, TitleBar } from "../components/chrome";
import { Button, cx, Empty, IconButton, Input, Modal } from "../components/ui";
import { ago } from "../lib/format";

type Dialog = { kind: "new" } | { kind: "rename"; name: string } | { kind: "delete"; name: string } | null;

export function Hub() {
  const { account, scenes, lastScene, refreshScenes, requireLicense, openScene, info } = useApp();
  const [tab, setTab] = useState<"scenes" | "account">("scenes");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [dialog, setDialog] = useState<Dialog>(null);

  useEffect(() => {
    if (!selected && scenes.length) setSelected(lastScene ?? scenes[0].name);
  }, [scenes, lastScene, selected]);

  const list = useMemo(() => {
    const q = query.trim().toLowerCase();
    return scenes.filter((s) => !q || s.name.toLowerCase().includes(q) || s.actors.some((a) => a.toLowerCase().includes(q)));
  }, [scenes, query]);

  const open = (name: string) => requireLicense(() => openScene(name));
  const create = () => requireLicense(() => setDialog({ kind: "new" }));

  return (
    <div className="flex h-full flex-col">
      <TitleBar right={<AccountButton onAccount={() => setTab("account")} />} />
      <div className="flex min-h-0 flex-1">
        <nav className="flex w-[228px] shrink-0 flex-col gap-px px-3 pt-1 pb-3">
          <NavItem icon={<Layers size={16} />} label="씬" count={scenes.length} active={tab === "scenes"} onClick={() => setTab("scenes")} />
          <NavItem icon={<UserRound size={16} />} label="계정" active={tab === "account"} onClick={() => setTab("account")} />
          <div className="mt-auto">
            <SidebarVersion version={info?.version} />
          </div>
        </nav>
        <main className="relative mr-2 mb-2 flex min-w-0 flex-1 flex-col overflow-hidden rounded-xl border border-line bg-panel shadow-low">
          {tab === "scenes" ? (
            <>
              <div className="flex h-11 shrink-0 items-center gap-3 border-b border-line px-6">
                <h1 className="font-medium text-fg-2">씬</h1>
                <span className="num text-sm text-fg-3">{scenes.length}</span>
                <div className="flex-1" />
                <div className="relative">
                  <Search size={15} className="absolute top-1/2 left-2.5 -translate-y-1/2 text-fg-4" />
                  <Input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="씬이나 액터 검색" className="h-7 w-60 pl-8" />
                </div>
                <Button size="sm" variant="primary" icon={<Plus size={15} />} onClick={create}>
                  새 씬
                </Button>
              </div>
              <div className="min-h-0 flex-1 overflow-y-auto">
                <Greeting name={account.email?.split("@")[0]} count={scenes.length} last={lastScene} onOpenLast={() => lastScene && open(lastScene)} />
                {scenes.length === 0 ? (
                  <Empty art={<img src={MASCOT.rightOpen} alt="" className="mb-2 h-28" />} title="아직 씬이 없어요 (・ω・)">
                    씬은 액터, 입력 연결, 출력 포트를 묶은 작업 단위예요. 하나 만들면 바로 열려요.
                    <div className="mt-4">
                      <Button variant="primary" icon={<Plus size={16} />} onClick={create}>
                        첫 씬 만들기
                      </Button>
                    </div>
                  </Empty>
                ) : list.length === 0 ? (
                  <Empty title="검색에 맞는 씬이 없어요" />
                ) : (
                  <div className="pb-40">
                    <div className="flex h-9 items-center gap-4 border-y border-line px-6 text-xs font-medium text-fg-4">
                      <span className="flex-1 pl-10">이름</span>
                      <span className="w-36">포트</span>
                      <span className="w-24 text-right">수정</span>
                      <span className="w-[104px]" />
                    </div>
                    {list.map((s) => (
                      <SceneRow
                        key={s.name}
                        scene={s}
                        last={s.name === lastScene}
                        selected={s.name === selected}
                        onSelect={() => setSelected(s.name)}
                        onOpen={() => open(s.name)}
                        onRename={() => setDialog({ kind: "rename", name: s.name })}
                        onDuplicate={() => requireLicense(async () => {
                          await api.duplicateScene(s.name);
                          refreshScenes();
                        })}
                        onDelete={() => setDialog({ kind: "delete", name: s.name })}
                        onReveal={() => info && api.openPath(info.scenes_dir)}
                      />
                    ))}
                  </div>
                )}
              </div>
              {scenes.length > 0 && <Mascots />}
            </>
          ) : (
            <AccountTab />
          )}
        </main>
      </div>
      <SceneDialog dialog={dialog} onClose={() => setDialog(null)} />
    </div>
  );
}

function NavItem({ icon, label, count, active, onClick }: { icon: React.ReactNode; label: string; count?: number; active: boolean; onClick: () => void }) {
  return (
    <button
      onClick={onClick}
      className={cx(
        "flex h-7 items-center gap-2 rounded-lg pr-[9px] pl-2 text-left font-medium transition-colors duration-100",
        active ? "bg-selected text-fg" : "text-muted hover:bg-hover hover:text-fg-2",
      )}
    >
      <span className={active ? "text-fg" : "text-muted"}>{icon}</span>
      <span className="flex-1">{label}</span>
      {count !== undefined && count > 0 && <span className="num text-sm font-normal text-fg-4">{count}</span>}
    </button>
  );
}

// 목록 위 인사말
function Greeting({ name, count, last, onOpenLast }: { name?: string; count: number; last: string | null; onOpenLast: () => void }) {
  return (
    <div className="flex items-end gap-4 px-6 pt-8 pb-6">
      <div className="min-w-0 flex-1">
        <div className="text-2xl font-semibold text-fg">{name ? `어서 와요, ${name} 님` : "Orvit에 온 걸 환영해요"}</div>
        <div className="mt-1 text-desc">
          {count > 0 ? `씬 ${count}개가 준비돼 있어요.` : "첫 씬을 만들면 바로 시작할 수 있어요."}
          {!name && " 씬을 열거나 만들 때 로그인해요."}
        </div>
      </div>
      {last && (
        <Button variant="secondary" onClick={onOpenLast}>
          최근 씬 열기 <span className="text-desc">{last}</span>
        </Button>
      )}
    </div>
  );
}

// 패널 아래에 걸친 캐릭터 둘
function Mascots() {
  return (
    <div className="pointer-events-none absolute right-6 bottom-0 h-[132px] w-[300px]">
      <img src={MASCOT.leftOpen} alt="" className="absolute right-[150px] -bottom-5 h-[120px] -rotate-3" />
      <img src={MASCOT.rightOpen} alt="" className="absolute right-0 -bottom-3 h-[128px] rotate-2" />
      <Bubble className="absolute -top-3 right-[118px]">오늘도 잘 부탁해요 ✦</Bubble>
    </div>
  );
}

function SceneRow(p: {
  scene: SceneSummary;
  last: boolean;
  selected: boolean;
  onSelect(): void;
  onOpen(): void;
  onRename(): void;
  onDuplicate(): void;
  onDelete(): void;
  onReveal(): void;
}) {
  const s = p.scene;
  const [menu, setMenu] = useState(false);
  const ports = s.ports.length ? (s.ports.length > 1 ? `${Math.min(...s.ports)} – ${Math.max(...s.ports)}` : String(s.ports[0])) : "—";
  return (
    <div
      onClick={p.onSelect}
      onDoubleClick={p.onOpen}
      className={cx(
        "group relative flex h-14 cursor-default items-center gap-4 border-b border-line px-6 transition-colors duration-100",
        p.selected ? "bg-selected" : "hover:bg-hover",
      )}
    >
      <div className="flex size-6 shrink-0 items-center justify-center rounded-md bg-fill text-xs font-semibold text-fg-2 shadow-control">{s.name.slice(0, 1).toUpperCase()}</div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="truncate font-medium text-fg">{s.name}</span>
          {p.last && <span className="rounded-full bg-raised px-2 text-xs font-medium text-fg-3 shadow-card">최근</span>}
        </div>
        <div className="truncate text-sm text-fg-3">{s.error ? <span className="text-err">읽을 수 없음: {s.error}</span> : s.actors.length ? s.actors.join(", ") : "액터 없음"}</div>
      </div>
      <div className="num w-36 text-fg-3">{ports}</div>
      <div className="w-24 text-right text-sm text-fg-3">{s.modified ? ago(s.modified) : ""}</div>
      <div className="flex w-[104px] items-center justify-end gap-1">
        <Button size="sm" variant="secondary" className="opacity-0 group-hover:opacity-100 data-[sel=true]:opacity-100" data-sel={p.selected} onClick={p.onOpen}>
          열기
        </Button>
        <div className="relative">
          <IconButton label="더 보기" onClick={(e) => (e.stopPropagation(), setMenu(!menu))}>
            <MoreHorizontal size={16} />
          </IconButton>
          {menu && (
            <Menu onClose={() => setMenu(false)}>
              <MenuItem icon={<Pencil size={15} />} onClick={p.onRename}>
                이름 변경
              </MenuItem>
              <MenuItem icon={<Copy size={15} />} onClick={p.onDuplicate}>
                복제
              </MenuItem>
              <MenuItem icon={<FolderOpen size={15} />} onClick={p.onReveal}>
                폴더에서 보기
              </MenuItem>
              <div className="my-1 h-px bg-line" />
              <MenuItem icon={<Trash2 size={15} />} danger onClick={p.onDelete}>
                삭제
              </MenuItem>
            </Menu>
          )}
        </div>
      </div>
    </div>
  );
}

export function Menu({ children, onClose, align = "right" }: { children: React.ReactNode; onClose(): void; align?: "left" | "right" }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const h = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && onClose();
    setTimeout(() => window.addEventListener("mousedown", h));
    return () => window.removeEventListener("mousedown", h);
  }, [onClose]);
  return (
    <div ref={ref} onClick={(e) => e.stopPropagation()} className={cx("animate-pop-in absolute top-9 z-40 min-w-[200px] rounded-xl bg-menu p-1 shadow-menu", align === "right" ? "right-0" : "left-0")}>
      {children}
    </div>
  );
}

export function MenuItem({ icon, danger, onClick, children }: { icon?: React.ReactNode; danger?: boolean; onClick(): void; children: React.ReactNode }) {
  return (
    <button onClick={onClick} className={cx("flex h-8 w-full items-center gap-2.5 rounded-lg px-2 text-left", danger ? "text-err hover:bg-menu-hi" : "text-item hover:bg-menu-hi")}>
      <span className={danger ? "" : "text-hint"}>{icon}</span>
      {children}
    </button>
  );
}

function AccountButton({ onAccount }: { onAccount(): void }) {
  const { account, setAccount } = useApp();
  const [menu, setMenu] = useState(false);
  if (!account.email)
    return (
      <Button size="sm" variant="secondary" icon={<LogIn size={14} />} className="mr-1" onClick={() => useApp.setState({ auth: "login", pending: null })}>
        로그인
      </Button>
    );
  return (
    <div className="relative">
      <button onClick={() => setMenu(!menu)} className="mr-1 flex h-7 items-center gap-2 rounded-full pr-2.5 pl-1 font-medium text-fg-2 hover:bg-hover hover:text-fg">
        <span className="flex size-5 items-center justify-center rounded-full bg-brand text-[11px] font-semibold text-white">{account.email[0].toUpperCase()}</span>
        {account.email}
        <ChevronDown size={14} className="text-fg-3" />
      </button>
      {menu && (
        <Menu onClose={() => setMenu(false)}>
          <MenuItem icon={<UserRound size={15} />} onClick={() => (setMenu(false), onAccount())}>
            계정과 라이선스
          </MenuItem>
          <MenuItem icon={<LogIn size={15} />} onClick={async () => (setMenu(false), setAccount(await api.signOut()))}>
            로그아웃
          </MenuItem>
        </Menu>
      )}
    </div>
  );
}

function AccountTab() {
  const { account, setAccount } = useApp();
  const date = (s: number) => (s ? new Date(s * 1000).toLocaleString("ko-KR") : "—");
  const mask = (k: string) => k.split("-").map((p, i, a) => (i === 0 || i === a.length - 1 ? p : "****")).join("-");
  return (
    <div className="mx-auto w-full max-w-[640px] overflow-y-auto px-8 py-12">
      <h1 className="text-2xl font-semibold text-fg">계정</h1>
      <p className="mt-1 text-desc">로그인과 이 PC의 라이선스예요.</p>
      {!account.email ? (
        <div className="mt-8 rounded-card bg-card p-5 shadow-card">
          <p className="text-fg-2">로그인하지 않았어요. 씬을 만들거나 열려면 로그인과 라이선스 등록이 필요해요.</p>
          <Button className="mt-4" variant="primary" onClick={() => useApp.setState({ auth: "login", pending: null })}>
            로그인
          </Button>
        </div>
      ) : (
        <div className="mt-8 divide-y divide-edge-soft rounded-card bg-card px-4 shadow-card">
          <Row label="이메일" value={account.email} />
          <Row label="로그인한 날짜" value={date(account.signed_in_at)} />
          <Row label="라이선스" value={account.license?.edition ?? "등록 안 됨"} />
          {account.license && <Row label="키" value={mask(account.license.key)} mono />}
          {account.license && <Row label="등록한 날짜" value={date(account.license.activated_at)} />}
          <div className="flex gap-2 py-4">
            {account.license ? (
              <Button onClick={async () => setAccount(await api.deactivate())}>이 PC에서 라이선스 해제</Button>
            ) : (
              <Button variant="primary" onClick={() => useApp.setState({ auth: "license", pending: null })}>
                라이선스 등록
              </Button>
            )}
            <Button variant="danger" onClick={async () => setAccount(await api.signOut())}>
              로그아웃
            </Button>
          </div>
        </div>
      )}
      <p className="mt-4 text-sm text-desc">지금은 개발용 임시 계정과 라이선스예요. 판매 전에 라이선스 서버 확인으로 바꿔야 해요.</p>
    </div>
  );
}

function Row({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex h-12 items-center justify-between">
      <span className="font-medium text-fg">{label}</span>
      <span className={cx("text-fg-2", mono && "num tracking-wider")}>{value}</span>
    </div>
  );
}

function SceneDialog({ dialog, onClose }: { dialog: Dialog; onClose(): void }) {
  const { refreshScenes, openScene, toast } = useApp();
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setName(dialog?.kind === "rename" ? dialog.name : "");
    setError(null);
  }, [dialog]);
  if (!dialog) return null;
  const run = async () => {
    try {
      if (dialog.kind === "new") {
        const n = await api.createScene(name);
        onClose();
        await refreshScenes();
        await openScene(n);
      } else if (dialog.kind === "rename") {
        await api.renameScene(dialog.name, name);
        onClose();
        await refreshScenes();
      } else {
        await api.deleteScene(dialog.name);
        onClose();
        await refreshScenes();
        toast(`'${dialog.name}' 씬을 삭제했어요`);
      }
    } catch (e) {
      setError(errText(e));
    }
  };
  const title = dialog.kind === "new" ? "새 씬" : dialog.kind === "rename" ? "씬 이름 변경" : "씬 삭제";
  return (
    <Modal open onClose={onClose} width={420}>
      <form
        className="p-6"
        onSubmit={(e) => {
          e.preventDefault();
          run();
        }}
      >
        <h2 className="text-lg font-semibold text-fg">{title}</h2>
        {dialog.kind === "delete" ? (
          <p className="mt-2 text-desc">'{dialog.name}' 씬을 삭제해요. 녹화한 테이크는 지우지 않아요. 되돌릴 수 없어요.</p>
        ) : (
          <>
            <p className="mt-1 text-desc">액터, 입력 연결, 출력 포트를 이 이름으로 저장해요.</p>
            <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="예: 라이브 방송" className="mt-5 h-9 w-full" />
          </>
        )}
        {error && <p className="mt-2 text-sm text-err">{error}</p>}
        <div className="mt-6 flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={onClose}>
            취소
          </Button>
          {dialog.kind === "delete" ? (
            <Button type="submit" variant="danger">
              삭제
            </Button>
          ) : (
            <Button type="submit" variant="primary">
              {dialog.kind === "new" ? "만들고 열기" : "이름 변경"}
            </Button>
          )}
        </div>
      </form>
    </Modal>
  );
}
