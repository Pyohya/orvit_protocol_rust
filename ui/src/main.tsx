import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "./index.css";
import App from "./App";

// 새로고침하면 화면 상태(보던 페이지, 재생 위치)가 날아간다. 방송 중에 F5를 잘못 눌러도 안 넘어가게
if (import.meta.env.PROD) {
  window.addEventListener("keydown", (e) => {
    if (e.key === "F5" || (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "r")) e.preventDefault();
  });
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
