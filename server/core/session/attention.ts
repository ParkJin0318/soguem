import type { SessionNotificationKind, SessionNotificationLevels } from "../../../shared/models/integration-settings.ts";
import type { SessionAttentionState } from "../../../shared/protocol/sessions.ts";
import { t } from "../../../shared/i18n.ts";

export interface AttentionNotice {
  kind: SessionNotificationKind;
  sessionID: string;
  title: string;
  body: string;
}

export interface AttentionRequest {
  kind: SessionNotificationKind;
  sessionID: string;
  sessionTitle: string;
  title?: string;
  detail: () => string;
  summary?: () => string | undefined;
  stillWaiting?: () => boolean;
}

const titles = (): Record<SessionNotificationKind, string> => ({
  permission: t("Permission request"), question: t("Question"), idle: t("Response done"),
});

export const FOCUS_LEASE_MS = 45_000;

export class SessionAttention {
  private readonly viewers = new Map<string, string>();
  private focusedUntil = 0;
  private readonly now: () => number;
  private readonly unseen = new Set<string>();
  private readonly waiting = new Map<string, ReturnType<typeof setInterval>>();
  private readonly levels: () => SessionNotificationLevels;
  private readonly publish: (state: SessionAttentionState) => void;
  private readonly notify: (notice: AttentionNotice) => void;
  private readonly retract: (sessionID: string) => void;
  private readonly summaryWaitMs: number;
  private readonly pollMs: number;

  constructor(init: {
    levels: () => SessionNotificationLevels;
    publish: (state: SessionAttentionState) => void;
    notify: (notice: AttentionNotice) => void;
    retract?: (sessionID: string) => void;
    summaryWaitMs?: number;
    pollMs?: number;
    now?: () => number;
  }) {
    this.now = init.now ?? Date.now;
    this.levels = init.levels;
    this.publish = init.publish;
    this.notify = init.notify;
    this.retract = init.retract ?? (() => undefined);
    this.summaryWaitMs = init.summaryWaitMs ?? 5_000;
    this.pollMs = init.pollMs ?? 250;
  }

  state(): SessionAttentionState {
    return { unseen: [...this.unseen] };
  }

  view(viewer: string, sessionID: string | undefined): void {
    if (sessionID === undefined) this.viewers.delete(viewer);
    else this.viewers.set(viewer, sessionID);
    this.clearWatched();
  }

  focus(focused: boolean): void {
    this.focusedUntil = focused ? this.now() + FOCUS_LEASE_MS : 0;
    this.clearWatched();
  }

  watched(sessionID: string): boolean {
    return this.now() < this.focusedUntil && [...this.viewers.values()].includes(sessionID);
  }

  markUnread(sessionID: string): void {
    if (this.unseen.has(sessionID)) return;
    this.unseen.add(sessionID);
    this.publish(this.state());
  }

  raise(request: AttentionRequest): void {
    const level = this.levels()[request.kind];
    if (level === "off" || this.watched(request.sessionID)) return;
    this.cancel(request.sessionID);
    if (!this.unseen.has(request.sessionID)) {
      this.unseen.add(request.sessionID);
      this.publish(this.state());
    }
    if (level !== "banner") return;
    const send = (body: string) => {
      if (this.watched(request.sessionID)) return;
      this.notify({
        kind: request.kind, sessionID: request.sessionID,
        title: request.title ?? titles()[request.kind], body: `${request.sessionTitle} — ${body}`,
      });
    };
    const summary = request.summary;
    if (summary === undefined) {
      send(request.detail());
      return;
    }
    const startedAt = Date.now();
    const check = (): boolean => {
      if (request.stillWaiting?.() === false) return true;
      const text = summary();
      if (text !== undefined) {
        send(text);
        return true;
      }
      if (Date.now() - startedAt < this.summaryWaitMs) return false;
      send(request.detail());
      return true;
    };
    if (check()) return;
    const timer = setInterval(() => {
      if (!check()) return;
      clearInterval(timer);
      this.waiting.delete(request.sessionID);
    }, this.pollMs);
    this.waiting.set(request.sessionID, timer);
  }

  cancel(sessionID: string): void {
    const timer = this.waiting.get(sessionID);
    if (timer === undefined) return;
    clearInterval(timer);
    this.waiting.delete(sessionID);
  }

  retain(sessionIDs: ReadonlySet<string>): void {
    for (const sessionID of [...this.waiting.keys()]) if (!sessionIDs.has(sessionID)) this.cancel(sessionID);
    let changed = false;
    for (const sessionID of [...this.unseen]) {
      if (sessionIDs.has(sessionID)) continue;
      this.unseen.delete(sessionID);
      this.retract(sessionID);
      changed = true;
    }
    if (changed) this.publish(this.state());
  }

  shutdown(): void {
    for (const timer of this.waiting.values()) clearInterval(timer);
    this.waiting.clear();
  }

  private clearWatched(): void {
    let changed = false;
    for (const sessionID of [...this.unseen]) {
      if (!this.watched(sessionID)) continue;
      this.unseen.delete(sessionID);
      this.cancel(sessionID);
      this.retract(sessionID);
      changed = true;
    }
    if (changed) this.publish(this.state());
  }
}
