import { realpathSync } from "node:fs";
import { z } from "zod";
import type { ExternalSessionRow, SessionListRow, SessionListState } from "../../../shared/protocol/sessions.ts";
import { agentLabel } from "../../../shared/session/agent-protocol.ts";
import { runningBackgroundCount } from "../../../shared/session/background-work.ts";
import { phaseDisplayName } from "../../../shared/session/conversation-presentation.ts";
import {
  DEFAULT_SESSION_LIST_VIEW, SESSION_GROUPINGS, SESSION_SORTS, SESSION_STATUS_FILTERS, type SessionListView, type SessionRowAction,
} from "../../../shared/session/session-list.ts";
import type { LocalStore } from "../../core/data/local-store.ts";
import { currentBranch, mainRepositoryRoot } from "../../core/data/repository-root.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import { sessionIndicator } from "../../core/session/mood.ts";
import { buildSessionList, type ListEntry } from "./session-list.ts";
import type { LiveSessionTabRecord, TabRecords } from "./tab-records.ts";
import type { SessionWorktrees } from "./worktrees.ts";
import { t } from "../../../shared/i18n.ts";

const sessionListViewSchema = z.object({
  id: z.literal("default"),
  groupBy: z.enum(SESSION_GROUPINGS).catch(DEFAULT_SESSION_LIST_VIEW.groupBy),
  sortBy: z.enum(SESSION_SORTS).catch(DEFAULT_SESSION_LIST_VIEW.sortBy),
  status: z.enum(SESSION_STATUS_FILTERS).catch(DEFAULT_SESSION_LIST_VIEW.status),
});

const DIRECTORY_FACTS_TTL_MS = 2_000;

function realPath(path: string): string {
  try {
    return realpathSync.native(path);
  } catch {
    return path;
  }
}

function epoch(iso: string | undefined): number | undefined {
  return iso === undefined ? undefined : Date.parse(iso);
}

export interface SessionListSourceInit {
  store: LocalStore;
  engine: SessionEngine;
  records: TabRecords;
  worktrees: SessionWorktrees;
  elsewhere?: () => readonly ExternalSessionRow[];
  standingRecord?: (liveID: string) => string | undefined;
}

export class SessionListSource {
  private view: SessionListView = DEFAULT_SESSION_LIST_VIEW;
  private readonly directoryFacts = new Map<string, { at: number; folder: string; branch?: string }>();
  private readonly reserved = new Set<string>();

  constructor(private readonly init: SessionListSourceInit) {
    const view = init.store.fetch("sessionListView", "default", sessionListViewSchema);
    if (view !== null) this.view = { groupBy: view.groupBy, sortBy: view.sortBy, status: view.status };
  }

  state(): SessionListState {
    const built = buildSessionList({
      entries: this.entries(), view: this.view, home: this.init.engine.home, now: Date.now(),
    });
    const elsewhere = (this.init.elsewhere?.() ?? []).map((row): SessionListRow => ({
      key: `registry:${row.key}`,
      target: { kind: "registry", row },
      sessionID: row.sessionID,
      title: row.displayName,
      meta: [agentLabel(row.agent), row.directoryLabel].filter((part) => part !== "").join(" · "),
      indicator: row.status === "busy" ? "working" : "none",
      statusLabel: row.status === "busy" ? t({ message: "Running elsewhere", context: "sessions" }) : t("Idle elsewhere"),
      badge: 0,
      actions: [
        ...(row.canHandoff ? ["handoff" as const] : []),
        ...(row.cwd !== "" ? ["reveal" as const] : []),
        ...(row.canClose ? ["close" as const] : []),
      ],
      ...(row.cwd !== "" ? { directory: row.cwd } : {}),
    }));
    return elsewhere.length > 0 ? { ...built, elsewhere } : built;
  }

  setView(input: { view?: Partial<SessionListView>; reset?: boolean }): void {
    const next = input.reset === true ? DEFAULT_SESSION_LIST_VIEW : { ...this.view, ...input.view };
    this.view = { groupBy: next.groupBy, sortBy: next.sortBy, status: next.status };
    this.init.store.upsert("sessionListView", { id: "default", ...this.view });
  }

  forgetFacts(): void {
    this.directoryFacts.clear();
  }

  reserve(root: string): void {
    this.reserved.add(root);
    this.reserved.add(realPath(root));
  }

  entries(): ListEntry[] {
    const records = this.init.records;
    const all = [
      ...this.liveEntries(),
      ...records.dormantRows().map((record) => this.pastEntry(record, false)),
      ...records.archivedRows().map((record) => this.pastEntry(record, true)),
    ];
    return this.reserved.size === 0 ? all : all.filter((entry) => entry.directory === undefined || !this.isReserved(entry.directory));
  }

  private isReserved(directory: string): boolean {
    for (const root of this.reserved) if (directory === root || directory.startsWith(`${root}/`)) return true;
    return false;
  }

  private liveEntries(): ListEntry[] {
    const { engine, records } = this.init;
    return engine.allSessions().map((session): ListEntry => {
      const directory = session.launchTarget.directory;
      const facts = this.factsOf(directory);
      const phase = session.phase;
      const pending = session.model.pending.length;
      const backgroundRunning = runningBackgroundCount(session.model);
      const sessionID = this.init.standingRecord?.(session.id) ?? session.sessionID;
      const indicator = sessionIndicator(session);
      const state: ListEntry["state"] = indicator === "failed" || indicator === "ended" ? "done" : indicator === "none" ? "review" : indicator;
      const activity = engine.activity(session.id);
      const createdAt = (sessionID !== undefined ? epoch(records.createdAt(sessionID)) : undefined) ?? activity.createdAt ?? Date.now();
      const pinnedAt = sessionID !== undefined ? epoch(records.pinnedAt(sessionID)) : undefined;
      const outstanding = engine.outstanding(session);
      const waiting = indicator === "none" && outstanding > 0;
      const parentKey = this.parentKey(session.workerOf);
      const common = {
        title: session.title(), folder: facts.folder, ...(facts.branch !== undefined ? { branch: facts.branch } : {}),
        worktree: session.launchTarget.kind === "worktree", state: waiting ? "working" as const : state, indicator: waiting ? "working" as const : indicator,
        statusLabel: phase.kind === "working" ? phaseDisplayName(phase)
          : backgroundRunning > 0 ? t("{backgroundRunning, plural, one {# background task} other {# background tasks}}", { backgroundRunning })
          : outstanding > 0 ? t("{outstanding, plural, one {# delegated task} other {# delegated tasks}} in progress", { outstanding }) : phaseDisplayName(phase),
        ...(parentKey !== undefined ? { parentKey, agentLabel: agentLabel(session.agent) } : {}),
        badge: pending, liveID: session.id, archived: false, createdAt, activeAt: activity.activeAt ?? createdAt, directory,
        ...(sessionID !== undefined ? { sessionID } : {}),
        ...(pinnedAt !== undefined ? { pinnedAt } : {}),
      };
      const recorded = sessionID !== undefined && records.isSaved(sessionID);
      const actions: SessionRowAction[] = [
        "rename",
        ...(recorded ? [pinnedAt !== undefined ? "unpin" as const : "pin" as const] : []),
        ...(recorded ? ["markUnread" as const, "fork" as const] : []),
        "reveal",
        ...(recorded ? ["archive" as const] : []),
        "close",
      ];
      return { ...common, key: `live:${session.id}`, target: { kind: "live", id: session.id }, actions };
    });
  }

  private parentKey(ref: string | undefined): string | undefined {
    if (ref === undefined || ref === "") return undefined;
    const live = this.init.engine.allSessions().find((session) => session.id === ref || session.sessionID === ref);
    return live !== undefined ? `live:${live.id}` : `past:${ref}`;
  }

  private pastEntry(record: LiveSessionTabRecord, archived: boolean): ListEntry {
    const facts = record.cwd === undefined ? undefined : this.factsOf(record.cwd);
    const activeAt = epoch(record.updatedAt) ?? 0;
    const pinnedAt = archived ? undefined : epoch(record.pinnedAt);
    const parentKey = this.parentKey(record.parent);
    return {
      ...(parentKey !== undefined ? { parentKey, ...(record.agent !== undefined ? { agentLabel: agentLabel(record.agent) } : {}) } : {}),
      key: `past:${record.id}`,
      target: {
        kind: "past", hit: this.init.records.hit(record, archived ? record.archivedAt : record.updatedAt), ...(archived ? { archived: true } : {}),
      },
      sessionID: record.id, title: record.title ?? t("Session"),
      ...(facts !== undefined ? { folder: facts.folder, ...(facts.branch !== undefined ? { branch: facts.branch } : {}) } : {}),
      worktree: record.cwd !== undefined && this.init.worktrees.owning(record.cwd) !== undefined,
      state: "done", indicator: "none", statusLabel: archived ? t("Archived") : t("Dormant"), badge: 0, archived,
      createdAt: epoch(record.createdAt) ?? activeAt, activeAt,
      ...(pinnedAt !== undefined ? { pinnedAt } : {}),
      actions: archived ? ["reveal", "unarchive"] : [pinnedAt !== undefined ? "unpin" : "pin", "reveal", "archive", "close"],
      ...(record.cwd !== undefined ? { directory: record.cwd } : {}),
    };
  }

  private factsOf(directory: string): { folder: string; branch?: string } {
    const at = Date.now();
    const known = this.directoryFacts.get(directory);
    if (known !== undefined && at - known.at < DIRECTORY_FACTS_TTL_MS) return known;
    const branch = currentBranch(directory);
    const folder = this.init.worktrees.owning(directory)?.repoRoot ?? mainRepositoryRoot(directory) ?? directory;
    const facts = { at, folder: realPath(folder), ...(branch !== undefined ? { branch } : {}) };
    this.directoryFacts.set(directory, facts);
    return facts;
  }
}
