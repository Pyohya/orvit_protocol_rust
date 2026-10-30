// 다음 테이크 이름과 액터. 타이틀 바 녹화 버튼이 쓰고 녹화 페이지에서 바꾼다
// actors가 null이면 켜진 액터 전부

import { create } from "zustand";

interface Slate {
  name: string;
  actors: number[] | null;
  set(p: Partial<{ name: string; actors: number[] | null }>): void;
}

export const useSlate = create<Slate>((set) => ({
  name: "",
  actors: null,
  set: (p) => set(p),
}));
