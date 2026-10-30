// 소품 페이지. /VMC/Ext/Tra/Pos로 보낸다

import { useState } from "react";
import { Plus, Trash2, X } from "lucide-react";
import { PageHeader } from "../screens/Workspace";
import { useApp } from "../lib/store";
import { BACKEND_LABEL, type Backend, type Settings, type Telemetry } from "../lib/types";
import { hz, rateClass } from "../lib/format";
import { Button, Card, cx, Field, type Health, IconButton, NumberInput, Segmented, Select, StatusDot, Switch } from "../components/ui";
import { MascotPeek } from "../components/chrome";
import { Fold, StackField, TextField } from "./devices-controls";

type Prop = Settings["props"]["props"][number];
type Source = NonNullable<Prop["source"]>;

interface Tracker {
  src: Source;
  label: string;
}

const PROP_BACKENDS: Backend[] = ["chingmu", "optitrack"];
const MAX_OUTPUTS = 5;

function trackers(t: Telemetry | null): Tracker[] {
  return PROP_BACKENDS.flatMap((b) =>
    (t?.discovered.find((d) => d.kind === "props" && d.backend === b)?.items ?? []).map((d) => ({
      src: { backend: b, id: d.id },
      label: `${BACKEND_LABEL[b]} ${d.name} #${d.id}`,
    })),
  );
}

const same = (a: Source | null, b: Source | null) => !!a && !!b && a.backend === b.backend && a.id === b.id;
const srcKey = (s: Source | null) => (s ? `${s.backend}:${s.id}` : "none");

function sourceLabel(src: Source | null, list: Tracker[]): string {
  if (!src) return "없음";
  return list.find((t) => same(t.src, src))?.label ?? `${BACKEND_LABEL[src.backend]} #${src.id} (지금 안 보임)`;
}

const signed = (v: number) => `${v < 0 ? "−" : "+"}${Math.abs(v).toFixed(2)}`;

const COLS = "grid-cols-[14px_minmax(0,1fr)_minmax(0,1.3fr)_176px_56px_72px]";

export default function Props() {
  const { settings, tel, editSettings } = useApp();
  const [selected, setSelected] = useState<number | null>(null);
  if (!settings) return <PageHeader title="소품" />;

  const props = settings.props.props;
  const list = trackers(tel);
  const current = props.find((p) => p.id === selected) ?? props[0] ?? null;
  const tracked = props.filter((p) => tel?.props.some((t) => t.name === p.name && t.tracked)).length;
  const free = list.filter((t) => !props.some((p) => same(p.source, t.src)));

  const add = (src: Source | null) => {
    const id = props.reduce((m, p) => Math.max(m, p.id + 1), 1);
    editSettings((s) => void s.props.props.push({ id, name: `Prop${id}`, source: src, enabled: true }));
    setSelected(id);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="소품" sub={props.length ? `${props.length}개 · 추적 중 ${tracked}개` : undefined}>
        <label className="mr-2 flex cursor-pointer items-center gap-2 text-sm text-fg-3" title="끄면 소품을 하나도 보내지 않아요">
          모두 보내기
          <Switch checked={settings.props.enabled} onChange={(v) => editSettings((s) => void (s.props.enabled = v))} label="소품 모두 보내기" />
        </label>
        <Button variant={props.length ? "primary" : "secondary"} icon={<Plus size={16} />} onClick={() => add(null)}>
          소품 추가
        </Button>
      </PageHeader>
      <div className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1 space-y-8 overflow-y-auto px-3 pt-4 pb-10">
          {!settings.props.enabled && props.length > 0 && (
            <div className="mx-3 flex items-center gap-2.5 rounded-card bg-card shadow-card px-4 py-2.5 text-sm text-fg-2">
              <StatusDot health="waiting" />
              소품 보내기가 꺼져 있어요. 위의 ‘모두 보내기’를 켜야 수신 앱으로 나가요.
            </div>
          )}
          {props.length === 0 ? (
            <div className="px-3">
              <NoProps onAdd={() => add(null)} />
            </div>
          ) : (
            <PropTable props={props} list={list} settings={settings} tel={tel} current={current?.id ?? null} onSelect={setSelected} />
          )}
          <section>
            <div className="flex h-8 items-center gap-2 px-3">
              <h3 className="text-sm font-medium text-muted">감지된 트래커</h3>
              <div className="flex-1" />
              <span className="num text-sm text-fg-3">
                {list.length}개 · 소품에 안 쓰인 것 {free.length}개
              </span>
            </div>
            {list.length === 0 ? (
              <p className="px-3 py-2 text-sm text-fg-3">아직 없어요. ChingMu 트래커나 OptiTrack 리지드바디가 보이면 여기에 나타나요.</p>
            ) : free.length === 0 ? (
              <p className="px-3 py-2 text-sm text-fg-3">보이는 트래커는 모두 소품에 쓰이고 있어요.</p>
            ) : (
              <div className="space-y-0.5">
                {free.map((t) => (
                  <div key={srcKey(t.src)} className="flex h-11 items-center gap-3 rounded-lg px-3 hover:bg-hover">
                    <span className="min-w-0 flex-1 truncate text-fg">{t.label}</span>
                    <Button size="sm" icon={<Plus size={14} />} onClick={() => add(t.src)}>
                      소품으로 추가
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
        <aside className="w-[420px] shrink-0 overflow-y-auto border-l border-line">
          <div className="px-6 pt-2 pb-10">
            {current && <PropInspector key={current.id} prop={current} list={list} onDeleted={() => setSelected(null)} />}
            <Outputs settings={settings} />
          </div>
        </aside>
      </div>
    </div>
  );
}

function NoProps({ onAdd }: { onAdd: () => void }) {
  return (
    <Card className="relative flex min-h-[200px] items-center overflow-hidden px-8 py-8">
      <div className="max-w-[360px] space-y-2">
        <div className="text-base font-medium text-fg-3">아직 소품이 없어요 (・ω・)</div>
        <p className="text-sm break-keep text-desc">검, 카메라, 마이크 같은 물체에 트래커를 달면 캐릭터와 함께 보낼 수 있어요.</p>
        <div className="pt-3">
          <Button variant="primary" icon={<Plus size={16} />} onClick={onAdd}>
            첫 소품 추가
          </Button>
        </div>
      </div>
      <div className="absolute right-10 -bottom-1">
        <MascotPeek side="right" size={124} />
      </div>
    </Card>
  );
}

function PropTable({
  props,
  list,
  settings,
  tel,
  current,
  onSelect,
}: {
  props: Prop[];
  list: Tracker[];
  settings: Settings;
  tel: Telemetry | null;
  current: number | null;
  onSelect: (id: number) => void;
}) {
  return (
    <section>
      <div className={cx("grid h-8 items-center gap-x-4 px-3 text-xs text-fg-4", COLS)}>
        <span />
        <span>이름</span>
        <span>소스</span>
        <span>위치 x y z (m)</span>
        <span className="text-right">레이트</span>
        <span>상태</span>
      </div>
      <div className="space-y-0.5">
        {props.map((p) => {
          const t = tel?.props.find((x) => x.name === p.name);
          const on = settings.props.enabled && p.enabled;
          const h: Health = !on ? "off" : t?.tracked ? "live" : "waiting";
          const active = p.id === current;
          return (
            <button
              key={p.id}
              onClick={() => onSelect(p.id)}
              className={cx(
                "relative grid h-12 w-full items-center gap-x-4 rounded-lg px-3 text-left transition-colors",
                COLS,
                active ? "bg-selected" : "hover:bg-hover",
              )}
            >
              <StatusDot health={h} />
              <span className={cx("truncate font-medium", on ? "text-fg" : "text-fg-3")}>{p.name}</span>
              <span className={cx("truncate text-sm", p.source ? "text-fg-2" : "text-fg-4")}>{sourceLabel(p.source, list)}</span>
              {t?.tracked ? (
                <>
                  <span className="num text-sm text-fg-2">{t.pos.map(signed).join("  ")}</span>
                  <span className={cx("num text-right text-sm", rateClass(t.hz))}>{hz(t.hz)}</span>
                </>
              ) : (
                <>
                  <span className="text-fg-4">—</span>
                  <span className="text-right text-fg-4">—</span>
                </>
              )}
              <span className={cx("text-sm", h === "waiting" ? "text-warn" : h === "live" ? "text-fg-2" : "text-fg-4")}>
                {h === "off" ? "꺼짐" : h === "live" ? "추적 중" : "신호 없음"}
              </span>
            </button>
          );
        })}
      </div>
    </section>
  );
}

function PropInspector({ prop, list, onDeleted }: { prop: Prop; list: Tracker[]; onDeleted: () => void }) {
  const editSettings = useApp((s) => s.editSettings);
  const edit = (f: (p: Prop) => void) =>
    editSettings((s) => {
      const p = s.props.props.find((x) => x.id === prop.id);
      if (p) f(p);
    });
  const manual: Source = prop.source ?? { backend: "chingmu", id: 0 };
  const options: [string, string][] = [["none", "없음"], ...list.map((t): [string, string] => [srcKey(t.src), t.label])];
  if (prop.source && !list.some((t) => same(t.src, prop.source))) options.push([srcKey(prop.source), sourceLabel(prop.source, list)]);
  return (
    <div className="pb-4">
      <div className="pb-4">
        <h2 className="truncate text-lg font-semibold">{prop.name || "이름 없음"}</h2>
        <div className="text-sm text-fg-3">소품 #{prop.id}</div>
      </div>
      <Fold id="prop_main" title="소품">
        <StackField label="이름" help="수신 앱에서는 트래커 시리얼로 보여요">
          <TextField value={prop.name} placeholder="Prop1" className="w-full" onChange={(v) => edit((p) => void (p.name = v))} />
        </StackField>
        <Field label="보내기">
          <Switch checked={prop.enabled} onChange={(v) => edit((p) => void (p.enabled = v))} label="이 소품 보내기" />
        </Field>
        <StackField label="소스" help="감지된 트래커 중에서 골라요">
          <Select
            value={srcKey(prop.source)}
            options={options}
            className="w-full"
            onChange={(k) =>
              edit((p) => {
                if (k === "none") p.source = null;
                else {
                  const t = list.find((x) => srcKey(x.src) === k);
                  if (t) p.source = { ...t.src };
                }
              })
            }
          />
        </StackField>
        <StackField label="직접 지정" help="아직 안 보이는 트래커는 번호로 지정해요">
          <div className="flex items-center gap-2">
            <Segmented
              size="sm"
              value={manual.backend}
              options={PROP_BACKENDS.map((b): [Backend, string] => [b, BACKEND_LABEL[b]])}
              onChange={(b) => edit((p) => void (p.source = { backend: b, id: manual.id }))}
            />
            <span className="pl-1 text-sm text-fg-3">#</span>
            <NumberInput value={manual.id} min={0} max={9999} className="w-16!" onChange={(v) => edit((p) => void (p.source = { backend: manual.backend, id: Math.round(v) }))} />
          </div>
        </StackField>
        <div className="pt-3">
          <Button
            variant="danger"
            size="sm"
            icon={<Trash2 size={14} />}
            onClick={() => {
              editSettings((s) => void (s.props.props = s.props.props.filter((x) => x.id !== prop.id)));
              onDeleted();
            }}
          >
            소품 삭제
          </Button>
        </div>
      </Fold>
    </div>
  );
}

function Outputs({ settings }: { settings: Settings }) {
  const editSettings = useApp((s) => s.editSettings);
  const outs = settings.props.outputs;
  const host = settings.output.target_host;
  return (
    <Fold id="prop_out" title="소품 출력 대상" right={<span className="num text-sm text-fg-3">{outs.length}</span>}>
      <p className="pb-3 text-sm break-keep text-desc">
        모든 소품을 이 주소로 보내요. 호스트를 비우면 기본 대상 <span className="num text-fg-2">{host}</span>(으)로 보내요.
      </p>
      <div className="space-y-2">
        {outs.map((o, i) => (
          <div key={i} className="flex items-center gap-2">
            <TextField
              value={o.host ?? ""}
              placeholder={host}
              className="num min-w-0 flex-1"
              onChange={(v) =>
                editSettings((s) => {
                  const t = s.props.outputs[i];
                  if (v) t.host = v;
                  else delete t.host;
                })
              }
            />
            <span className="text-fg-4">:</span>
            <NumberInput value={o.port} min={1} max={65535} onChange={(v) => editSettings((s) => void (s.props.outputs[i].port = Math.round(v)))} />
            {i === 0 ? (
              <span className="flex w-8 justify-center text-xs text-fg-3" title="첫 번째가 기본 출력이에요">
                기본
              </span>
            ) : (
              <IconButton label="이 출력 삭제" onClick={() => editSettings((s) => void s.props.outputs.splice(i, 1))}>
                <X size={15} />
              </IconButton>
            )}
          </div>
        ))}
      </div>
      {outs.length < MAX_OUTPUTS && (
        <Button
          size="sm"
          icon={<Plus size={14} />}
          className="mt-3"
          onClick={() =>
            editSettings((s) => {
              const ports = s.props.outputs.map((o) => o.port);
              s.props.outputs.push({ port: ports.length ? Math.min(65535, Math.max(...ports) + 1) : 39539 });
            })
          }
        >
          출력 추가
        </Button>
      )}
    </Fold>
  );
}
