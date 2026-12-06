import { existsSync } from "node:fs";
import { basename, join, sep } from "node:path";
import { z } from "zod";
import type { LocalStore } from "../../core/data/local-store.ts";
import { gitText } from "../../core/data/git-output.ts";
import { ShellProcessRunner, type ProcessRunning } from "../../core/data/process-runner.ts";
import { GitWorktreeManager } from "../../core/engine/worktree/git-worktree-manager.ts";
import { excludeWorktreeFolder, seedWorktree } from "../../core/engine/worktree/worktree-seed.ts";
import type { TerminalLaunchTarget } from "../../../shared/session/launch-target.ts";
import { lastPathComponent } from "../../../shared/strings.ts";
import { now } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";

const sessionWorktreeSchema = z.object({
  id: z.string(),
  repoRoot: z.string(),
  source: z.string(),
  baseCommit: z.string().optional(),
  createdAt: z.string().optional(),
});
export type SessionWorktree = z.infer<typeof sessionWorktreeSchema>;

const IN_REPO_ROOT = [".claude", "worktrees"] as const;

export function insideDirectory(directory: string, root: string): boolean {
  return directory === root || directory.startsWith(root + sep);
}

export class SessionWorktrees {
  private readonly store: LocalStore;
  private readonly runner: ProcessRunning = new ShellProcessRunner();
  private readonly root: string | undefined;
  private readonly known = new Map<string, SessionWorktree>();
  private readonly inherited: SessionWorktree[];

  constructor(init: { store: LocalStore; root?: string }) {
    this.store = init.store;
    this.root = init.root;
    for (const worktree of this.store.fetchAll("sessionWorktree", sessionWorktreeSchema)) this.known.set(worktree.id, worktree);
    this.inherited = [...this.known.values()];
  }

  list(): SessionWorktree[] {
    return [...this.known.values()];
  }

  owning(directory: string): SessionWorktree | undefined {
    for (const worktree of this.known.values()) {
      if (insideDirectory(directory, worktree.id)) return worktree;
    }
    return undefined;
  }

  targetAt(directory: string): TerminalLaunchTarget {
    const worktree = this.owning(directory);
    if (worktree === undefined) return { kind: "repo", label: lastPathComponent(directory), directory };
    return { kind: "worktree", label: `${lastPathComponent(worktree.source)} · worktree`, directory, worktreeOf: worktree.source };
  }

  async create(directory: string): Promise<{ worktree: SessionWorktree; cwd: string }> {
    const probe = await this.git(directory, ["rev-parse", "--show-toplevel", "--show-prefix"]);
    const [repoRoot = "", prefix = ""] = (probe ?? "").split("\n");
    if (repoRoot === "") {
      throw new Error(t("Can't create a worktree because this isn't a git repository. Turn off the worktree option and start again."));
    }
    const name = `${basename(repoRoot)}-${crypto.randomUUID().slice(0, 6)}`;
    const path = await this.manager(repoRoot).prepareAt(name, "HEAD");
    if (this.root === undefined) await excludeWorktreeFolder(this.runner, repoRoot);
    await seedWorktree(this.runner, repoRoot, path);
    const baseCommit = await this.git(path, ["rev-parse", "HEAD"]);
    const worktree: SessionWorktree = {
      id: path, repoRoot, source: directory, createdAt: now(),
      ...(baseCommit !== undefined && baseCommit !== "" ? { baseCommit } : {}),
    };
    this.store.upsert("sessionWorktree", worktree);
    this.known.set(path, worktree);
    const cwd = prefix === "" ? path : join(path, prefix.replace(/\/+$/, ""));
    return { worktree, cwd: existsSync(cwd) ? cwd : path };
  }

  async unsaved(worktree: SessionWorktree): Promise<string | undefined> {
    if (!existsSync(worktree.id)) return undefined;
    const status = await this.git(worktree.id, ["status", "--porcelain"]);
    const loose = await this.git(worktree.id, [
      "rev-list", "--count", "HEAD", "--not", "--branches", "--remotes",
      ...(worktree.baseCommit !== undefined ? [worktree.baseCommit] : []),
    ]);
    if (status === undefined || loose === undefined) return t("Couldn't check the worktree for changes.");
    const changed = status === "" ? 0 : status.split("\n").length;
    const commits = Number.parseInt(loose, 10) || 0;
    if (changed > 0 && commits > 0) {
      return t(
        "The worktree still has {changed, plural, one {# uncommitted change} other {# uncommitted changes}} and {commits, plural, one {# commit} other {# commits}} not on any branch.",
        { changed, commits },
      );
    }
    if (changed > 0) return t("The worktree still has {changed, plural, one {# uncommitted change} other {# uncommitted changes}}.", { changed });
    if (commits > 0) return t("The worktree still has {commits, plural, one {# commit} other {# commits}} not on any branch.", { commits });
    return undefined;
  }

  async remove(worktree: SessionWorktree): Promise<void> {
    if (existsSync(worktree.id)) await this.manager(worktree.repoRoot).remove(worktree.id);
    else await this.git(worktree.repoRoot, ["worktree", "prune"]);
    this.known.delete(worktree.id);
    this.store.delete("sessionWorktree", worktree.id);
  }

  async sweep(inUse: (worktree: SessionWorktree) => boolean): Promise<void> {
    for (const worktree of this.inherited.splice(0)) {
      try {
        if (inUse(worktree) || (await this.unsaved(worktree)) !== undefined) continue;
        if (inUse(worktree)) continue;
        await this.remove(worktree);
      } catch {
      }
    }
  }

  private manager(repoRoot: string): GitWorktreeManager {
    return new GitWorktreeManager({ repoRoot, worktreesRoot: this.root ?? join(repoRoot, ...IN_REPO_ROOT), runner: this.runner });
  }

  private git(directory: string, args: string[]): Promise<string | undefined> {
    return gitText(this.runner, directory, args);
  }
}
