import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { isWidgetWindow, MeetingWidgetWindow } from "../feature/meetings/widget-window.tsx";
import { UIHostProvider, type UIHost } from "../core/data/host.tsx";
import type { ShellBridge } from "../../shared/shell/contract.ts";
import { App } from "./app.tsx";
import { watchWindowIdle } from "./window-idle.ts";
import { CoreClient, type CoreEndpoint } from "../core/data/client.ts";
import { navigate } from "../core/ui/nav.ts";
import { useThemeSync } from "../core/ui/theme-sync.ts";
import { useLocaleSync } from "../core/ui/locale.ts";

declare global {
  interface Window {
    soguemShell?: ShellBridge & {
      coreEndpoint(): Promise<CoreEndpoint>;
      onCoreUp(listener: (endpoint: CoreEndpoint) => void): void;
      onCoreDown(listener: (info: { code: number | null; restarting: boolean }) => void): void;
      notify(payload: { id: string; title: string; body: string; group?: string }): void;
      closeNotifications?(group: string): void;
      onNotificationClicked(listener: (id: string) => void): void;
      setDockBadge(text: string): void;
      openSection(hash: string): void;
      setThemeMode?(mode: "system" | "light" | "dark"): void;
      quitApp?(): void;
    };
  }
}

const client = new CoreClient();

async function endpoint(): Promise<CoreEndpoint | null> {
  if (window.soguemShell) return window.soguemShell.coreEndpoint();
  const query = new URLSearchParams(location.search);
  const port = Number(query.get("port"));
  const token = query.get("token");
  return port && token ? { port, token } : null;
}

watchWindowIdle();
void endpoint().then((value) => { if (value) client.connect(value); });
window.soguemShell?.onCoreUp((value) => client.connect(value));

const uiHost: UIHost = {
  client,
  showMeeting: (meetingID) => navigate("meetings", { meetingID }),
};

const setWidgetVisible = (visible: boolean): void => window.soguemShell?.setWidgetVisible(visible);
const openSection = (hash: string): void => window.soguemShell?.openSection(hash);

function ThemeSync() {
  useThemeSync();
  useLocaleSync();
  return null;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <UIHostProvider host={uiHost}>
      <ThemeSync />
      {isWidgetWindow() ? <MeetingWidgetWindow setVisible={setWidgetVisible} onNavigate={openSection} /> : <App />}
    </UIHostProvider>
  </StrictMode>,
);
