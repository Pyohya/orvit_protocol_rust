// Every setting of each input, grouped the way the old devices.rs grouped them.

import { Plus, X } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import type { Backend, Discovered, FaceDevice, Settings, Telemetry } from "../lib/types";
import { hz, rateClass } from "../lib/format";
import { Button, Checkbox, cx, Field, IconButton, NumberInput, Segmented, Select, StatusDot, Switch } from "../components/ui";
import { Fold, FoundList, PathField, Range, StackField, TextField } from "./devices-controls";

export type Edit = (f: (s: Settings) => void) => void;
interface P {
  s: Settings;
  tel: Telemetry | null;
  edit: Edit;
}

const subjects = (t: Telemetry | null, b: Backend): Discovered[] =>
  t?.discovered.find((d) => d.kind === "subjects" && d.backend === b)?.items ?? [];
const trackers = (t: Telemetry | null, b: Backend): Discovered[] =>
  t?.discovered.find((d) => d.kind === "props" && d.backend === b)?.items ?? [];
const subjectRate = (t: Telemetry | null, b: Backend) => (id: number) =>
  t?.subject_hz.find((r) => r.backend === b && r.id === id)?.hz ?? 0;

const Port = ({ value, onChange }: { value: number; onChange: (v: number) => void }) => (
  <NumberInput value={value} onChange={(v) => onChange(Math.round(v))} min={1} max={65535} />
);

const Count = ({ n }: { n: number }) => <span className="num text-sm text-fg-3">{n}</span>;

/// "#1 L0.80 R1.00" pairs from the ChingMu status line → per-performer raw shares.
function goldWeights(detail: string): { id: string; left: number; right: number; snap: string }[] {
  const at = detail.indexOf("raw share");
  if (at < 0) return [];
  return [...detail.slice(at).matchAll(/#(\d+) L([\d.]+) R([\d.]+)(?: snap ([LR]+))?/g)].map((m) => ({
    id: m[1],
    left: Number(m[2]),
    right: Number(m[3]),
    snap: m[4] ?? "",
  }));
}

const SNAP_HANDS: Record<string, string> = { L: "왼손", R: "오른손", LR: "양손" };

/// The arm weights Goldilocks is applying right now: 0 = retarget, 1 = raw skeleton.
function LiveWeights({ detail }: { detail: string }) {
  const rows = goldWeights(detail);
  const bar = (v: number) => (
    <span className="flex items-center gap-2">
      <span className="relative h-1 w-20 overflow-hidden rounded-full bg-white/10">
        <span className="absolute inset-y-0 left-0 rounded-full bg-fg-3" style={{ width: `${Math.round(Math.min(1, Math.max(0, v)) * 100)}%` }} />
      </span>
      <span className="num w-9 text-right text-sm text-fg-2">{v.toFixed(2)}</span>
    </span>
  );
  return (
    <div className="space-y-2 py-2">
      <div className="font-medium text-fg">실시간 가중치</div>
      <div className="text-sm break-keep text-desc">원본 스켈레톤의 비율이에요. 0이면 리타겟, 1이면 원본 그대로예요.</div>
      {rows.length === 0 ? (
        <div className="text-sm text-fg-3">ChingMu에서 원본 스켈레톤이 들어오면 여기에 보여요.</div>
      ) : (
        rows.map((r) => (
          <div key={r.id} className="flex items-center gap-4 text-sm">
            <span className="num w-8 text-fg-3">#{r.id}</span>
            <span className="text-fg-3">왼팔</span>
            {bar(r.left)}
            <span className="text-fg-3">오른팔</span>
            {bar(r.right)}
            {r.snap && <span className="text-fg-3">{SNAP_HANDS[r.snap]} 스냅</span>}
          </div>
        ))
      )}
    </div>
  );
}

export function ChingMuSettings({ s, tel, edit }: P) {
  const c = s.chingmu;
  const g = c.goldilocks;
  const found = subjects(tel, "chingmu");
  return (
    <>
      <Fold id="cm_conn" title="연결">
        <Field label="서버 종류" help="CMAvatar는 리타겟된 아바타, CMTracker는 원본 스켈레톤을 보내요">
          <Segmented
            size="sm"
            value={c.server}
            options={[
              ["cm_avatar", "CMAvatar"],
              ["cm_tracker", "CMTracker"],
            ]}
            onChange={(v) => edit((x) => void (x.chingmu.server = v))}
          />
        </Field>
        <Field label="서버 IP" help="CMAvatar가 켜진 PC">
          <TextField value={c.server_ip} placeholder="127.0.0.1" className="num w-36" onChange={(v) => edit((x) => void (x.chingmu.server_ip = v))} />
        </Field>
        <Field label="리타겟 포트" help="기본 3884">
          <Port value={c.port} onChange={(v) => edit((x) => void (x.chingmu.port = v))} />
        </Field>
        <Field label="수신 주기" help="높일수록 지연이 줄고 CPU를 더 써요">
          <Range value={c.fps} min={30} max={400} step={1} digits={0} suffix=" fps" onChange={(v) => edit((x) => void (x.chingmu.fps = v))} />
        </Field>
        <StackField label="CMVrpn.dll" help="비우면 sdk\chingmu 등에서 자동으로 찾아요">
          <PathField
            value={c.dll_path}
            placeholder="자동 검색"
            pickLabel="DLL 파일 선택"
            pick={() => api.pickFile("DLL", ["dll"])}
            onChange={(v) => edit((x) => void (x.chingmu.dll_path = v))}
          />
        </StackField>
      </Fold>

      <Fold id="cm_found" title="감지된 퍼포머" right={<Count n={found.length} />}>
        <FoundList items={found} rate={subjectRate(tel, "chingmu")} empty="아직 없어요. CMAvatar에서 스트리밍을 켜면 여기에 나타나요." />
      </Fold>

      <Fold id="cm_xform" title="변환" open={false}>
        <Field label="본 길이 배율" help="자동이면 팔·다리 길이로 단위를 추정해요">
          <Checkbox checked={c.local_scale == null} onChange={(auto) => edit((x) => void (x.chingmu.local_scale = auto ? null : 1))}>
            자동
          </Checkbox>
          {c.local_scale != null && (
            <NumberInput value={c.local_scale} min={0.001} max={10000} step={0.1} onChange={(v) => edit((x) => void (x.chingmu.local_scale = v))} />
          )}
        </Field>
        <Field label="손가락 본" help="글러브 대신 리타겟의 손가락을 보내요">
          <Switch checked={c.fingers} onChange={(v) => edit((x) => void (x.chingmu.fingers = v))} label="손가락 본 보내기" />
        </Field>
      </Fold>

      <Fold
        id="cm_gold"
        title="팔 블렌딩 (Goldilocks)"
        open={false}
        right={<Switch checked={g.enabled} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.enabled = v))} label="팔 블렌딩 사용" />}
      >
        <p className="pb-2 text-sm break-keep text-desc">손이 몸이나 다른 사람에 가까우면 리타겟, 멀면 원본 스켈레톤의 팔 회전을 써요.</p>
        <div className={cx(!g.enabled && "pointer-events-none opacity-40")}>
          <Field label="모드">
            <Segmented
              size="sm"
              value={g.mode}
              options={[
                ["auto", "자동"],
                ["manual", "수동"],
              ]}
              onChange={(v) => edit((x) => void (x.chingmu.goldilocks.mode = v))}
            />
          </Field>
          {g.mode === "auto" ? (
            <>
              <Field label="적용">
                <Checkbox checked={g.auto_left_arm} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.auto_left_arm = v))}>
                  왼팔
                </Checkbox>
                <span className="w-2" />
                <Checkbox checked={g.auto_right_arm} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.auto_right_arm = v))}>
                  오른팔
                </Checkbox>
              </Field>
              <Field label="근거리" help="이 거리 안이면 리타겟 100%">
                <Range
                  value={g.near_cm}
                  min={0}
                  max={60}
                  step={0.5}
                  digits={1}
                  suffix=" cm"
                  onChange={(v) =>
                    edit((x) => {
                      const gg = x.chingmu.goldilocks;
                      gg.near_cm = v;
                      if (gg.far_cm <= v) gg.far_cm = v + 1;
                    })
                  }
                />
              </Field>
              <Field label="원거리" help="이 거리 밖이면 원본 100%">
                <Range
                  value={g.far_cm}
                  min={5}
                  max={120}
                  step={0.5}
                  digits={1}
                  suffix=" cm"
                  onChange={(v) =>
                    edit((x) => {
                      const gg = x.chingmu.goldilocks;
                      gg.far_cm = Math.max(v, gg.near_cm + 1);
                    })
                  }
                />
              </Field>
              <Field label="히스테리시스" help="경계에서 깜빡임을 막는 여유 거리">
                <Range value={g.hysteresis_cm} min={0} max={20} step={0.5} digits={1} suffix=" cm" onChange={(v) => edit((x) => void (x.chingmu.goldilocks.hysteresis_cm = v))} />
              </Field>
              <Field label="사람 간 접촉" help="다른 퍼포머와의 접촉도 감지해요">
                <Switch checked={g.cross_human} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.cross_human = v))} label="사람 간 접촉 감지" />
              </Field>
            </>
          ) : (
            <>
              <Field label="왼팔 원본 비율" help="0 = 리타겟, 1 = 원본">
                <Range value={g.manual_left} min={0} max={1} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.manual_left = v))} />
              </Field>
              <Field label="오른팔 원본 비율" help="0 = 리타겟, 1 = 원본">
                <Range value={g.manual_right} min={0} max={1} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.manual_right = v))} />
              </Field>
            </>
          )}
          <Field label="전환 속도">
            <Range value={g.smooth_speed} min={0.5} max={30} step={0.1} digits={1} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.smooth_speed = v))} />
          </Field>
          <Field label="손 스냅 (실험)" help="손이 몸이나 반대 손에 닿으면 출력 손을 원본 손 위치 쪽으로 옮겨요">
            <Switch checked={g.snap_enabled} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.snap_enabled = v))} label="손 스냅 사용" />
          </Field>
          {g.snap_enabled && (
            <div className="ml-1 border-l border-line pl-4">
              <Field label="붙는 거리" help="두 부위가 이보다 가까워지면 붙어요">
                <Range
                  value={g.snap_enter_cm}
                  min={1}
                  max={30}
                  step={0.5}
                  digits={1}
                  suffix=" cm"
                  onChange={(v) =>
                    edit((x) => {
                      const gg = x.chingmu.goldilocks;
                      gg.snap_enter_cm = v;
                      if (gg.snap_exit_cm < v) gg.snap_exit_cm = v;
                    })
                  }
                />
              </Field>
              <Field label="떨어지는 거리" help="이보다 멀어지면 놓아요">
                <Range
                  value={g.snap_exit_cm}
                  min={1}
                  max={40}
                  step={0.5}
                  digits={1}
                  suffix=" cm"
                  onChange={(v) =>
                    edit((x) => {
                      const gg = x.chingmu.goldilocks;
                      gg.snap_exit_cm = Math.max(v, gg.snap_enter_cm);
                    })
                  }
                />
              </Field>
              <Field label="강도" help="원본 손 쪽으로 옮기는 비율. 팔이 리타겟을 따를수록 세게 걸려요">
                <Range value={g.snap_strength} min={0} max={1} onChange={(v) => edit((x) => void (x.chingmu.goldilocks.snap_strength = v))} />
              </Field>
            </div>
          )}
          <Field label="스켈레톤 포트" help="원본 스켈레톤 스트림, 기본 3883">
            <Port value={c.skeleton_port} onChange={(v) => edit((x) => void (x.chingmu.skeleton_port = v))} />
          </Field>
          <LiveWeights detail={tel?.sources.chingmu?.detail ?? ""} />
        </div>
      </Fold>

      <Fold id="cm_adv" title="고급" open={false}>
        <Field label="퍼포머 검색 범위" help="Human 0번부터 이 번호까지 찾아요">
          <span className="text-sm text-fg-3">Human 0 –</span>
          <NumberInput value={c.discover_max_human} min={0} max={63} onChange={(v) => edit((x) => void (x.chingmu.discover_max_human = Math.round(v)))} className="w-16!" />
        </Field>
        <Field label="DLL 로그" help="trace_log.txt에 기록해요 (문제 조사용)">
          <Switch checked={c.dll_log} onChange={(v) => edit((x) => void (x.chingmu.dll_log = v))} label="DLL 로그 기록" />
        </Field>
      </Fold>

      <Fold id="cm_props" title="감지된 트래커 (소품용)" open={false} right={<Count n={trackers(tel, "chingmu").length} />}>
        <FoundList items={trackers(tel, "chingmu")} empty="아직 없어요." />
      </Fold>
    </>
  );
}

export function OptiTrackSettings({ s, tel, edit }: P) {
  const o = s.optitrack;
  const found = subjects(tel, "optitrack");
  return (
    <>
      <Fold id="ot_conn" title="연결">
        <Field label="Motive PC IP">
          <TextField value={o.server_ip} placeholder="127.0.0.1" className="num w-36" onChange={(v) => edit((x) => void (x.optitrack.server_ip = v))} />
        </Field>
        <Field label="이 PC IP" help="네트워크 카드가 여러 개일 때만 지정해요">
          <TextField value={o.local_ip} placeholder="자동" className="num w-36" onChange={(v) => edit((x) => void (x.optitrack.local_ip = v))} />
        </Field>
        <Field label="전송 방식" help="Motive의 Transmission Type과 맞춰 주세요">
          <Segmented
            size="sm"
            value={o.multicast ? "multi" : "uni"}
            options={[
              ["multi", "멀티캐스트"],
              ["uni", "유니캐스트"],
            ]}
            onChange={(v) => edit((x) => void (x.optitrack.multicast = v === "multi"))}
          />
        </Field>
        {o.multicast && (
          <Field label="멀티캐스트 주소">
            <TextField value={o.multicast_group} placeholder="239.255.42.99" className="num w-36" onChange={(v) => edit((x) => void (x.optitrack.multicast_group = v))} />
          </Field>
        )}
        <Field label="명령 포트" help="기본 1510">
          <Port value={o.command_port} onChange={(v) => edit((x) => void (x.optitrack.command_port = v))} />
        </Field>
        <Field label="데이터 포트" help="기본 1511">
          <Port value={o.data_port} onChange={(v) => edit((x) => void (x.optitrack.data_port = v))} />
        </Field>
        <Field label="손가락" help="스켈레톤의 손가락 본을 보내요">
          <Switch checked={o.fingers} onChange={(v) => edit((x) => void (x.optitrack.fingers = v))} label="손가락 보내기" />
        </Field>
      </Fold>
      <Fold id="ot_found" title="감지된 스켈레톤" right={<Count n={found.length} />}>
        <FoundList items={found} rate={subjectRate(tel, "optitrack")} empty="아직 없어요. Motive에서 스켈레톤을 만들고 스트리밍하면 나타나요." />
      </Fold>
      <Fold id="ot_props" title="감지된 리지드바디 (소품용)" open={false} right={<Count n={trackers(tel, "optitrack").length} />}>
        <FoundList items={trackers(tel, "optitrack")} empty="아직 없어요." />
      </Fold>
    </>
  );
}

export function ViconSettings({ s, tel, edit }: P) {
  const v = s.vicon;
  const found = subjects(tel, "vicon");
  return (
    <>
      <Fold id="vc_conn" title="연결">
        <Field label="서버 IP" help="Shogun 또는 Tracker가 켜진 PC">
          <TextField value={v.server_ip} placeholder="127.0.0.1" className="num w-36" onChange={(x0) => edit((x) => void (x.vicon.server_ip = x0))} />
        </Field>
        <Field label="포트" help="기본 801">
          <Port value={v.port} onChange={(p) => edit((x) => void (x.vicon.port = p))} />
        </Field>
        <Field label="스트림 모드" help="Pull + PreFetch가 지연과 안정성의 균형이 가장 좋아요">
          <Select
            value={v.stream_mode}
            options={[
              ["client_pull_pre_fetch", "Pull + PreFetch"],
              ["client_pull", "Pull"],
              ["server_push", "Server Push"],
            ]}
            onChange={(m) => edit((x) => void (x.vicon.stream_mode = m))}
            className="w-40"
          />
        </Field>
        <StackField label="서브젝트 필터" help="쉼표로 구분해요. 비우면 전부 받아요">
          <TextField value={v.subject_filter} placeholder="전체" className="w-full" onChange={(f) => edit((x) => void (x.vicon.subject_filter = f))} />
        </StackField>
        <StackField label="SDK 폴더" help="비우면 sdk\vicon 등에서 자동으로 찾아요">
          <PathField value={v.dll_dir} placeholder="자동 검색" pickLabel="폴더 선택" pick={() => api.pickFolder()} onChange={(d) => edit((x) => void (x.vicon.dll_dir = d))} />
        </StackField>
        <Field label="손가락" help="손가락 세그먼트를 보내요">
          <Switch checked={v.fingers} onChange={(f) => edit((x) => void (x.vicon.fingers = f))} label="손가락 보내기" />
        </Field>
      </Fold>
      <Fold id="vc_found" title="감지된 서브젝트" right={<Count n={found.length} />}>
        <FoundList items={found} rate={subjectRate(tel, "vicon")} empty="아직 없어요. Shogun에서 서브젝트를 활성화하면 나타나요." />
      </Fold>
    </>
  );
}

const FACE_APPS: [FaceDevice["app"], string][] = [
  ["facemotion3d", "FaceMotion3D"],
  ["ifacialmocap", "iFacialMocap"],
  ["passive", "수신만"],
];

export function FaceSettings({ s, tel, edit }: P) {
  const f = s.face;
  const p = f.processing;
  const incoming = tel?.discovered.find((d) => d.kind === "face")?.items ?? [];
  const dev = (i: number, fn: (d: FaceDevice) => void) => edit((x) => fn(x.face.devices[i]));
  return (
    <>
      <Fold id="fc_conn" title="수신">
        <Field label="수신 포트" help="기본 49983">
          <Port value={f.listen_port} onChange={(v) => edit((x) => void (x.face.listen_port = v))} />
        </Field>
      </Fold>

      <Fold id="fc_dev" title="기기" right={<Count n={f.devices.length} />}>
        {f.devices.length === 0 ? (
          <p className="pb-3 text-sm text-fg-3">등록된 기기가 없어요. IP를 비워 두면 처음 들어오는 iPhone에 연결돼요.</p>
        ) : (
          <div className="mb-3 overflow-hidden rounded-lg border border-line">
            {f.devices.map((d, i) => (
              <div key={i} className="space-y-2 border-b border-line p-3 last:border-b-0">
                <div className="flex items-center gap-2">
                  <Checkbox checked={d.enabled} onChange={(v) => dev(i, (x) => void (x.enabled = v))} />
                  <TextField value={d.alias} placeholder="이름" className="min-w-0 flex-1" onChange={(v) => dev(i, (x) => void (x.alias = v))} />
                  <span className="text-sm text-fg-3">#</span>
                  <NumberInput value={d.id} min={0} max={9999} onChange={(v) => dev(i, (x) => void (x.id = Math.round(v)))} className="w-16!" />
                  <IconButton label="기기 삭제" onClick={() => edit((x) => void x.face.devices.splice(i, 1))}>
                    <X size={15} />
                  </IconButton>
                </div>
                <div className="flex items-center gap-2 pl-6">
                  <TextField value={d.ip} placeholder="IP 자동" className="num min-w-0 flex-1" onChange={(v) => dev(i, (x) => void (x.ip = v))} />
                  <Select value={d.app} options={FACE_APPS} onChange={(v) => dev(i, (x) => void (x.app = v))} className="w-[150px]" />
                </div>
              </div>
            ))}
          </div>
        )}
        <Button
          size="sm"
          icon={<Plus size={14} />}
          onClick={() =>
            edit((x) => {
              const id = x.face.devices.reduce((m, d) => Math.max(m, d.id + 1), 1);
              x.face.devices.push({ id, ip: "", alias: `iPhone ${id}`, app: "facemotion3d", control_port: 49993, enabled: true });
            })
          }
        >
          기기 추가
        </Button>
      </Fold>

      <Fold id="fc_in" title="들어오는 기기" right={<Count n={incoming.length} />}>
        <FoundList items={incoming} rate={(id) => tel?.face_hz[String(id)] ?? 0} empty="아직 없어요." />
      </Fold>

      <Fold id="fc_proc" title="필터" open={false}>
        <Field label="스무딩" help="One Euro 필터. 높을수록 부드럽고 늦어요">
          <Range value={p.smoothing_factor} min={0} max={1} disabled={!p.smoothing} onChange={(v) => edit((x) => void (x.face.processing.smoothing_factor = v))} />
          <Switch checked={p.smoothing} onChange={(v) => edit((x) => void (x.face.processing.smoothing = v))} label="스무딩" />
        </Field>
        <Field label="급변 제한" help="프레임당 최대 변화량">
          <Range value={p.max_delta_per_frame} min={0.01} max={1} disabled={!p.spike_clamp} onChange={(v) => edit((x) => void (x.face.processing.max_delta_per_frame = v))} />
          <Switch checked={p.spike_clamp} onChange={(v) => edit((x) => void (x.face.processing.spike_clamp = v))} label="급변 제한" />
        </Field>
        {(
          [
            ["deadzone", "데드존"],
            ["mouth_deadzone", "입 데드존"],
            ["brow_deadzone", "눈썹 데드존"],
            ["eye_deadzone", "눈 데드존"],
          ] as const
        ).map(([key, label]) => (
          <Field key={key} label={label} help="이 값보다 작은 움직임은 0으로 봐요">
            <NumberInput value={p[key]} min={0} max={0.5} step={0.001} onChange={(v) => edit((x) => void (x.face.processing[key] = v))} />
          </Field>
        ))}
        <Field label="0~1로 자르기">
          <Switch checked={p.clamp01} onChange={(v) => edit((x) => void (x.face.processing.clamp01 = v))} label="0~1로 자르기" />
        </Field>
        <Field label="52개 모두 보내기" help="빠진 값은 서서히 0으로 보내요">
          <Switch checked={p.send_all} onChange={(v) => edit((x) => void (x.face.processing.send_all = v))} label="52개 모두 보내기" />
        </Field>
      </Fold>
    </>
  );
}

export function FingerSettings({ s, tel, edit }: P) {
  const f = s.fingers;
  const gloves = tel?.gloves ?? [];
  const [models, setModels] = useState<string[]>([]);
  useEffect(() => {
    api.listModels().then(setModels).catch(() => {});
  }, []);
  return (
    <>
      <Fold id="fg_conn" title="수신">
        <Field label="OSC 포트" help="기본 9400">
          <Port value={f.listen_port} onChange={(v) => edit((x) => void (x.fingers.listen_port = v))} />
        </Field>
        <StackField label="기본 리타겟 모델" help="액터에서 따로 고르지 않을 때 써요. models 폴더의 JSON">
          <TextField value={f.default_model} placeholder="기본" className="w-full" list="finger-models" onChange={(v) => edit((x) => void (x.fingers.default_model = v))} />
          <datalist id="finger-models">
            {models.map((m) => (
              <option key={m} value={m} />
            ))}
          </datalist>
        </StackField>
      </Fold>
      <Fold id="fg_found" title="감지된 글러브" right={<Count n={gloves.length} />}>
        {gloves.length === 0 ? (
          <p className="py-1 text-sm text-fg-3">아직 없어요. Hand Engine에서 OSC 출력을 켜면 나타나요.</p>
        ) : (
          <div className="overflow-hidden rounded-lg border border-line">
            <div className="grid h-8 grid-cols-[12px_32px_minmax(0,1fr)_44px_88px_52px] items-center gap-x-3 border-b border-line px-3 text-xs text-fg-4">
              <span />
              <span>#</span>
              <span>이름</span>
              <span>손</span>
              <span>배터리</span>
              <span className="text-right">레이트</span>
            </div>
            {gloves.map((g, i) => {
              const b = g.battery;
              const tone = b == null ? "" : b < 0.2 ? "err" : b < 0.4 ? "warn" : "ok";
              return (
                <div key={i} className="grid h-9 grid-cols-[12px_32px_minmax(0,1fr)_44px_88px_52px] items-center gap-x-3 border-b border-line px-3 text-sm last:border-b-0">
                  <StatusDot health={g.hz > 0.5 ? "live" : "stale"} />
                  <span className="num text-fg-3">{g.performer}</span>
                  <span className="truncate text-fg">{g.name || "이름 없음"}</span>
                  <span className="text-fg-2">{g.left ? "왼손" : "오른손"}</span>
                  {b == null ? (
                    <span className="text-fg-4">—</span>
                  ) : (
                    <span className="flex items-center gap-2">
                      <span className="h-1 w-9 overflow-hidden rounded-full bg-white/10">
                        <span
                          className={cx("block h-full rounded-full", tone === "err" ? "bg-err" : tone === "warn" ? "bg-warn" : "bg-fg-3")}
                          style={{ width: `${Math.round(Math.min(1, Math.max(0, b)) * 100)}%` }}
                        />
                      </span>
                      <span className={cx("num text-xs", tone === "err" ? "text-err" : tone === "warn" ? "text-warn" : "text-fg-2")}>{Math.round(b * 100)}%</span>
                    </span>
                  )}
                  <span className={cx("num text-right", rateClass(g.hz))}>{hz(g.hz)}</span>
                </div>
              );
            })}
          </div>
        )}
      </Fold>
    </>
  );
}

export function VmcInSettings({ s, tel, edit }: P) {
  const v = s.vmc_in;
  return (
    <Fold id="vi_ports" title="수신 포트" right={<Count n={v.listeners.length} />}>
      {v.listeners.length === 0 ? (
        <p className="pb-3 text-sm text-fg-3">수신 포트가 없어요.</p>
      ) : (
        <div className="mb-3 overflow-hidden rounded-lg border border-line">
          <div className="flex h-8 items-center gap-2 border-b border-line px-3 text-xs text-fg-4">
            <span className="w-[72px]">#</span>
            <span className="flex-1">이름</span>
            <span className="w-20">포트</span>
            <span className="w-12 text-right">레이트</span>
            <span className="w-8" />
          </div>
          {v.listeners.map((l, i) => {
            const r = tel?.subject_hz.find((x) => x.backend === "vmc_in" && x.id === l.id)?.hz ?? 0;
            return (
              <div key={i} className="flex h-12 items-center gap-2 border-b border-line px-3 last:border-b-0">
                <span className="text-sm text-fg-3">#</span>
                <NumberInput value={l.id} min={0} max={999} onChange={(n) => edit((x) => void (x.vmc_in.listeners[i].id = Math.round(n)))} className="w-14!" />
                <TextField value={l.name} placeholder="이름" className="min-w-0 flex-1" onChange={(n) => edit((x) => void (x.vmc_in.listeners[i].name = n))} />
                <Port value={l.port} onChange={(p) => edit((x) => void (x.vmc_in.listeners[i].port = p))} />
                <span className={cx("num w-12 text-right text-sm", rateClass(r))}>{hz(r)}</span>
                <IconButton label="수신 포트 삭제" onClick={() => edit((x) => void x.vmc_in.listeners.splice(i, 1))}>
                  <X size={15} />
                </IconButton>
              </div>
            );
          })}
        </div>
      )}
      <Button
        size="sm"
        icon={<Plus size={14} />}
        onClick={() =>
          edit((x) => {
            const ls = x.vmc_in.listeners;
            const id = ls.reduce((m, l) => Math.max(m, l.id + 1), 0);
            const port = ls.length ? Math.min(65535, Math.max(...ls.map((l) => l.port)) + 1) : 39540;
            ls.push({ id, name: `VMC In ${id}`, port });
          })
        }
      >
        수신 포트 추가
      </Button>
    </Fold>
  );
}
