// 화면 공통 포맷

export function ago(secs: number): string {
  const d = Math.max(0, Date.now() / 1000 - secs);
  if (d < 60) return "방금";
  if (d < 3600) return `${Math.floor(d / 60)}분 전`;
  if (d < 86400) return `${Math.floor(d / 3600)}시간 전`;
  if (d < 86400 * 30) return `${Math.floor(d / 86400)}일 전`;
  return new Date(secs * 1000).toLocaleDateString("ko-KR");
}

export function hz(v: number | undefined): string {
  return v && v >= 0.5 ? `${Math.round(v)} Hz` : "—";
}

// HH:MM:SS:FF at fps
export function timecode(seconds: number, fps: number): string {
  const f = Math.max(1, Math.round(fps));
  const total = Math.floor(Math.max(0, seconds) * f);
  const s = Math.floor(total / f);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(Math.floor(s / 3600))}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}:${p(total % f)}`;
}

// 00:01:23.45
export function duration(ms: number): string {
  const s = Math.max(0, ms / 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(Math.floor(s / 3600))}:${p(Math.floor(s / 60) % 60)}:${(s % 60).toFixed(2).padStart(5, "0")}`;
}

// 긴 경로는 앞뒤만: C:\Users\...\recordings
export function shortPath(p: string, max = 48): string {
  if (p.length <= max) return p;
  const head = Math.floor(max / 3);
  return `${p.slice(0, head)}…${p.slice(p.length - (max - head - 1))}`;
}

export function bytes(b: number): string {
  if (b < 1024) return `${b} B`;
  if (b < 1048576) return `${(b / 1024).toFixed(1)} KB`;
  return `${(b / 1048576).toFixed(1)} MB`;
}

// 로컬 시간 HH:MM:SS
export function clock(secs: number): string {
  const d = new Date(secs * 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

// 기대 레이트 대비 95% 이상 기본, 80~95% 노랑, 그 아래 빨강
export function rateClass(v: number, expected = 0): string {
  if (!v || v < 0.5) return "text-fg-4";
  if (!expected || v >= expected * 0.95) return "text-fg-2";
  if (v >= expected * 0.8) return "text-warn";
  return "text-err";
}
