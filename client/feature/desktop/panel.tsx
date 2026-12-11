import { useCallback, useEffect, useState } from "react";
import { ChevronDown, MousePointer2, RotateCw, X } from "lucide-react";
import { Banner, EmptyState, StatusDot, Text, Toolbar } from "../../core/designsystem/ui/index.ts";
import {
  DESKTOP_STATUS_TOPIC, EMPTY_DESKTOP_SESSION, desktopOpenTopic, desktopSessionTopic,
  type DesktopActivityView, type DesktopAppChoice, type DesktopAppView, type DesktopIntents, type DesktopSessionValue, type DesktopStatusValue,
} from "../../../shared/protocol/desktop.ts";
import { hourMinute } from "../../../shared/time-text.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, IconButton, Menu, RiseScope, useFresh, type MenuItem } from "../../core/designsystem/index.ts";
import { useCore, useCoreEvent, useTopic } from "../../core/data/hooks.ts";
import { PanelRow, closeSessionPanel, type SessionPanelSpec } from "../../core/session/panels.tsx";
import "./desktop.css";

const PANEL_ID = "desktop";

function useDesktopIntent(): <K extends keyof DesktopIntents>(name: K, args: DesktopIntents[K]["args"]) => Promise<DesktopIntents[K]["reply"]> {
  const client = useCore();
  return useCallback((name, args) => client.intent(name, args), [client]);
}

function DesktopPanel(props: { sessionID: string; active: boolean }) {
  const { sessionID, active } = props;
  const intent = useDesktopIntent();
  const status = useTopic<DesktopStatusValue>(DESKTOP_STATUS_TOPIC);
  const session = useTopic<DesktopSessionValue>(desktopSessionTopic(sessionID)) ?? EMPTY_DESKTOP_SESSION;
  const [choices, setChoices] = useState<DesktopAppChoice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const fail = (failure: unknown) => setError(errorMessage(failure));
  const ready = status?.state === "ready";
  const fresh = useFresh(session.activity.map((entry) => entry.id), session === EMPTY_DESKTOP_SESSION ? "" : sessionID);

  const loadChoices = useCallback(() => {
    void intent("desktop.apps", { id: sessionID }).then(setChoices).catch(() => setChoices([]));
  }, [intent, sessionID]);
  useEffect(() => {
    if (!active) return;
    void intent("desktop.refresh", {}).catch(() => undefined);
  }, [active, intent]);
  useEffect(() => {
    if (active && ready) loadChoices();
  }, [active, ready, loadChoices]);

  const toggleApp = (choice: DesktopAppChoice) => {
    setError(null);
    const done = choice.attached
      ? intent("desktop.detach", { id: sessionID, app: choice.name })
      : intent("desktop.attach", { id: sessionID, app: choice.name });
    void done.then(loadChoices).catch(fail);
  };
  const detach = (app: DesktopAppView) => {
    setError(null);
    void intent("desktop.detach", { id: sessionID, app: app.key }).then(loadChoices).catch(fail);
  };
  const items: MenuItem[] = choices === null
    ? [{ label: t("Loading apps."), onSelect: () => undefined, disabled: true }]
    : choices.length === 0
      ? [{ label: t("No apps have open windows."), onSelect: () => undefined, disabled: true }]
      : choices.map((choice) => ({ label: choice.name, checked: choice.attached, onSelect: () => toggleApp(choice) }));
  const picker = (label: string, variant: "ghost" | "default") => (
    <Menu
      items={items}
      trigger={(toggle) => (
        <Button variant={variant} size="sm" title={t("Choose apps for this session to control")} disabled={!ready} onClick={() => { loadChoices(); toggle(); }}>
          {label}<ChevronDown size={12} />
        </Button>
      )}
    />
  );

  return (
    <div className="dk-panel">
      <Toolbar
        className="dk-head" label={t("Desktop control")} size="sm" dividers={["bottom"]}
        startContent={picker(t("Attach app"), "ghost")}
        endContent={(
          <>
            <IconButton
              label={session.cursor ? t("Hide the cursor where the session acts") : t("Show a cursor where the session acts")} aria-pressed={session.cursor} disabled={!ready}
              onClick={() => void intent("desktop.cursor", { id: sessionID, on: !session.cursor }).catch(fail)}
            >
              <MousePointer2 size={16} />
            </IconButton>
            <IconButton label={t("Close")} onClick={() => closeSessionPanel(sessionID, PANEL_ID)}><X size={16} /></IconButton>
          </>
        )}
      />
      {error !== null && (
        <Banner
          className="dk-banner" container="section" status="error" role="alert" title={<span className="selectable">{error}</span>}
          isDismissable dismissLabel={t("Close")} onDismiss={() => setError(null)}
        />
      )}
      {status !== undefined && !ready ? (
        <div className="dk-center">
          <EmptyState
            isCompact title={status.title ?? t("Desktop control isn't available")}
            {...(status.detail !== undefined ? { description: status.detail } : {})}
            actions={<Button size="sm" onClick={() => void intent("desktop.refresh", {}).catch(fail)}><RotateCw size={14} />{t("Check again")}</Button>}
          />
        </div>
      ) : session.apps.length === 0 && session.activity.length === 0 ? (
        <div className="dk-center">
          <EmptyState
            isCompact title={t("No apps attached")}
            description={t("Once you attach an app, the session reads and operates its screen. It doesn't take your focus or cursor.")}
            actions={picker(t("Attach app"), "default")}
          />
        </div>
      ) : (
        <div className="scroll dk-body">
          <RiseScope>
          <section className="dk-section" aria-label={t("Attached apps")}>
            <Text as="div" type="supporting" color="tertiary" className="dk-section-head">{t("Attached apps")}</Text>
            {session.apps.length === 0
              ? <Text as="div" type="supporting" color="secondary" className="dk-note">{t("No apps attached.")}</Text>
              : session.apps.map((app) => <AppRow key={app.key} app={app} onDetach={() => detach(app)} />)}
          </section>
          {session.activity.length > 0 && (
            <section className="dk-section" aria-label={t("Recent actions")}>
              <Text as="div" type="supporting" color="tertiary" className="dk-section-head">{t("Recent actions")}</Text>
              {session.activity.map((entry) => <ActivityRow key={entry.id} entry={entry} fresh={fresh.has(entry.id)} />)}
            </section>
          )}
          </RiseScope>
        </div>
      )}
    </div>
  );
}

function AppRow(props: { app: DesktopAppView; onDetach: () => void }) {
  const { app } = props;
  return (
    <PanelRow
      labelLines={1} title={app.name}
      startContent={<StatusDot variant={app.running ? "success" : "neutral"} label={app.running ? t("Running") : t("Not running")} />}
      label={<>{app.name}{app.detail !== undefined && <span className="dk-app-detail">{app.detail}</span>}</>}
      description={app.policy}
      endContent={<Button variant="ghost" size="xs" title={t("Detach from the session. The app keeps running.")} onClick={props.onDetach}>{t("Detach")}</Button>}
    />
  );
}

function ActivityRow(props: { entry: DesktopActivityView; fresh: boolean }) {
  const { entry } = props;
  const at = new Date(entry.at);
  const detail = entry.app === undefined && entry.detail === undefined ? undefined : (
    <span className="selectable">
      {entry.app}{entry.app !== undefined && entry.detail !== undefined && " · "}
      {entry.detail !== undefined && <span className="dk-failure">{entry.detail}</span>}
    </span>
  );
  return (
    <PanelRow
      labelLines={1} descriptionLines={2} title={entry.detail ?? entry.label} {...(props.fresh ? { className: "ui-flash" } : {})}
      label={entry.label}
      {...(detail !== undefined ? { description: detail } : {})}
      endContent={<time className="dk-time" dateTime={entry.at}>{hourMinute(at.getHours(), at.getMinutes())}</time>}
    />
  );
}

function DesktopBadge(props: { sessionID: string }) {
  const session = useTopic<DesktopSessionValue>(desktopSessionTopic(props.sessionID));
  if (session === undefined || session.apps.length === 0) return null;
  return <StatusDot variant="success" label={t("App attached")} />;
}

function DesktopWatch(props: { sessionID: string; open: () => void }) {
  const { open, sessionID } = props;
  useCoreEvent<null>(desktopOpenTopic(sessionID), () => open());
  return null;
}

export const DESKTOP_PANELS: readonly SessionPanelSpec[] = [{
  id: PANEL_ID,
  label: t("Desktop control"),
  icon: <MousePointer2 size={16} />,
  render: ({ sessionID, active }) => <DesktopPanel sessionID={sessionID} active={active} />,
  Badge: DesktopBadge,
  Watch: DesktopWatch,
}];
