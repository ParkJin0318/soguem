import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { ArrowLeft, ArrowRight, ChevronDown, Crosshair, ExternalLink, Globe, Play, Plus, RotateCw, ShieldCheck, Smartphone, Square, X } from "lucide-react";
import { Banner, EmptyState, StatusDot, Toolbar } from "../../core/designsystem/ui/index.ts";
import { Button, cn, IconButton, Menu, TextField, useFresh, type MenuItem } from "../../core/designsystem/index.ts";
import { useCore, useCoreEvent, useTopic } from "../../core/data/hooks.ts";
import { closeSessionPanel, perSession, type SessionPanelSpec } from "../../core/session/panels.tsx";
import { composerState } from "../../core/session/composer-state.ts";
import { useSessionIntent } from "../../core/session/use-session.ts";
import { openExternal } from "../../core/ui/nav.ts";
import {
  BROWSER_STATUS_TOPIC, BROWSER_VIEWPORTS, EMPTY_BROWSER_SESSION, browserOpenTopic, browserSessionTopic, browserViewportLabel,
  type BrowserIntents, type BrowserSessionValue, type BrowserStatusValue, type BrowserTabView, type BrowserViewportID,
} from "../../../shared/protocol/browser.ts";
import { previewTopic, type PreviewState } from "../../../shared/session/preview.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { BrowserScreen } from "./screen.tsx";
import "./browser.css";

const PANEL_ID = "browser";

function useBrowserIntent(): <K extends keyof BrowserIntents>(name: K, args: BrowserIntents[K]["args"]) => Promise<BrowserIntents[K]["reply"]> {
  const client = useCore();
  return useCallback((name, args) => client.intent(name, args), [client]);
}

class ViewportChoice {
  private value: BrowserViewportID = "fit";
  private readonly listeners = new Set<() => void>();
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
  readonly get = (): BrowserViewportID => this.value;
  set(value: BrowserViewportID): void {
    this.value = value;
    for (const listener of this.listeners) listener();
  }
}
const viewportChoice = perSession(() => new ViewportChoice());

function tabTitle(tab: BrowserTabView): string {
  if (tab.title !== "") return tab.title;
  if (tab.url === "about:blank" || tab.url === "") return t("New tab");
  try {
    return new URL(tab.url).host || tab.url;
  } catch {
    return tab.url;
  }
}

function BrowserPanel(props: { sessionID: string; active: boolean }) {
  const { sessionID, active } = props;
  const intent = useBrowserIntent();
  const sessionIntent = useSessionIntent();
  const status = useTopic<BrowserStatusValue>(BROWSER_STATUS_TOPIC);
  const session = useTopic<BrowserSessionValue>(browserSessionTopic(sessionID)) ?? EMPTY_BROWSER_SESSION;
  const preview = useTopic<PreviewState>(previewTopic(sessionID));
  const choice = viewportChoice(sessionID);
  const viewport = useSyncExternalStore(choice.subscribe, choice.get);
  const [error, setError] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  const activeTab = session.tabs.find((tab) => tab.active) ?? session.tabs.at(-1);
  const freshTabs = useFresh(session.tabs.map((tab) => tab.id), session === EMPTY_BROWSER_SESSION ? "" : sessionID);
  const [address, setAddress] = useState(activeTab?.url ?? "");
  const [editing, setEditing] = useState(false);
  const fail = (failure: unknown) => setError(errorMessage(failure));
  const ready = status?.state === "ready";

  useEffect(() => {
    if (active) void intent("browser.refresh", {}).catch(() => undefined);
  }, [active, intent]);
  useEffect(() => {
    if (!editing) setAddress(activeTab?.url === "about:blank" ? "" : activeTab?.url ?? "");
  }, [activeTab?.url, editing]);
  const preset = BROWSER_VIEWPORTS.find((each) => each.id === viewport) ?? BROWSER_VIEWPORTS[0];
  const fixed = "width" in preset ? { width: preset.width, height: preset.height } : undefined;
  useEffect(() => {
    if (fixed === undefined || activeTab === undefined) return;
    void intent("browser.viewport", { id: sessionID, width: fixed.width, height: fixed.height, scale: Math.min(3, Math.max(1, window.devicePixelRatio || 1)) }).catch(fail);
  }, [fixed?.width, fixed?.height, activeTab?.id, sessionID, intent]);

  const navigate = () => {
    setEditing(false);
    if (address.trim() === "") return;
    setError(null);
    void intent("browser.navigate", { id: sessionID, url: address }).catch(fail);
  };
  const history = (action: "back" | "forward" | "reload") => void intent("browser.history", { id: sessionID, action }).catch(fail);
  const newTab = (url?: string) => void intent("browser.tab.new", { id: sessionID, ...(url !== undefined ? { url } : {}) }).catch(fail);

  const pick = () => {
    setPicking(true);
    setError(null);
    void intent("browser.pick", { id: sessionID }).then((picked) => {
      if (picked === null) return;
      const tag = `<launch-selected-element url="${picked.url}" selector="${picked.selector.replaceAll("\"", "&quot;")}">\n${picked.html}\n</launch-selected-element>`;
      composerState(sessionID).inject({ draft: tag, prepend: true });
    }, fail).finally(() => setPicking(false));
  };

  const servers = preview?.servers ?? [];
  const running = servers.filter((server) => server.status === "running" || server.status === "starting");
  const serverItems: MenuItem[] = [
    ...(preview?.configurations ?? []).map((name): MenuItem => {
      const server = servers.find((candidate) => candidate.name === name);
      const live = server?.status === "running" || server?.status === "starting";
      return {
        label: <>{live ? <Square size={12} /> : <Play size={12} />}{live ? t("Stop {name}", { name }) : t("Start {name}", { name })}</>,
        onSelect: () => {
          if (live) void sessionIntent("session.preview.stop", { id: sessionID, name }).catch(fail);
          else void sessionIntent("session.preview.start", { id: sessionID, name }).catch(fail);
        },
      };
    }),
    ...running.flatMap((server): MenuItem[] => (server.url === undefined ? [] : [{
      label: t("Open {name} · {url}", { name: server.name, url: server.url }), section: t("Running servers"), onSelect: () => newTab(server.url),
    }])),
  ];
  const serverLive = running.some((server) => server.status === "running");
  const failedServers = servers.filter((server) => server.status === "failed");

  const viewportItems: MenuItem[] = BROWSER_VIEWPORTS.map((each): MenuItem => ({
    label: browserViewportLabel(each.id), checked: each.id === viewport, onSelect: () => choice.set(each.id),
  }));

  const head = (
    <Toolbar
      className="bw-head" label={t("Browser")} size="sm" gap={1}
      startContent={(
        <>
          {serverItems.length > 0 && (
            <Menu
              items={serverItems}
              trigger={(toggle) => (
                <Button variant="ghost" size="sm" className="bw-server" title={t("Dev server")} onClick={toggle}>
                  <StatusDot variant={serverLive ? "success" : running.length > 0 ? "warning" : "neutral"} isPulsing={!serverLive && running.length > 0} label={serverLive ? t("Running") : running.length > 0 ? t("Starting") : t("Stopped")} />
                  <span className="bw-server-name">{running[0]?.name ?? t("Server")}</span>
                  <ChevronDown size={12} />
                </Button>
              )}
            />
          )}
        </>
      )}
      endContent={(
        <>
          {session.host !== undefined && activeTab !== undefined && (
            <IconButton
              label={session.trusted
                ? t("{host}: the session uses it without asking. Click to revoke", { host: session.host })
                : t("Always allow {host}: the session opens and clicks this site without asking", { host: session.host })}
              aria-pressed={session.trusted}
              onClick={() => void intent("browser.allowDomain", { host: session.host!, allow: !session.trusted }).catch(fail)}
            >
              <ShieldCheck size={16} />
            </IconButton>
          )}
          <IconButton
            label={t("Pick element: attaches the element you click to the input box. Press Esc to stop")}
            aria-pressed={picking} disabled={picking || activeTab === undefined} onClick={pick}
          >
            <Crosshair size={16} />
          </IconButton>
          <Menu
            align="right" items={viewportItems}
            trigger={(toggle) => (
              <IconButton label={t("Screen size: {viewport}", { viewport: browserViewportLabel(viewport) })} aria-pressed={fixed !== undefined} onClick={toggle}><Smartphone size={16} /></IconButton>
            )}
          />
          <IconButton label={t("Open in default browser")} disabled={activeTab === undefined || activeTab.url === "about:blank"} onClick={() => { if (activeTab !== undefined) openExternal(activeTab.url); }}><ExternalLink size={16} /></IconButton>
          <IconButton label={t("Close")} onClick={() => closeSessionPanel(sessionID, PANEL_ID)}><X size={16} /></IconButton>
        </>
      )}
    >
      <form className="bw-address" onSubmit={(event) => { event.preventDefault(); navigate(); }}>
        <TextField
          size="sm" aria-label={t("Address")} value={address} spellCheck={false} placeholder={t("Enter an address or localhost:5173")}
          pending={session.starting}
          onChange={(value) => { setEditing(true); setAddress(value); }}
          onBlur={() => setEditing(false)}
          onKeyDown={(event) => { if (event.key === "Escape") { setEditing(false); (event.target as HTMLInputElement).blur(); } }}
        />
      </form>
    </Toolbar>
  );

  const tabs = (
    <div className="bw-tabs">
      <span className="bw-nav">
        <IconButton label={t("Back")} size="sm" disabled={activeTab === undefined} onClick={() => history("back")}><ArrowLeft size={14} /></IconButton>
        <IconButton label={t("Forward")} size="sm" disabled={activeTab === undefined} onClick={() => history("forward")}><ArrowRight size={14} /></IconButton>
        <IconButton label={t({ message: "Reload", context: "browser" })} size="sm" disabled={activeTab === undefined} onClick={() => history("reload")}><RotateCw size={13} /></IconButton>
      </span>
      <div className="bw-tab-list" role="tablist" aria-label={t("Tabs")}>
      {session.tabs.map((tab) => (
        <div key={tab.id} className={cn("bw-tab", freshTabs.has(tab.id) && "ui-flash")} data-active={tab === activeTab ? "" : undefined}>
          <button
            type="button" role="tab" aria-selected={tab === activeTab} className="bw-tab-button" title={tab.url}
            onClick={() => { if (tab !== activeTab) void intent("browser.tab.select", { id: sessionID, tab: tab.id }).catch(fail); }}
          >
            <Globe size={12} /><span className="bw-tab-title">{tabTitle(tab)}</span>
          </button>
          <IconButton label={t("Close tab")} size="sm" onClick={() => void intent("browser.tab.close", { id: sessionID, tab: tab.id }).catch(fail)}><X size={12} /></IconButton>
        </div>
      ))}
      </div>
      <IconButton label={t("New tab")} size="sm" onClick={() => newTab()}><Plus size={14} /></IconButton>
    </div>
  );

  let body;
  if (status !== undefined && !ready && status.state !== "failed") {
    body = (
      <div className="bw-center">
        <EmptyState
          isCompact title={status.title ?? t("The browser isn't ready")}
          {...(status.detail !== undefined ? { description: status.detail } : {})}
          actions={<Button size="sm" onClick={() => void intent("browser.refresh", {}).catch(fail)}><RotateCw size={14} />{t("Check again")}</Button>}
        />
      </div>
    );
  } else if (activeTab === undefined) {
    const startable = preview?.configurations[0];
    body = (
      <div className="bw-center">
        <EmptyState
          isCompact title={session.starting ? t("Starting the browser") : t("No open tabs")}
          description={status?.state === "failed"
            ? status.detail ?? t("Couldn't start the browser.")
            : t("Enter an address or start a dev server. When the session uses the browser, its tabs appear here.")}
          actions={(
            <div className="bw-quick">
              {startable !== undefined && running.length === 0 && (
                <Button size="sm" variant="primary" onClick={() => void sessionIntent("session.preview.start", { id: sessionID, name: startable }).catch(fail)}>
                  <Play size={14} />{t("Start {startable}", { startable })}
                </Button>
              )}
              <Button size="sm" onClick={() => newTab()}><Plus size={14} />{t("New tab")}</Button>
            </div>
          )}
        />
      </div>
    );
  } else {
    body = active ? <BrowserScreen sessionID={sessionID} tab={activeTab.id} {...(fixed !== undefined ? { fixed } : {})} /> : null;
  }

  return (
    <div className="bw-panel">
      {head}
      {tabs}
      {(error ?? session.error) !== undefined && (error ?? session.error) !== null && (
        <Banner
          className="bw-banner" container="section" status="error" role="alert" title={<span className="selectable">{error ?? session.error}</span>}
          isDismissable dismissLabel={t("Close")} onDismiss={() => setError(null)}
        />
      )}
      {failedServers.map((server) => (
        <Banner key={server.name} className="bw-banner" container="section" status="warning" title={`${server.name}: ${server.error ?? t("The server didn't start.")}`} />
      ))}
      {picking && <Banner className="bw-banner" container="section" status="info" title={t("Click the element to pick. Press Esc to stop.")} />}
      <div className="bw-body">{body}</div>
    </div>
  );
}

function BrowserBadge(props: { sessionID: string }) {
  const session = useTopic<BrowserSessionValue>(browserSessionTopic(props.sessionID));
  if (session === undefined || session.tabs.length === 0) return null;
  return <StatusDot variant="success" label={t("Tabs open")} />;
}

function BrowserWatch(props: { sessionID: string; open: () => void }) {
  const { open, sessionID } = props;
  useCoreEvent<null>(browserOpenTopic(sessionID), () => open());
  return null;
}

export const BROWSER_PANELS: readonly SessionPanelSpec[] = [{
  id: PANEL_ID,
  label: t("Browser"),
  icon: <Globe size={16} />,
  render: ({ sessionID, active }) => <BrowserPanel sessionID={sessionID} active={active} />,
  Badge: BrowserBadge,
  Watch: BrowserWatch,
}];
