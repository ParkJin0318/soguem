import { existsSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, dirname, isAbsolute, join, resolve } from "node:path";
import { z } from "zod";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import type { SessionsSeam } from "../../core/host/seams.ts";
import { ShellProcessRunner, type ProcessRunning } from "../../core/data/process-runner.ts";
import {
  GIT_INTENTS, GIT_TOPIC, type GitAddWorktreeArgs, type GitCloneArgs, type GitClonePreview, type GitCloningItem, type GitHubRepositoriesValue, type GitPullAllRow,
  type GitPullAllValue, type GitStateValue,
} from "../../../shared/protocol/git.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { cloneRepository, planClone, type ClonePlan } from "./clone.ts";
import { GitRunner } from "./git-runner.ts";
import { GitHubRepositories, gitHubGroups } from "./github.ts";
import { pullAllValue } from "./presentation.ts";
import { RepositoryList } from "./repositories.ts";
import { GitRepository } from "./repository.ts";
import { trashMover, type MoveToTrash } from "./trash.ts";
import { t } from "../../../shared/i18n.ts";

export interface GitOptions {
  runner?: ProcessRunning;
  home?: string;
  moveToTrash?: MoveToTrash;
  now?: () => Date;
  pollMs?: number;
  autoFetchMs?: number;
}

const POLL_MS = 3_000;
const PULL_ALL_LANES = 4;
const AUTO_FETCH_MS = 60 * 60 * 1000;

const sha = z.string().regex(/^[0-9a-f]{7,64}$/);
const sourceSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("working") }),
  z.object({ kind: z.literal("commit"), sha }),
  z.object({ kind: z.literal("stash") }),
  z.object({ kind: z.literal("range"), from: sha, to: sha }),
]);
const changes = z.enum(["stash", "bring"]).optional();
const branchName = z.string().min(1).max(250);
const shas = z.array(sha).min(1).max(1000);

export function install(host: AppHost, options: GitOptions = {}): AppModule {
  return new GitModule(host, options);
}

class GitModule implements AppModule {
  readonly name = "git";

  private readonly git: GitRunner;
  private readonly home: string;
  private readonly list: RepositoryList;
  private readonly moveToTrash: MoveToTrash;
  private readonly now: () => Date;
  private readonly pollMs: number;
  private readonly autoFetchMs: number;
  private readonly repositories = new Map<string, GitRepository>();
  private readonly watchers = new Set<string>();
  private readonly autoFetchTried = new Map<string, number>();
  private readonly gitHub: GitHubRepositories;
  private readonly cloning = new Map<string, GitCloningItem>();
  private cloneParent: string | undefined;
  private pulling: GitPullAllValue | undefined;
  private selectedID: string | undefined;
  private timer: ReturnType<typeof setInterval> | undefined;
  private resolving: Promise<void> | undefined;

  constructor(private readonly host: AppHost, options: GitOptions) {
    this.git = new GitRunner(options.runner ?? new ShellProcessRunner());
    this.home = options.home ?? homedir();
    this.list = new RepositoryList(host.store, this.git, this.home);
    this.moveToTrash = options.moveToTrash ?? trashMover(options.home);
    this.now = options.now ?? (() => new Date());
    this.pollMs = options.pollMs ?? POLL_MS;
    this.autoFetchMs = options.autoFetchMs ?? AUTO_FETCH_MS;
    this.gitHub = new GitHubRepositories(this.git.process, this.now);

    const empty = z.unknown();
    host.intent(GIT_INTENTS.watch, z.object({ viewer: z.string(), on: z.boolean() }), ({ viewer, on }) => this.watch(viewer, on));
    host.intent(GIT_INTENTS.select, z.object({ id: z.string() }), ({ id }) => this.select(id));
    host.intent(GIT_INTENTS.addRepository, z.object({ path: z.string().min(1) }), ({ path }) => this.add(path));
    host.intent(GIT_INTENTS.removeRepository, z.object({ id: z.string() }), ({ id }) => this.remove(id));
    host.intent(GIT_INTENTS.gitHubRepositories, z.object({ refresh: z.boolean().optional() }).optional(), (args) => this.gitHubRepositories(args?.refresh === true));
    const cloneArgs = z.object({ url: z.string().max(2000), parent: z.string().min(1).max(1000).optional() });
    const clone = (args: z.infer<typeof cloneArgs>): GitCloneArgs => ({ url: args.url, ...(args.parent !== undefined ? { parent: args.parent } : {}) });
    host.intent(GIT_INTENTS.previewClone, cloneArgs, (args) => this.previewClone(clone(args)));
    host.intent(GIT_INTENTS.clone, cloneArgs, (args) => this.clone(clone(args)));
    host.intent(GIT_INTENTS.include, z.object({ paths: z.array(z.string()).optional(), include: z.boolean() }),
      ({ paths, include }) => this.current().include(paths, include));
    host.intent(GIT_INTENTS.includeLines, z.object({ path: z.string(), version: z.string(), lines: z.array(z.number().int()), include: z.boolean() }),
      ({ path, version, lines, include }) => this.current().includeLines(path, version, lines, include));
    host.intent(GIT_INTENTS.diff, z.object({
      source: sourceSchema, path: z.string(), oldPath: z.string().optional(), hideWhitespace: z.boolean().optional(), force: z.boolean().optional(),
    }), (args) => this.current().diff({
      source: args.source, path: args.path,
      ...(args.oldPath !== undefined ? { oldPath: args.oldPath } : {}), ...(args.hideWhitespace !== undefined ? { hideWhitespace: args.hideWhitespace } : {}),
      ...(args.force !== undefined ? { force: args.force } : {}),
    }));
    const coAuthor = z.object({ name: z.string().trim().min(1).max(200).regex(/^[^<>\r\n]+$/), email: z.string().trim().min(3).max(320).regex(/^[^<>\s]+@[^<>\s]+$/) });
    host.intent(GIT_INTENTS.commit, z.object({ summary: z.string(), description: z.string(), amend: z.boolean().optional(), coAuthors: z.array(coAuthor).max(20).optional() }),
      (args) => this.current().commit({
        summary: args.summary, description: args.description, ...(args.amend !== undefined ? { amend: args.amend } : {}),
        ...(args.coAuthors !== undefined ? { coAuthors: args.coAuthors } : {}),
      }));
    host.intent(GIT_INTENTS.coAuthors, z.object({ query: z.string().max(400).optional() }).optional(), (args) => this.current().coAuthorCandidates(args?.query ?? ""));
    host.intent(GIT_INTENTS.undoCommit, empty, () => this.current().undoCommit());
    host.intent(GIT_INTENTS.discard, z.object({ paths: z.array(z.string()).min(1) }), ({ paths }) => this.current().discard(paths));
    host.intent(GIT_INTENTS.discardLines, z.object({ path: z.string(), version: z.string(), lines: z.array(z.number().int()).min(1) }),
      ({ path, version, lines }) => this.current().discardLines(path, version, lines));
    host.intent(GIT_INTENTS.ignore, z.object({ path: z.string().min(1) }), ({ path }) => this.current().ignore(path));
    host.intent(GIT_INTENTS.fetch, empty, () => this.current().fetch());
    host.intent(GIT_INTENTS.pull, empty, () => this.current().pull());
    host.intent(GIT_INTENTS.push, z.object({ force: z.boolean().optional() }).optional(),
      (args) => this.current().push(args?.force === true ? { force: true } : {}));
    host.intent(GIT_INTENTS.branches, z.object({ filter: z.string().optional() }).optional(), (args) => this.current().branches(args?.filter ?? ""));
    host.intent(GIT_INTENTS.checkout, z.object({ branch: branchName, remote: z.boolean().optional(), changes }),
      (args) => this.checkout(args.branch, args.remote === true, args.changes));
    host.intent(GIT_INTENTS.createBranch, z.object({ name: branchName, from: z.string().optional(), changes }),
      (args) => this.current().createBranch({
        name: args.name, ...(args.from !== undefined ? { from: args.from } : {}), ...(args.changes !== undefined ? { changes: args.changes } : {}),
      }));
    host.intent(GIT_INTENTS.renameBranch, z.object({ name: branchName, next: branchName }), ({ name, next }) => this.current().renameBranch(name, next));
    host.intent(GIT_INTENTS.deleteBranch, z.object({ name: branchName, remote: z.boolean().optional() }),
      ({ name, remote }) => this.current().deleteBranch(name, remote === true));
    host.intent(GIT_INTENTS.merge, z.object({ branch: branchName, remote: z.boolean().optional() }), ({ branch, remote }) => this.current().merge(branch, remote === true));
    host.intent(GIT_INTENTS.resolveConflict, z.object({ path: z.string(), side: z.enum(["ours", "theirs"]) }),
      ({ path, side }) => this.current().resolveConflict(path, side));
    host.intent(GIT_INTENTS.continueConflict, empty, () => this.current().continueConflict());
    host.intent(GIT_INTENTS.abortConflict, empty, () => this.current().abortConflict());
    host.intent(GIT_INTENTS.stash, empty, () => this.current().stash());
    host.intent(GIT_INTENTS.restoreStash, empty, () => this.current().restoreStash());
    host.intent(GIT_INTENTS.dropStash, empty, () => this.current().dropStash());
    host.intent(GIT_INTENTS.history, z.object({ skip: z.number().int().min(0).optional() }).optional(), (args) => this.current().history(args?.skip ?? 0));
    host.intent(GIT_INTENTS.commitDetail, z.object({ sha }), ({ sha: commit }) => this.current().commitDetail(commit));
    host.intent(GIT_INTENTS.commitRange, z.object({ shas }), (args) => this.current().commitRange(args.shas));
    host.intent(GIT_INTENTS.revert, z.object({ sha }), ({ sha: commit }) => this.current().revert(commit));
    host.intent(GIT_INTENTS.reset, z.object({ sha }), ({ sha: commit }) => this.current().reset(commit));
    host.intent(GIT_INTENTS.checkoutCommit, z.object({ sha }), ({ sha: commit }) => this.current().checkoutCommit(commit));
    const stash = z.literal("stash").optional();
    host.intent(GIT_INTENTS.cherryPick, z.object({ shas, branch: branchName, remote: z.boolean().optional(), create: z.boolean().optional(), changes: stash }),
      (args) => this.current().cherryPick({
        shas: args.shas, branch: args.branch, ...(args.remote === true ? { remote: true } : {}), ...(args.create === true ? { create: true } : {}),
        ...(args.changes !== undefined ? { changes: args.changes } : {}),
      }));
    host.intent(GIT_INTENTS.reorder, z.object({ shas, before: sha.optional(), changes: stash }),
      (args) => this.current().reorder({
        shas: args.shas, ...(args.before !== undefined ? { before: args.before } : {}), ...(args.changes !== undefined ? { changes: args.changes } : {}),
      }));
    host.intent(GIT_INTENTS.squashMessage, z.object({ shas, onto: sha }), (args) => this.current().squashMessage(args.shas, args.onto));
    host.intent(GIT_INTENTS.squash, z.object({
      shas, onto: sha, summary: z.string(), description: z.string(), coAuthors: z.array(coAuthor).max(20).optional(), changes: stash,
    }), (args) => this.current().squash({
      shas: args.shas, onto: args.onto, summary: args.summary, description: args.description,
      ...(args.coAuthors !== undefined ? { coAuthors: args.coAuthors } : {}), ...(args.changes !== undefined ? { changes: args.changes } : {}),
    }));
    host.intent(GIT_INTENTS.createTag, z.object({ name: z.string().min(1).max(250), sha }), ({ name, sha: commit }) => this.current().createTag(name, commit));
    host.intent(GIT_INTENTS.deleteTag, z.object({ name: z.string().min(1) }), ({ name }) => this.current().deleteTag(name));
    host.intent(GIT_INTENTS.switchWorktree, z.object({ path: z.string().min(1) }), ({ path }) => this.switchWorktree(path));
    const worktreeArgs = z.object({ name: z.string().max(200), parent: z.string().min(1).optional(), branch: z.string().max(250).optional() });
    const plan = (args: z.infer<typeof worktreeArgs>): GitAddWorktreeArgs =>
      ({ name: args.name, ...(args.parent !== undefined ? { parent: args.parent } : {}), ...(args.branch !== undefined ? { branch: args.branch } : {}) });
    host.intent(GIT_INTENTS.previewWorktree, worktreeArgs, (args) => this.current().previewWorktree(plan(args)));
    host.intent(GIT_INTENTS.addWorktree, worktreeArgs, (args) => this.addWorktree(plan(args)));
    host.intent(GIT_INTENTS.removeWorktree, z.object({ path: z.string().min(1), force: z.boolean().optional() }),
      ({ path, force }) => this.removeWorktree(path, force === true));
    host.intent(GIT_INTENTS.moveWorktree, z.object({ path: z.string().min(1), name: z.string().min(1).max(200) }), ({ path, name }) => this.moveWorktree(path, name));
    host.intent(GIT_INTENTS.pruneWorktrees, empty, () => this.current().pruneWorktrees());
    host.intent(GIT_INTENTS.cleanup, empty, () => this.current().cleanup());
    host.intent(GIT_INTENTS.cleanupBranches, z.object({ names: z.array(branchName).min(1).max(1000), force: z.array(branchName).max(1000).optional() }),
      (args) => this.current().deleteBranches({ names: args.names, ...(args.force !== undefined ? { force: args.force } : {}) }));
    host.intent(GIT_INTENTS.cleanupStashes, z.object({ shas: z.array(z.string().regex(/^[0-9a-f]{40,64}$/)).min(1).max(1000) }),
      ({ shas: stashes }) => this.current().dropStashes(stashes));
    host.intent(GIT_INTENTS.pullAll, empty, () => this.pullAll());
  }

  async assembled(): Promise<void> {
    await this.resolve();
  }

  reload(): void {
    this.publish();
  }

  shutdown(): void {
    if (this.timer !== undefined) clearInterval(this.timer);
    this.timer = undefined;
  }

  private resolve(): Promise<void> {
    const run = (this.resolving ?? Promise.resolve()).then(async () => {
      await this.list.resolve();
      const items = this.list.items;
      if (this.selectedID === undefined || !items.some((item) => item.id === this.selectedID)) {
        this.selectedID = this.list.lastOpened() ?? items.find((item) => !item.missing)?.id ?? items[0]?.id;
      }
      const roots = new Set(items.flatMap((item) => [item.id, this.list.worktree(item.id) ?? item.id]));
      for (const root of [...this.repositories.keys()]) if (!roots.has(root)) this.repositories.delete(root);
      this.publish();
      if (this.watchers.size > 0) void this.selected()?.refresh();
    });
    this.resolving = run.catch(() => undefined);
    return run;
  }

  private async select(id: string): Promise<void> {
    if (!this.list.items.some((item) => item.id === id)) throw new Error(t("This repository isn't in the list."));
    this.selectedID = id;
    this.list.opened(id, this.now());
    this.publish();
    await this.selected()?.refresh();
    this.maybeAutoFetch();
  }

  private async add(path: string): Promise<void> {
    const id = await this.list.add(path);
    await this.resolve();
    await this.select(id);
  }

  private async remove(id: string): Promise<void> {
    this.list.remove(id);
    if (this.selectedID === id) this.selectedID = undefined;
    await this.resolve();
  }

  private async gitHubRepositories(refresh: boolean): Promise<GitHubRepositoriesValue> {
    const list = await this.gitHub.list(refresh);
    return {
      ...(list.login !== undefined ? { login: list.login } : {}),
      groups: gitHubGroups(list.rows, list.login, this.list.byGitHub()),
      ...(list.error !== undefined ? { error: list.error } : {}),
    };
  }

  private cloneParentFor(parent: string | undefined): string {
    if (parent !== undefined) {
      const expanded = this.list.expand(parent);
      return isAbsolute(expanded) ? resolve(expanded) : resolve(this.home, expanded);
    }
    if (this.cloneParent !== undefined) return this.cloneParent;
    const listed = this.list.items.find((item) => !item.missing);
    if (listed !== undefined) return dirname(listed.id);
    const documents = join(this.home, "Documents", "GitHub");
    return existsSync(documents) ? documents : this.home;
  }

  private async planClone(args: GitCloneArgs): Promise<{ plan: ClonePlan; parent: string }> {
    const parent = this.cloneParentFor(args.parent);
    const plan = await planClone(this.git, {
      input: args.url, parent, protocol: await this.gitHub.protocol(), home: this.home, listed: this.list.byGitHub(), cloning: (path) => this.cloning.has(path),
    });
    return { plan, parent };
  }

  private async previewClone(args: GitCloneArgs): Promise<GitClonePreview> {
    const { plan, parent } = await this.planClone(args);
    const base = { parent, path: plan.path, location: this.list.shorten(plan.path) };
    switch (plan.action) {
      case "blocked": return { ...base, hint: "", confirmLabel: t("Clone"), blocked: plan.blocked };
      case "open": return { ...base, hint: plan.hint, confirmLabel: t("Open") };
      case "add": return { ...base, hint: plan.hint, confirmLabel: t("Add to list") };
      case "clone": return { ...base, hint: plan.hint, confirmLabel: t("Clone") };
    }
  }

  private async clone(args: GitCloneArgs): Promise<void> {
    const { plan, parent } = await this.planClone(args);
    switch (plan.action) {
      case "blocked": throw new Error(plan.blocked);
      case "open": return this.select(plan.id);
      case "add": return this.add(plan.path);
      case "clone": break;
    }
    this.cloning.set(plan.path, { name: basename(plan.path), location: this.list.shorten(plan.path) });
    this.publish();
    try {
      await mkdir(parent, { recursive: true });
      await cloneRepository(this.git, plan.url, plan.path, parent);
      this.cloneParent = parent;
      await this.add(plan.path);
    } finally {
      this.cloning.delete(plan.path);
      this.publish();
    }
  }

  private selected(): GitRepository | undefined {
    const item = this.list.items.find((candidate) => candidate.id === this.selectedID);
    if (item === undefined || item.missing) return undefined;
    return this.repositoryAt(this.list.worktree(item.id) ?? item.id);
  }

  private repositoryAt(root: string): GitRepository {
    let repository = this.repositories.get(root);
    if (repository === undefined) {
      repository = new GitRepository({
        root, git: this.git, moveToTrash: this.moveToTrash, now: this.now, home: this.home,
        worktreeLock: (path) => this.worktreeLock(path), onChange: () => this.publish(),
      });
      this.repositories.set(root, repository);
    }
    return repository;
  }

  private worktreeLock(path: string): string | undefined {
    return this.host.module<SessionsSeam>("sessions")?.worktreeOpenIn(path);
  }

  private current(): GitRepository {
    const repository = this.selected();
    if (repository === undefined) throw new Error(this.list.items.length === 0 ? t("Add a repository first.") : t("Couldn't open the repository."));
    return repository;
  }

  private publish(): void {
    const items = [...this.list.items];
    const item = items.find((candidate) => candidate.id === this.selectedID);
    const value: GitStateValue = {
      repositories: items,
      ...(item !== undefined ? { selectedID: item.id } : {}),
      ...(this.cloning.size > 0 ? { cloning: [...this.cloning.values()] } : {}),
      ...(this.pulling !== undefined ? { pullAll: this.pulling } : {}),
    };
    if (item !== undefined) {
      const root = this.list.worktree(item.id) ?? item.id;
      const repository = item.missing ? undefined : this.repositories.get(root)?.value(root, item.name);
      if (item.missing) value.repository = missingValue(item.id, item.name);
      else if (repository !== undefined) value.repository = repository;
    }
    this.host.publish(GIT_TOPIC, value);
  }

  private async pullAll(): Promise<GitPullAllValue> {
    if (this.pulling !== undefined) throw new Error(t("Already pulling all repositories. Try again when it's done."));
    const items = [...this.list.items];
    if (items.length === 0) throw new Error(t("Add a repository first."));
    const rows: GitPullAllRow[] = items.map((item) => ({ id: item.id, name: item.name, location: item.location, status: "waiting", label: t("Waiting") }));
    const update = () => {
      this.pulling = pullAllValue(rows, true);
      this.publish();
    };
    update();
    try {
      let next = 0;
      const lane = async (): Promise<void> => {
        for (let index = next++; index < items.length; index = next++) {
          const item = items[index]!;
          const row = { id: item.id, name: item.name, location: item.location };
          rows[index] = { ...row, status: "running", label: t("Pulling…") };
          update();
          const result: Pick<GitPullAllRow, "status" | "label" | "detail"> = item.missing
            ? { status: "skipped", label: t("Skipped"), detail: t("The folder is missing or isn't a Git repository.") }
            : await this.repositoryAt(this.list.worktree(item.id) ?? item.id).sync()
              .catch((error: unknown) => ({ status: "failed" as const, label: t({ message: "Failed", context: "git" }), detail: errorMessage(error) }));
          rows[index] = { ...row, ...result };
          update();
        }
      };
      await Promise.all(Array.from({ length: Math.min(PULL_ALL_LANES, items.length) }, lane));
      return pullAllValue(rows, false);
    } finally {
      this.pulling = undefined;
      this.publish();
    }
  }

  private async switchWorktree(path: string): Promise<void> {
    const item = this.list.items.find((candidate) => candidate.id === this.selectedID);
    const entry = this.current().worktrees.find((candidate) => candidate.path === path);
    if (item === undefined || entry === undefined) throw new Error(t("That isn't a worktree of this repository. Refresh the list."));
    if (entry.prunable || !existsSync(path)) throw new Error(t("This worktree's folder is gone. Remove it from the list with [Clean up]."));
    this.list.setWorktree(item.id, entry.main ? undefined : path);
    this.publish();
    await this.selected()?.refresh();
  }

  private async addWorktree(args: GitAddWorktreeArgs): Promise<void> {
    const path = await this.current().addWorktree(args);
    await this.switchWorktree(path);
  }

  private async removeWorktree(path: string, force: boolean): Promise<void> {
    let repository = this.current();
    if (repository.root === path) {
      const main = repository.mainRoot;
      if (main === path) throw new Error(t("The main worktree can't be removed."));
      const locked = this.worktreeLock(path);
      if (locked !== undefined) throw new Error(locked);
      await this.switchWorktree(main);
      repository = this.current();
    }
    await repository.removeWorktree(path, force);
    this.repositories.delete(path);
  }

  private async moveWorktree(path: string, name: string): Promise<void> {
    const repository = this.current();
    const current = repository.root === path;
    const runner = current ? this.repositoryAt(repository.mainRoot) : repository;
    if (current) await runner.refresh();
    const next = await runner.moveWorktree(path, name);
    this.repositories.delete(path);
    if (current) await this.switchWorktree(next);
  }

  private async checkout(branch: string, remote: boolean, changes: "stash" | "bring" | undefined): Promise<void> {
    const repository = this.current();
    const elsewhere = remote ? undefined
      : repository.worktrees.find((entry) => entry.branch === branch && entry.path !== repository.root && !entry.prunable);
    if (elsewhere !== undefined) return this.switchWorktree(elsewhere.path);
    return repository.checkout({ branch, ...(remote ? { remote } : {}), ...(changes !== undefined ? { changes } : {}) });
  }

  private watch(viewer: string, on: boolean): void {
    if (on) this.watchers.add(viewer);
    else this.watchers.delete(viewer);
    if (this.watchers.size === 0) {
      this.shutdown();
      return;
    }
    if (this.timer === undefined) this.timer = setInterval(() => this.tick(), this.pollMs);
    if (on) {
      void this.selected()?.refresh();
      this.maybeAutoFetch();
    }
  }

  private tick(): void {
    const repository = this.selected();
    if (repository === undefined || !repository.idle) return;
    void repository.refresh();
    this.maybeAutoFetch();
  }

  private maybeAutoFetch(): void {
    if (this.autoFetchMs <= 0) return;
    const repository = this.selected();
    if (repository === undefined || !repository.hasRemote || !repository.idle) return;
    const now = this.now().getTime();
    const last = Math.max(repository.fetchedAt?.getTime() ?? 0, this.autoFetchTried.get(repository.root) ?? 0);
    if (now - last < this.autoFetchMs) return;
    this.autoFetchTried.set(repository.root, now);
    void repository.fetch({ quiet: true }).catch(() => undefined);
  }
}

function missingValue(id: string, name: string): NonNullable<GitStateValue["repository"]> {
  return {
    id, name, branchLabel: "—", branchDetail: "", unborn: false, worktrees: [], worktreeHome: { path: id, location: id },
    remote: { kind: "none", label: t("No remote"), detail: "", ahead: 0, behind: 0, enabled: false, diverged: false, tags: 0 },
    files: [], includeAll: "none", changesLabel: t("No changes"), commitLabel: t("Commit"), canCommit: false, stamp: "",
    error: t("The folder is missing or isn't a Git repository. Restore the folder or remove it from the list."),
  };
}
