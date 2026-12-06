import type { SessionCloseReply, SessionWorktreeGroup, SessionWorktreeList, SessionWorktreeRow } from "../../../shared/protocol/sessions.ts";
import { errorMessage, lastPathComponent } from "../../../shared/strings.ts";
import { currentBranch } from "../../core/data/repository-root.ts";
import type { LiveSession } from "../../core/session/live-session.ts";
import type { TabRecords } from "./tab-records.ts";
import { insideDirectory, type SessionWorktree, type SessionWorktrees } from "./worktrees.ts";
import { t } from "../../../shared/i18n.ts";

export interface WorktreeUser {
  session?: LiveSession;
  sessionID?: string;
}

export interface TabWorktreesInit {
  all: SessionWorktrees;
  tabs: () => readonly LiveSession[];
  records: TabRecords;
  notice: (text: string) => void;
  removed: () => void;
}

export class TabWorktrees {
  private readonly opening: string[] = [];
  private swept = false;

  constructor(private readonly init: TabWorktreesInit) {}

  get all(): SessionWorktrees {
    return this.init.all;
  }

  inUse(worktree: SessionWorktree, except: WorktreeUser = {}): boolean {
    const within = (directory: string | undefined): boolean => directory !== undefined && insideDirectory(directory, worktree.id);
    return this.init.tabs().some((session) => session !== except.session && within(session.launchTarget.directory))
      || this.init.records.dormantRows().some((record) => record.id !== except.sessionID && within(record.cwd))
      || this.opening.some(within);
  }

  openIn(path: string): string | undefined {
    const within = (directory: string): boolean => insideDirectory(directory, path);
    if (this.init.tabs().some((session) => within(session.launchTarget.directory)) || this.opening.some(within)) {
      return t("An open session is using it. Archive or close the session to delete it.");
    }
    return undefined;
  }

  async whileOpening<T>(directory: string, body: () => Promise<T>): Promise<T> {
    this.opening.push(directory);
    try {
      return await body();
    } finally {
      this.opening.splice(this.opening.indexOf(directory), 1);
    }
  }

  async unsavedIfLast(directory: string, except: WorktreeUser): Promise<string | undefined> {
    const worktree = this.all.owning(directory);
    if (worktree === undefined || this.inUse(worktree, except)) return undefined;
    return this.all.unsaved(worktree);
  }

  async release(directory: string, discard: boolean): Promise<void> {
    const worktree = this.all.owning(directory);
    if (worktree === undefined || this.inUse(worktree)) return;
    try {
      if (!discard) {
        const unsaved = await this.all.unsaved(worktree);
        if (unsaved !== undefined) {
          this.init.notice(t("{unsaved} Left it in place: {id}", { unsaved, id: worktree.id }));
          return;
        }
        if (this.inUse(worktree)) return;
      }
      await this.all.remove(worktree);
    } catch (error) {
      this.init.notice(t("Couldn't delete the worktree: {error}", { error: errorMessage(error) }));
    }
  }

  sweepOnce(): void {
    if (this.swept) return;
    this.swept = true;
    void this.all.sweep((worktree) => this.inUse(worktree));
  }

  async list(): Promise<SessionWorktreeList> {
    const records = this.init.records;
    const rows = await Promise.all(this.all.list().map(async (worktree): Promise<SessionWorktreeRow & { repoRoot: string }> => {
      const inside = (directory: string | undefined): boolean => directory !== undefined && insideDirectory(directory, worktree.id);
      const tab = this.init.tabs().find((session) => inside(session.launchTarget.directory));
      const dormant = records.dormantRows().find((record) => inside(record.cwd));
      const archived = records.archivedRows().find((record) => inside(record.cwd));
      const owner: SessionWorktreeRow["owner"] = tab !== undefined ? { title: tab.title(), state: "open", target: { kind: "live", id: tab.id } }
        : dormant !== undefined ? { title: dormant.title ?? t("Session"), state: "dormant", target: { kind: "past", hit: records.hit(dormant, dormant.updatedAt) } }
          : archived !== undefined ? { title: archived.title ?? t("Session"), state: "archived", target: { kind: "past", hit: records.hit(archived, archived.archivedAt), archived: true } }
            : undefined;
      const unsaved = await this.all.unsaved(worktree);
      const locked = this.openIn(worktree.id);
      const branch = currentBranch(worktree.id);
      const createdAt = worktree.createdAt === undefined ? undefined : Date.parse(worktree.createdAt);
      return {
        repoRoot: worktree.repoRoot, path: worktree.id,
        ...(branch !== undefined ? { branch } : {}),
        ...(owner !== undefined ? { owner } : {}),
        ...(unsaved !== undefined ? { unsaved } : {}),
        ...(locked !== undefined ? { locked } : {}),
        ...(createdAt !== undefined ? { createdAt } : {}),
      };
    }));
    const groups = new Map<string, SessionWorktreeGroup>();
    for (const { repoRoot, ...row } of rows.sort((a, b) => (b.createdAt ?? 0) - (a.createdAt ?? 0))) {
      const group = groups.get(repoRoot) ?? { title: lastPathComponent(repoRoot), directory: repoRoot, worktrees: [] };
      group.worktrees.push(row);
      groups.set(repoRoot, group);
    }
    const removable = rows.filter((row) => row.locked === undefined);
    return {
      groups: [...groups.values()].sort((a, b) => a.title.localeCompare(b.title, "ko")),
      removable: removable.length,
      dirty: removable.filter((row) => row.unsaved !== undefined).length,
    };
  }

  async remove(path: string, discard: boolean): Promise<SessionCloseReply> {
    const worktree = this.all.list().find((candidate) => candidate.id === path);
    if (worktree === undefined) throw new Error(t("Couldn't find the worktree. It may already be deleted."));
    const locked = this.openIn(worktree.id);
    if (locked !== undefined) throw new Error(locked);
    if (!discard) {
      const unsaved = await this.all.unsaved(worktree);
      if (unsaved !== undefined) return { confirmation: t("{unsaved} Deleting it discards those too.", { unsaved }) };
    }
    const reopened = this.openIn(worktree.id);
    if (reopened !== undefined) throw new Error(reopened);
    await this.all.remove(worktree);
    this.init.removed();
    return null;
  }

  async cleanup(includeDirty: boolean): Promise<{ removed: number; kept: number }> {
    let removed = 0;
    let kept = 0;
    for (const worktree of this.all.list()) {
      if (this.openIn(worktree.id) !== undefined) continue;
      try {
        if (!includeDirty && (await this.all.unsaved(worktree)) !== undefined) {
          kept += 1;
          continue;
        }
        if (this.openIn(worktree.id) !== undefined) continue;
        await this.all.remove(worktree);
        removed += 1;
      } catch {
        kept += 1;
      }
    }
    this.init.removed();
    return { removed, kept };
  }
}
