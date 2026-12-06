import type { NotificationSink } from "../domain/notifications.ts";
import { t } from "../../../shared/i18n.ts";
import { NOTIFICATION_RETRACT_TOPIC, sessionNotificationGroup, type NotificationEvent, type NotificationRetractEvent } from "../../../shared/protocol/app.ts";

const NOTIFICATION_TOPIC = "notification";

export interface AppNotifierInit {
  emit: (topic: string, value: unknown) => void;
  reload?: () => Promise<void> | void;
}

export interface SessionAttentionNotice {
  title: string;
  body: string;
  sessionID: string;
}

export class AppNotifier implements NotificationSink {
  private readonly emit: (topic: string, value: unknown) => void;
  private readonly reload: (() => Promise<void> | void) | undefined;
  private readonly attentionListeners = new Set<(notice: SessionAttentionNotice) => void>();

  constructor(init: AppNotifierInit) {
    this.emit = init.emit;
    this.reload = init.reload;
  }

  async notice(message: string): Promise<void> {
    this.post({ kind: "notice", title: t("Notice"), body: message });
    this.refresh();
  }

  sessionAttention(input: SessionAttentionNotice): void {
    this.post({
      kind: "session", title: input.title, body: input.body, sessionID: input.sessionID, section: "session", group: sessionNotificationGroup(input.sessionID),
    });
    for (const listener of this.attentionListeners) listener(input);
  }

  onSessionAttention(listener: (notice: SessionAttentionNotice) => void): () => void {
    this.attentionListeners.add(listener);
    return () => this.attentionListeners.delete(listener);
  }

  reminder(input: { title: string; body: string; section: string; group: string }): void {
    this.post({ kind: "notice", title: input.title, body: input.body, section: input.section, group: input.group });
  }

  retract(group: string): void {
    this.emit(NOTIFICATION_RETRACT_TOPIC, { group } satisfies NotificationRetractEvent);
  }

  retractSession(sessionID: string): void {
    this.emit(NOTIFICATION_RETRACT_TOPIC, { group: sessionNotificationGroup(sessionID) } satisfies NotificationRetractEvent);
  }

  private post(event: NotificationEvent): void {
    this.emit(NOTIFICATION_TOPIC, event);
  }

  private refresh(): void {
    if (this.reload === undefined) return;
    try {
      void Promise.resolve(this.reload()).catch(() => {});
    } catch {
    }
  }
}
