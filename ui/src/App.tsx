import { useEffect } from "react";
import { useApp } from "./lib/store";
import { startLogPolling } from "./lib/logs";
import { Hub } from "./screens/Hub";
import { Workspace } from "./screens/Workspace";
import { LicenseModal, LoginModal } from "./components/auth";
import { Toasts } from "./components/chrome";

export default function App() {
  const { ready, screen, auth, init } = useApp();
  useEffect(() => {
    init();
    startLogPolling();
  }, [init]);
  if (!ready) return <div className="h-full bg-frame" />;
  return (
    <>
      {screen === "hub" ? <Hub /> : <Workspace />}
      {auth === "login" && <LoginModal />}
      {auth === "license" && <LicenseModal />}
      <Toasts />
    </>
  );
}
