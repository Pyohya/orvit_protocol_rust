// 개요 대시보드 (예전 Electron 개요 참고)

import { useState } from "react";
import { ArrowRight, Cpu, Plus, TriangleAlert } from "lucide-react";
import { PageHeader } from "../screens/Workspace";
import { useApp } from "../lib/store";
import { useLogs } from "../lib/logs";
import { summary } from "../lib/devices";
import type { Actor, Settings, Telemetry } from "../lib/types";
import { Button, Card, cx, type Health, IconButton, Section, StatusDot } from "../components/ui";
import { ActorList, DeviceTiles, OutputCard, PropList, RecordCard, SlotCard } from "./overview-cards";
import { bodyOrigin, hms, newActor, slotHealth, slotRate, slotSource } from "./overview-data";
import bodyImg from "../assets/insights/body.png";
import faceImg from "../assets/insights/face.png";
import handsImg from "../assets/insights/fingers.png";
// 액터가 없을 때 카드 오른쪽 아래의 캐릭터 (오르빗 아바타)
import peekImg from "../assets/actor/avatar-peek.webp";

export default function Overview() {
  const { scene, settings, tel, editScene, issues, focusActor } = useApp();
  const [selected, setSelected] = useState<number | null>(focusActor);
  if (!scene || !settings) return <PageHeader title="개요" />;

  const addActor = () => {
    const a = newActor(scene.actors);
    editScene((s) => void s.actors.push(a));
    useApp.setState({ focusActor: a.id, page: "actors" });
  };
  const empty = scene.actors.length === 0;
  const dev = summary(settings, tel);
  const actor = scene.actors.find((a) => a.id === selected) ?? scene.actors[0] ?? null;
  const problems = actor ? issues.filter((x) => x.actor === actor.id) : [];
  const editActor = () => actor && useApp.setState({ focusActor: actor.id, page: "actors" });

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title="개요" sub={empty ? undefined : `액터 ${scene.actors.length}명 · 입력 ${dev.live}/${dev.on} 수신 중`}>
        <Button variant="ghost" icon={<Cpu size={15} />} onClick={() => useApp.getState().setPage("devices")}>
          입력 장치
        </Button>
        <Button variant={empty ? "secondary" : "primary"} icon={<Plus size={16} />} onClick={addActor}>
          액터 추가
        </Button>
      </PageHeader>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="grid grid-cols-[232px_minmax(0,1fr)] gap-6 px-6 pt-6 pb-10">
          <aside className="space-y-6">
            <Section
              title={`액터 ${scene.actors.length}`}
              right={
                <IconButton label="액터 추가" onClick={addActor} className="size-6">
                  <Plus size={14} />
                </IconButton>
              }
            >
              <ActorList actors={scene.actors} selected={actor?.id ?? null} settings={settings} tel={tel} onSelect={setSelected} onAdd={addActor} />
            </Section>
            <Section title={`소품 ${settings.props.props.length}`}>
              <PropList settings={settings} tel={tel} />
            </Section>
          </aside>

          <div className="min-w-0 space-y-8">
            <Section
              title={actor ? `연결 상태 · ${actor.name || "이름 없음"}` : "연결 상태"}
              right={
                actor && (
                  <button className="flex items-center gap-1 text-sm text-fg-3 hover:text-fg-2" onClick={editActor}>
                    매핑 편집
                    <ArrowRight size={13} />
                  </button>
                )
              }
            >
              {actor ? <Slots actor={actor} settings={settings} tel={tel} /> : <NoActors onAdd={addActor} />}
              {problems.map((p, i) => (
                <div key={i} className="flex items-start gap-2 text-sm text-fg-2">
                  <TriangleAlert size={14} className="mt-0.5 shrink-0 text-warn" />
                  <span className="break-keep">{p.message}</span>
                </div>
              ))}
            </Section>

            <div className="grid grid-cols-2 gap-3">
              <OutputCard actor={actor} settings={settings} tel={tel} />
              <RecordCard tel={tel} />
            </div>

            <Section
              title="입력 장치"
              right={
                <div className="flex items-center gap-3 text-sm">
                  <span className="num text-fg-3">
                    {dev.on}개 켜짐 · {dev.live}개 수신 중
                  </span>
                  <button className="text-fg-3 hover:text-fg-2" onClick={() => useApp.getState().setPage("devices")}>
                    모두 보기
                  </button>
                </div>
              }
            >
              <DeviceTiles settings={settings} tel={tel} />
            </Section>

            <Recent />
          </div>
        </div>
      </div>
    </div>
  );
}

// 액터 하나의 바디, 얼굴, 손 카드
function Slots({ actor, settings, tel }: { actor: Actor; settings: Settings; tel: Telemetry | null }) {
  const left = slotSource(actor, "left", settings, tel);
  const right = slotSource(actor, "right", settings, tel);
  const hl = slotHealth(actor, "left", settings, tel);
  const hr = slotHealth(actor, "right", settings, tel);
  // 연결된 손 중 하나라도 조용하면 노랑
  const assigned = [left != null && hl, right != null && hr].filter(Boolean) as Health[];
  const hands: Health = !assigned.length ? "off" : assigned.includes("waiting") ? "waiting" : assigned.includes("live") ? "live" : "off";
  const handSource = left == null && right == null ? null : left === right ? left : `${left ?? "—"} / ${right ?? "—"}`;
  return (
    <div className="grid grid-cols-3 gap-3">
      <SlotCard
        title="바디"
        image={bodyImg}
        imageHeight={120}
        health={slotHealth(actor, "body", settings, tel)}
        source={slotSource(actor, "body", settings, tel)}
        detail={bodyOrigin(actor)}
        rows={[{ hist: `${actor.id}:body`, value: slotRate(actor, "body", tel) }]}
      />
      <SlotCard
        title="얼굴"
        image={faceImg}
        imageHeight={100}
        health={slotHealth(actor, "face", settings, tel)}
        source={slotSource(actor, "face", settings, tel)}
        rows={[{ hist: `${actor.id}:face`, value: slotRate(actor, "face", tel) }]}
      />
      <SlotCard
        title="손가락"
        image={handsImg}
        imageHeight={100}
        health={hands}
        source={handSource}
        rows={[
          { label: "왼손", hist: `${actor.id}:left`, value: slotRate(actor, "left", tel) },
          { label: "오른손", hist: `${actor.id}:right`, value: slotRate(actor, "right", tel) },
        ]}
      />
    </div>
  );
}

function NoActors({ onAdd }: { onAdd: () => void }) {
  return (
    <Card className="relative flex min-h-[220px] items-center overflow-hidden px-8 py-8">
      <div className="max-w-md space-y-2">
        <div className="text-base font-medium text-fg-3">아직 액터가 없어요 (・ω・)</div>
        <p className="text-sm break-keep text-desc">
          액터는 수신 앱 하나(포트)로 나가는 캐릭터 한 명이에요. 추가한 뒤 바디·얼굴·손 입력을 연결하면 여기에 상태가 보여요.
        </p>
        <div className="pt-3">
          <Button variant="primary" icon={<Plus size={16} />} onClick={onAdd}>
            첫 액터 추가
          </Button>
        </div>
      </div>
      <img src={peekImg} alt="" draggable={false} className="pointer-events-none absolute right-8 bottom-0 h-[168px] select-none" />
    </Card>
  );
}

function Recent() {
  const lines = useLogs((l) => l.lines);
  const recent = lines.filter((l) => l.level === "warn" || l.level === "error").slice(-6).reverse();
  return (
    <Section
      title="최근 경고·오류"
      right={
        <button className="text-sm text-fg-3 hover:text-fg-2" onClick={() => useApp.getState().setPage("logs")}>
          로그 보기
        </button>
      }
    >
      <Card className="overflow-hidden">
        {recent.length === 0 ? (
          <div className="flex h-11 items-center gap-3 px-4 text-sm text-fg-3">
            <StatusDot health="live" />
            이번 실행에서 경고나 오류가 없었어요.
          </div>
        ) : (
          recent.map((l) => {
            const err = l.level === "error";
            return (
              <div
                key={l.seq}
                title={l.message}
                className="grid h-10 grid-cols-[16px_72px_minmax(100px,160px)_minmax(0,1fr)] items-center gap-x-4 border-b border-line px-4 text-sm last:border-b-0"
              >
                <StatusDot health={err ? "error" : "stale"} />
                <span className="num text-fg-3">{hms(l.at)}</span>
                <span className="truncate text-fg-3">{l.target}</span>
                <span className={cx("truncate", err ? "text-err" : "text-fg-2")}>{l.message}</span>
              </div>
            );
          })
        )}
      </Card>
    </Section>
  );
}
