// 업데이트 확인 상태. Rust 쪽이 6시간마다 확인하고 끝나면 update 이벤트를 보낸다.

import { create } from "zustand";
import { api, onUpdate } from "./api";
import type { UpdateStatus } from "./types";

export const useUpdate = create<{ status: UpdateStatus | null; checking: boolean }>(() => ({ status: null, checking: false }));

let started = false;

export function watchUpdates() {
  if (started) return;
  started = true;
  api.updateStatus().then((status) => useUpdate.setState({ status })).catch(() => {});
  void onUpdate((status) => useUpdate.setState({ status, checking: false }));
}

export async function checkNow(): Promise<UpdateStatus | null> {
  useUpdate.setState({ checking: true });
  try {
    const status = await api.updateCheck();
    useUpdate.setState({ status });
    return status;
  } finally {
    useUpdate.setState({ checking: false });
  }
}

export async function skipVersion(version: string | null) {
  useUpdate.setState({ status: await api.updateSkip(version) });
}

// 사이드바에 띄울지
export const hasUpdate = (s: UpdateStatus | null): s is UpdateStatus & { latest: NonNullable<UpdateStatus["latest"]> } =>
  !!s?.available && !s.skipped && !!s.latest;
