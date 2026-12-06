import { useEffect, useRef } from "react";
import { NOTIFICATION_RETRACT_TOPIC, type NotificationEvent, type NotificationRetractEvent } from "../../shared/protocol/app.ts";
import { SESSIONS_ATTENTION_TOPIC, type SessionAttentionState } from "../../shared/protocol/sessions.ts";
import { useCore, useCoreEvent, useTopic } from "../core/data/hooks.ts";
import { navigate, type NavFocus } from "../core/ui/nav.ts";
import { isSectionID, type SectionID } from "../core/ui/sections.ts";

const REMEMBERED = 50;

export function useSystemNotifications(): void {
  const sent = useRef(new Map<string, NotificationEvent>());
  const client = useCore();
  const attention = useTopic<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC);
  const unseen = attention?.unseen.length ?? 0;

  useEffect(() => {
    const front = () => document.hasFocus() && document.visibilityState === "visible";
    const report = () => void client.intent("sessions.focus", { focused: front() }).catch(() => undefined);
    report();
    window.addEventListener("focus", report);
    window.addEventListener("blur", report);
    document.addEventListener("visibilitychange", report);
    const renew = setInterval(() => { if (front()) report(); }, 20_000);
    return () => {
      window.removeEventListener("focus", report);
      window.removeEventListener("blur", report);
      document.removeEventListener("visibilitychange", report);
      clearInterval(renew);
    };
  }, [client]);

  useEffect(() => {
    window.soguemShell?.setDockBadge(unseen > 0 ? String(unseen) : "");
  }, [unseen]);

  useCoreEvent<NotificationEvent>("notification", (event) => {
    const shell = window.soguemShell;
    if (!shell) return;
    const id = crypto.randomUUID();
    sent.current.set(id, event);
    if (sent.current.size > REMEMBERED) {
      const oldest = sent.current.keys().next().value;
      if (oldest !== undefined) sent.current.delete(oldest);
    }
    shell.notify({ id, title: event.title, body: event.body, ...(event.group !== undefined ? { group: event.group } : {}) });
  });

  useCoreEvent<NotificationRetractEvent>(NOTIFICATION_RETRACT_TOPIC, (event) => {
    window.soguemShell?.closeNotifications?.(event.group);
  });

  useEffect(() => {
    window.soguemShell?.onNotificationClicked((id) => {
      const event = sent.current.get(id);
      const section = event?.section;
      if (!event || !section || !isSectionID(section)) return;
      const focus: NavFocus | undefined = event.sessionID ? { sessionID: event.sessionID } : undefined;
      navigate(section as SectionID, focus);
    });
  }, []);
}
