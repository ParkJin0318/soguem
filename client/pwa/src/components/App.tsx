import { CloudOff, PanelLeft, PanelLeftOpen } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTopic } from "../../../core/data/hooks.ts";
import { useLocaleSync } from "../../../core/ui/locale.ts";
import { t } from "../../../../shared/i18n.ts";
import { useComposerInjectionsForLiveSessions } from "../../../core/session/use-session.ts";
import { SESSIONS_LIVE_TOPIC, type LiveSessionsState } from "../../../../shared/protocol/sessions.ts";
import {
  navigate, routeHref, useConnection, useFollowFocusedSession, useKeyboardWithoutPan, useMedia, useRoute, useVisualViewportHeight,
} from "../hooks.ts";
import { storageKey } from "../storage.ts";
import { Chat } from "./Chat.tsx";
import { Icon } from "./icons.tsx";
import { NewSession } from "./NewSession.tsx";
import { ShellLeading } from "./PageHeader.tsx";
import { Settings } from "./Settings.tsx";
import { Sidebar } from "./Sidebar.tsx";
import { ToastHost } from "./Toast.tsx";
import { Welcome } from "./Welcome.tsx";

const SIDEBAR_HIDDEN = storageKey("sidebarHidden");

function readHidden(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_HIDDEN) === "1";
  } catch {
    return false;
  }
}

function writeHidden(hidden: boolean): void {
  try {
    if (hidden) localStorage.setItem(SIDEBAR_HIDDEN, "1");
    else localStorage.removeItem(SIDEBAR_HIDDEN);
  } catch {
  }
}

export function App() {
  useLocaleSync();
  useVisualViewportHeight();
  useKeyboardWithoutPan();
  const route = useRoute();
  const wide = useMedia("(min-width: 900px)");
  const connection = useConnection();
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const sessions = live?.sessions;
  const [hidden, setHidden] = useState(readHidden);
  const lastShown = useRef<boolean | undefined>(undefined);
  const slide = useRef("");
  const waiting = sessions?.filter((session) => session.pendingCount > 0).length ?? 0;
  useComposerInjectionsForLiveSessions();
  useFollowFocusedSession(route);

  useEffect(() => {
    const badge = navigator as Navigator & { setAppBadge?: (count: number) => Promise<void>; clearAppBadge?: () => Promise<void> };
    if (waiting > 0) void badge.setAppBadge?.(waiting).catch(() => undefined);
    else void badge.clearAppBadge?.().catch(() => undefined);
  }, [waiting]);

  useEffect(() => {
    const prefix = waiting > 0 ? `(${waiting}) ` : "";
    const place = route.name === "session" ? sessions?.find((session) => session.id === route.sessionId)?.title
      : route.name === "new" ? t("New session") : route.name === "settings" ? t("Settings") : undefined;
    document.title = `${prefix}${place !== undefined ? `${place} · ` : ""}soguem`;
  }, [route, sessions, waiting]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.altKey && event.code === "KeyN") {
        event.preventDefault();
        navigate({ name: "new" });
        return;
      }
      if (!event.metaKey || (event.key !== "[" && event.key !== "]")) return;
      const ids = (sessions ?? []).map((session) => session.id);
      if (ids.length === 0) return;
      event.preventDefault();
      const current = route.name === "session" ? ids.indexOf(route.sessionId) : -1;
      const next = event.key === "]" ? Math.min(ids.length - 1, current + 1) : Math.max(0, current - 1);
      navigate({ name: "session", sessionId: ids[next]! });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [sessions, route]);

  const setSidebarHidden = (value: boolean) => {
    writeHidden(value);
    setHidden(value);
  };

  const main = route.name === "session" ? <Chat key={route.sessionId} sessionId={route.sessionId} card={route.card} />
    : route.name === "settings" ? <Settings key="settings" />
    : <NewSession key="new" />;

  const leading = !wide ? (
    <a className="icon-btn page-lead" href={routeHref({ name: "list" })} aria-label={t({ message: "Sessions", context: "pwa" })}><Icon icon={PanelLeft} /></a>
  ) : hidden ? (
    <button type="button" className="icon-btn page-lead" onClick={() => setSidebarHidden(false)} aria-label={t("Show sidebar")}><Icon icon={PanelLeftOpen} /></button>
  ) : null;

  const current = route.name === "new" || (wide && route.name === "list") ? "new" : route.name === "settings" ? "settings" : undefined;
  const sidebar = (
    <Sidebar
      {...(route.name === "session" ? { selectedId: route.sessionId } : {})}
      {...(wide ? { current, onHide: () => setSidebarHidden(true) } : {})}
    />
  );
  const showSidebar = wide ? !hidden : route.name === "list";
  if (lastShown.current !== undefined && lastShown.current !== showSidebar) slide.current = wide ? "" : showSidebar ? "slide-from-start" : "slide-from-end";
  lastShown.current = showSidebar;

  return (
    <div className={`app ${wide ? "wide" : "narrow"} ${showSidebar ? "on-sidebar" : ""}`}>
      <div className="top-edge" aria-hidden="true" />
      <div className="conn-region" role="status">
        {connection !== "connected" ? (
          <div className={`conn-banner chrome ${connection}`}>
            {connection === "unreachable" ? <Icon icon={CloudOff} /> : <span className="spinner" aria-hidden="true" />}
            <span>
              {connection === "connecting" ? t("Connecting to the Mac…")
                : connection === "reconnecting" ? t("Reconnecting…")
                : t("Can't reach the Mac. Make sure the Mac is awake and Tailscale is on.")}
            </span>
          </div>
        ) : null}
      </div>
      <div className="shell">
        {showSidebar ? (
          <aside className={`sidebar chrome ${slide.current === "slide-from-start" ? slide.current : ""}`} aria-label={t({ message: "Sessions", context: "pwa" })}>{sidebar}</aside>
        ) : null}
        {wide || !showSidebar ? (
          <main className={`main ${slide.current === "slide-from-end" ? slide.current : ""}`}>
            <ShellLeading value={leading}>{main}</ShellLeading>
          </main>
        ) : null}
      </div>
      <ToastHost />
      <Welcome />
    </div>
  );
}
