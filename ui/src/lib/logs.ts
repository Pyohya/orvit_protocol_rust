// 1초마다 Rust 쪽 로그를 가져온다. 로그 페이지를 마지막으로 연 뒤 쌓인 경고/오류 수는 사이드바 배지용

import { create } from "zustand";
import { api } from "./api";
import type { LogLine } from "./types";

interface Logs {
  lines: LogLine[];
  seq: number;
  newWarn: number;
  newErr: number;
  markSeen(): void;
  clear(): Promise<void>;
}

const KEEP = 5000;

export const useLogs = create<Logs>((set) => ({
  lines: [],
  seq: 0,
  newWarn: 0,
  newErr: 0,
  markSeen: () => set({ newWarn: 0, newErr: 0 }),
  clear: async () => {
    await api.clearLogs();
    set({ lines: [], newWarn: 0, newErr: 0 });
  },
}));

let timer: ReturnType<typeof setInterval> | null = null;

export function startLogPolling() {
  if (timer) return;
  const poll = async () => {
    const { seq, lines, newWarn, newErr } = useLogs.getState();
    const fresh = await api.logsSince(seq).catch(() => []);
    if (!fresh.length) return;
    useLogs.setState({
      lines: [...lines, ...fresh].slice(-KEEP),
      seq: fresh[fresh.length - 1].seq,
      newWarn: newWarn + fresh.filter((l) => l.level === "warn").length,
      newErr: newErr + fresh.filter((l) => l.level === "error").length,
    });
  };
  poll();
  timer = setInterval(poll, 1000);
}
