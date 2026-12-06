import { liveAgySessions, type AgyExternalSession } from "../../../drivers/index.ts";
import type { ExternalSessionRow, RegistryState } from "../../../shared/protocol/sessions.ts";
import type { ClaudeSessionRecord } from "../../../shared/session/claude-sessions.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { signalUntilExit } from "../../core/engine/terminal/claude-session-control.ts";
import {
  ClaudeSessionRegistry, ClaudeSessionSoguem, closeConfirmation, handoffConfirmation, primaryAction,
} from "../../core/engine/terminal/claude-session-registry.ts";
import { parentPID as realParentPID } from "../../core/engine/terminal/process-info.ts";
import { t } from "../../../shared/i18n.ts";

export type RegistryViewer = "session" | "phone";

export interface ExternalRegistrySeams {
  home: string;
  appPID: number;
  pollIntervalMs: number;
  claudeRecords(home: string): ClaudeSessionRecord[];
  agySessions(home: string, excluding: ReadonlySet<string>): AgyExternalSession[];
  parentPID(pid: number): number | undefined;
  terminatePID(pid: number, busy: boolean): Promise<boolean>;
}

export function liveExternalRegistrySeams(home: string): ExternalRegistrySeams {
  return {
    home,
    appPID: process.pid,
    pollIntervalMs: 3_000,
    claudeRecords: (dir) => ClaudeSessionRegistry.liveRecords(dir),
    agySessions: (dir, excluding) => liveAgySessions(dir, excluding),
    parentPID: realParentPID,
    terminatePID: (pid, busy) => signalUntilExit(pid, busy),
  };
}

export interface ExternalRegistryContext {
  livePIDs: ReadonlySet<number>;
  liveSessionIDs: ReadonlySet<string>;
}

export class ExternalSessionRegistry {
  private rows: ExternalSessionRow[] = [];
  private pendingKey: string | undefined;
  private errorMessageValue: string | undefined;
  private readonly viewers = new Set<RegistryViewer>();
  private timer: ReturnType<typeof setInterval> | undefined;

  constructor(
    private readonly seams: ExternalRegistrySeams,
    private readonly context: () => ExternalRegistryContext,
    private readonly onChange: () => void,
  ) {}

  get isPolling(): boolean {
    return this.timer !== undefined;
  }

  state(): RegistryState {
    return {
      rows: this.rows,
      ...(this.pendingKey !== undefined ? { pendingKey: this.pendingKey } : {}),
      ...(this.errorMessageValue !== undefined ? { errorMessage: this.errorMessageValue } : {}),
    };
  }

  externalRows(): readonly ExternalSessionRow[] {
    return this.rows.filter((row) => row.origin === "external");
  }

  watch(viewer: RegistryViewer, on: boolean): void {
    if (on) this.viewers.add(viewer);
    else this.viewers.delete(viewer);
    if (this.viewers.size > 0) this.startPolling();
    else this.stop();
  }

  private startPolling(): void {
    if (this.timer !== undefined) return;
    this.refresh();
    this.timer = setInterval(() => this.refresh(), this.seams.pollIntervalMs);
    this.timer.unref?.();
  }

  stop(): void {
    if (this.timer === undefined) return;
    clearInterval(this.timer);
    this.timer = undefined;
  }

  refresh(): void {
    const home = this.seams.home;
    const ctx = this.context();
    const out: ExternalSessionRow[] = [];

    const records = this.seams.claudeRecords(home);
    const ppids = new Map<number, number>();
    for (const record of records) {
      const parent = this.seams.parentPID(record.pid);
      if (parent !== undefined) ppids.set(record.pid, parent);
    }
    const groups = ClaudeSessionSoguem.classify({
      records,
      appPID: this.seams.appPID,
      ppidByPID: ppids,
      home,
      livePIDs: ctx.livePIDs,
    });
    for (const group of groups) {
      if (group.origin === "tabOwned") continue;
      for (const row of group.rows) {
        if (ctx.liveSessionIDs.has(row.record.sessionID)) continue;
        const canHandoff = primaryAction(row).type === "handoff" && row.record.cwd !== "";
        const handoffConfirm = handoffConfirmation(row);
        const closeConfirm = closeConfirmation(row);
        out.push({
          key: `claude:${row.record.pid}`,
          agent: "claude",
          sessionID: row.record.sessionID,
          pid: row.record.pid,
          origin: group.origin,
          displayName: row.displayName,
          cwd: row.record.cwd,
          directoryLabel: row.directoryLabel,
          ...(row.record.status !== undefined ? { status: row.record.status } : {}),
          ...(row.record.startedAt !== undefined ? { startedAt: row.record.startedAt } : {}),
          canHandoff,
          ...(handoffConfirm !== undefined ? { handoffConfirmation: handoffConfirm } : {}),
          canClose: true,
          ...(closeConfirm !== undefined ? { closeConfirmation: closeConfirm } : {}),
        });
      }
    }

    for (const session of this.seams.agySessions(home, ctx.liveSessionIDs)) {
      out.push({
        key: `agy:${session.sessionID}`,
        agent: "agy",
        sessionID: session.sessionID,
        origin: "external",
        displayName: session.title,
        cwd: session.cwd,
        directoryLabel: ClaudeSessionSoguem.directoryLabel(session.cwd, home),
        status: session.busy ? "busy" : "idle",
        ...(session.modifiedAt > 0 ? { startedAt: session.modifiedAt } : {}),
        canHandoff: true,
        handoffConfirmation: t("This brings the Antigravity session ({title}) into the app. If it's running in an external terminal, it's safer to stop it first and then continue.", { title: session.title }),
        canClose: false,
      });
    }

    this.rows = out;
    this.onChange();
  }

  dismissError(): void {
    if (this.errorMessageValue === undefined) return;
    this.errorMessageValue = undefined;
    this.onChange();
  }

  async handoff(key: string, opener: (row: ExternalSessionRow) => Promise<string>): Promise<string> {
    if (this.pendingKey !== undefined) throw new Error(t("Another external session action is in progress."));
    const row = this.rows.find((candidate) => candidate.key === key);
    if (row === undefined) throw new Error(t("Couldn't find that external session. It may have already ended."));
    if (!row.canHandoff) throw new Error(t("This session can't be brought into the app."));
    this.pendingKey = key;
    this.errorMessageValue = undefined;
    this.onChange();
    try {
      if (row.pid !== undefined) {
        const exited = await this.seams.terminatePID(row.pid, row.status === "busy");
        if (!exited) throw new Error(t("Stopped the handoff because the original session process didn't exit."));
      }
      const id = await opener(row);
      this.refresh();
      return id;
    } catch (error) {
      this.errorMessageValue = errorMessage(error);
      this.onChange();
      throw error;
    } finally {
      this.pendingKey = undefined;
      this.onChange();
    }
  }

  async close(key: string): Promise<void> {
    if (this.pendingKey !== undefined) throw new Error(t("Another external session action is in progress."));
    const row = this.rows.find((candidate) => candidate.key === key);
    if (row === undefined) return;
    if (!row.canClose || row.pid === undefined) throw new Error(t("This external session's process can't be ended directly."));
    this.pendingKey = key;
    this.errorMessageValue = undefined;
    this.onChange();
    try {
      const exited = await this.seams.terminatePID(row.pid, row.status === "busy");
      if (!exited) throw new Error(t("Couldn't end the process."));
      this.refresh();
    } catch (error) {
      this.errorMessageValue = errorMessage(error);
      this.onChange();
      throw error;
    } finally {
      this.pendingKey = undefined;
      this.onChange();
    }
  }
}
