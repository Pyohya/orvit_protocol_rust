// Take export: BVH, FBX (bones only or on a character FBX) and Unity .anim for the face.

import { useRef, useState } from "react";
import { create } from "zustand";
import { ChevronDown, Download } from "lucide-react";
import { errText, useApp } from "../lib/store";
import { api, type ExportDone } from "../lib/api";
import { shortPath } from "../lib/format";
import { Button, Input, Modal } from "../components/ui";
import { Popover, PopItem } from "./actors-parts";

const toast = (text: string, kind?: "info" | "ok" | "error") => useApp.getState().toast(text, kind);

// The .anim dialog's take and the last mesh path typed this session.
const useExport = create<{ animFor: string | null; meshPath: string }>(() => ({ animFor: null, meshPath: "" }));

function report(res: ({ Ok: ExportDone } | { Err: string })[], to: string) {
  if (res.length === 0) toast("내보낼 트랙이 없어요", "error");
  for (const r of res) {
    if ("Ok" in r) {
      toast(`${to} 저장했어요: ${shortPath(r.Ok.path, 56)}`, "ok");
      if (r.Ok.notes.length) toast(r.Ok.notes.join(" · "), "info");
    } else toast(r.Err, "error");
  }
}

async function exportBvh(path: string) {
  try {
    const res = await api.exportBvh(path);
    if (res.length === 0) toast("내보낼 트랙이 없어요", "error");
    for (const r of res) {
      if ("Ok" in r) toast(`BVH로 저장했어요: ${shortPath(r.Ok, 56)}`, "ok");
      else toast(r.Err, "error");
    }
  } catch (e) {
    toast(`BVH로 내보내지 못했어요: ${errText(e)}`, "error");
  }
}

async function exportFbx(path: string, onCharacter: boolean) {
  let character: string | null = null;
  if (onCharacter) {
    character = await api.pickFile("캐릭터 FBX", ["fbx"]).catch(() => null);
    if (!character) return;
    toast("캐릭터 FBX에 모션을 적용하는 중이에요", "info");
  }
  try {
    report(await api.exportFbx(path, character), "FBX로");
  } catch (e) {
    toast(`FBX로 내보내지 못했어요: ${errText(e)}`, "error");
  }
}

async function exportAnim(path: string, meshPath: string) {
  try {
    report(await api.exportAnim(path, meshPath), "Unity .anim으로");
  } catch (e) {
    toast(`Unity .anim으로 내보내지 못했어요: ${errText(e)}`, "error");
  }
}

/// Export choices as menu items; `done` closes the surrounding menu first.
export function ExportItems({ path, done }: { path: string; done(): void }) {
  const hint = (t: string) => <span className="text-sm text-hint">{t}</span>;
  return (
    <>
      <PopItem icon={<Download size={14} />} right={hint("본")} onClick={() => (done(), exportBvh(path))}>
        BVH
      </PopItem>
      <PopItem icon={<Download size={14} />} right={hint("본")} onClick={() => (done(), exportFbx(path, false))}>
        FBX
      </PopItem>
      <PopItem icon={<Download size={14} />} right={hint("몸·얼굴")} onClick={() => (done(), exportFbx(path, true))}>
        FBX 캐릭터에 적용
      </PopItem>
      <PopItem icon={<Download size={14} />} right={hint("얼굴")} onClick={() => (done(), useExport.setState({ animFor: path }))}>
        Unity .anim
      </PopItem>
    </>
  );
}

export function ExportButton({ path }: { path: string }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  return (
    <div ref={ref} className="relative">
      <Button icon={<Download size={15} />} onClick={() => setOpen(!open)}>
        내보내기
        <ChevronDown size={14} className="-mr-1 text-fg-3" />
      </Button>
      {open && (
        <Popover anchor={ref} onClose={() => setOpen(false)} className="absolute top-full left-0 mt-1 w-56">
          <ExportItems path={path} done={() => setOpen(false)} />
        </Popover>
      )}
    </div>
  );
}

/// Asks for the Unity mesh path before writing the .anim. Mount once per page.
export function AnimDialog() {
  const animFor = useExport((s) => s.animFor);
  const [mesh, setMesh] = useState(() => useExport.getState().meshPath);
  const close = () => useExport.setState({ animFor: null });
  if (!animFor) return null;
  const run = () => {
    useExport.setState({ animFor: null, meshPath: mesh.trim() });
    exportAnim(animFor, mesh.trim());
  };
  return (
    <Modal open onClose={close} width={440}>
      <form
        className="p-6"
        onSubmit={(e) => {
          e.preventDefault();
          run();
        }}
      >
        <h2 className="text-lg font-semibold text-fg">Unity .anim으로 내보내기</h2>
        <p className="mt-2 text-sm break-keep text-desc">
          얼굴 표정을 녹화된 이름과 값 그대로 AnimationClip에 담아요. 몸 모션은 들어가지 않아요.
        </p>
        <label className="mt-5 block text-sm font-medium text-fg">얼굴 메시 경로</label>
        <Input
          autoFocus
          value={mesh}
          onChange={(e) => setMesh(e.target.value)}
          placeholder="예: Body/Face"
          className="mt-1.5 w-full"
        />
        <p className="mt-1.5 text-sm break-keep text-desc">Animator가 붙은 오브젝트 기준 경로예요. 비워 두면 그 오브젝트에 연결돼요.</p>
        <div className="mt-6 flex justify-end gap-2">
          <Button type="button" onClick={close}>
            취소
          </Button>
          <Button type="submit" variant="primary">
            내보내기
          </Button>
        </div>
      </form>
    </Modal>
  );
}
