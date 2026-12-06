import { existsSync } from "node:fs";
import { appendFile, mkdir, readFile, realpath, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, dirname, join } from "node:path";
import type {
  GitActionReply, GitAddWorktreeArgs, GitBusyAction, GitBranchesValue, GitChangedFile, GitCheckoutArgs, GitCherryPickArgs, GitCleanupBranchesArgs, GitCleanupValue,
  GitCommitArgs, GitCommitDetailValue, GitCommitMessage, GitCommitRangeValue, GitCreateBranchArgs, GitDiffArgs, GitDiffValue, GitHistoryValue, GitIdentity,
  GitPullAllRow, GitReorderArgs, GitRepositoryValue, GitSquashArgs, GitStashValue, GitWorktreeItem, GitWorktreePreview,
} from "../../../shared/protocol/git.ts";
import { toISO } from "../../../shared/time.ts";
import { excludeWorktreeFolder } from "../../core/engine/worktree/worktree-seed.ts";
import { REF_FORMAT_ARGS, branchGroups, parseRefs, recentBranchNames, splitRemoteBranch, type RefRecord } from "./branches.ts";
import { readAllStashes, readCleanup, type CleanupPlan } from "./cleanup.ts";
import { formatDiscardPatch, formatPatch, selectableLines, type ParsedDiff } from "./diff.ts";
import { storedFileDiff, workingDiff, workingFileDiff } from "./file-diff.ts";
import { GitAt, GitError, gitFailure, withTempFile, type GitRunner } from "./git-runner.ts";
import { coAuthorCandidates, commitDetail, commitRange, historyOrder, readHistory } from "./history.ts";
import { requireCommit, withoutCoAuthors, type LogCommit } from "./log.ts";
import { carryLabels, changesLabel, commitLabel, conflictFile, conflictValue, identity, remoteAction } from "./presentation.ts";
import { reorderTodo, squashMessage, squashTodo, todoText, unchanged } from "./rebase.ts";
import { ALL, NONE, combined, inclusion, selectionKey, withLines, type FileSelection } from "./selection.ts";
import { pushRemote, readOperation, readSnapshot, readStashes, type Operation, type Snapshot, type StashEntry } from "./snapshot.ts";
import { isNewFile, statusLabel, type StatusEntry, type StatusSnapshot } from "./status.ts";
import type { MoveToTrash } from "./trash.ts";
import { sanitizedRefName, validFolderName, type WorktreeEntry } from "./worktrees.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export interface RepositoryInit {
  root: string;
  git: GitRunner;
  moveToTrash: MoveToTrash;
  now?: () => Date;
  home?: string;
  worktreeLock?: (path: string) => string | undefined;
  onChange: () => void;
}

const PATH_CHUNK = 400;

const CO_AUTHOR_TOKEN = "Co-Authored-By";

interface RewriteWhat {
  offBranch(): string;
  mergeInRange(): string;
  uncommitted(): string;
}

const CHERRY_PICK: RewriteWhat = {
  offBranch: () => t("Can't cherry-pick while not on a branch."),
  mergeInRange: () => t("Can't cherry-pick because there's a merge commit in the way. Everything from the selected commit to HEAD gets rebuilt, and that range can't contain a merge commit."),
  uncommitted: () => t("Can't cherry-pick with uncommitted changes. Commit or stash your changes first."),
};
const REORDER: RewriteWhat = {
  offBranch: () => t("Can't reorder commits while not on a branch."),
  mergeInRange: () => t("Can't reorder commits because there's a merge commit in the way. Everything from the selected commit to HEAD gets rebuilt, and that range can't contain a merge commit."),
  uncommitted: () => t("Can't reorder commits with uncommitted changes. Commit or stash your changes first."),
};
const SQUASH: RewriteWhat = {
  offBranch: () => t("Can't squash commits while not on a branch."),
  mergeInRange: () => t("Can't squash commits because there's a merge commit in the way. Everything from the selected commit to HEAD gets rebuilt, and that range can't contain a merge commit."),
  uncommitted: () => t("Can't squash commits with uncommitted changes. Commit or stash your changes first."),
};

export class GitRepository {
  readonly root: string;
  private readonly git: GitAt;
  private readonly moveToTrash: MoveToTrash;
  private readonly now: () => Date;
  private readonly home: string;
  private readonly worktreeLock: (path: string) => string | undefined;
  private readonly onChange: () => void;

  private snapshot: Snapshot | undefined;
  private readonly tagsToPush = new Set<string>();
  private error: string | undefined;
  private notice: string | undefined;
  private busy: { label: string; action?: GitBusyAction } | undefined;
  private readonly selections = new Map<string, FileSelection>();
  private committed: string | undefined;
  private queue: Promise<unknown> = Promise.resolve();
  private queued = 0;

  constructor(init: RepositoryInit) {
    this.root = init.root;
    this.git = new GitAt(init.git, init.root);
    this.moveToTrash = init.moveToTrash;
    this.now = init.now ?? (() => new Date());
    this.home = init.home ?? homedir();
    this.worktreeLock = init.worktreeLock ?? (() => undefined);
    this.onChange = init.onChange;
  }

  get idle(): boolean {
    return this.queued === 0;
  }

  get fetchedAt(): Date | undefined {
    return this.snapshot?.fetchedAt;
  }

  get hasRemote(): boolean {
    return (this.snapshot?.remotes.length ?? 0) > 0;
  }

  get worktrees(): readonly WorktreeEntry[] {
    return this.snapshot?.worktrees ?? [];
  }

  private exclusive<T>(label: string | undefined, work: () => Promise<T>, options: { refresh?: boolean; action?: GitBusyAction } = {}): Promise<T> {
    this.queued += 1;
    const run = this.queue.then(async () => {
      if (label !== undefined) {
        this.busy = { label, ...(options.action !== undefined ? { action: options.action } : {}) };
        this.onChange();
      }
      try {
        return await work();
      } finally {
        if (label !== undefined) this.busy = undefined;
        if (options.refresh !== false) await this.read().catch(() => undefined);
        this.onChange();
      }
    });
    this.queue = run.catch(() => undefined).finally(() => { this.queued -= 1; });
    return run;
  }

  refresh(): Promise<void> {
    return this.exclusive(undefined, async () => undefined);
  }

  private async read(): Promise<void> {
    try {
      const snapshot = await readSnapshot(this.git, this.snapshot);
      await this.reconcile(snapshot.status, snapshot.marks);
      this.snapshot = snapshot;
      this.error = undefined;
    } catch (error) {
      this.error = errorMessage(error);
    }
  }

  private async reconcile(status: StatusSnapshot, marks: Map<string, string>): Promise<void> {
    const entries = new Map(status.entries.map((entry) => [entry.path, entry]));
    for (const path of [...this.selections.keys()]) if (!entries.has(path)) this.selections.delete(path);
    for (const [path, selection] of [...this.selections]) {
      const mark = marks.get(path) ?? "-";
      if (selection.kind !== "partial" || mark === selection.mark) continue;
      const diff = await workingDiff(this.git, entries.get(path)!, { hide: false, oid: status.oid }).catch(() => undefined);
      if (diff?.version === selection.version) {
        this.selections.set(path, { ...selection, mark });
        continue;
      }
      this.selections.set(path, NONE);
      this.notice = t("{path} changed, so its selected lines were cleared. Choose them again.", { path });
    }
  }

  private readOperation(): Promise<Operation | undefined> {
    return readOperation(this.git, this.snapshot?.gitDir);
  }

  value(id: string, name: string): GitRepositoryValue | undefined {
    const snapshot = this.snapshot;
    if (snapshot === undefined) {
      if (this.error === undefined) return undefined;
      return {
        id, name, branchLabel: "—", branchDetail: "", unborn: false, worktrees: [], worktreeHome: this.worktreeHome(),
        remote: { kind: "none", label: t("No remote"), detail: "", ahead: 0, behind: 0, enabled: false, diverged: false, tags: 0 },
        files: [], includeAll: "none", changesLabel: changesLabel(0), commitLabel: commitLabel(undefined), canCommit: false,
        stamp: "", error: this.error,
      };
    }
    const { status, operation } = snapshot;
    const branch = status.branch;
    const unborn = status.oid === undefined;
    const ours = branch ?? status.oid?.slice(0, 7);
    const files: GitChangedFile[] = status.entries.map((entry) => ({
      path: entry.path, status: entry.status, statusLabel: statusLabel(entry.status),
      included: inclusion(this.selection(entry.path)),
      ...(entry.oldPath !== undefined ? { oldPath: entry.oldPath } : {}),
      ...(entry.status === "conflicted" ? { conflict: conflictFile(snapshot.markers.get(entry.path), ours, operation?.theirs) } : {}),
    }));
    const includeAll = combined(status.entries.map((entry) => this.selection(entry.path)));
    const conflicted = status.entries.filter((entry) => entry.status === "conflicted");
    const unresolved = conflicted.filter((entry) => snapshot.markers.get(entry.path) !== 0).length;
    const pushTo = pushRemote(snapshot);
    const remote = remoteAction({
      ...(pushTo !== undefined ? { remote: pushTo } : {}), branch, unborn, tracking: status.ahead !== undefined,
      ahead: status.ahead ?? 0, behind: status.behind ?? 0, tags: this.tagsToPush.size, now: this.now(),
      ...(snapshot.fetchedAt !== undefined ? { fetchedAt: snapshot.fetchedAt } : {}),
    });
    const included = files.filter((file) => file.included !== "none").length;
    const head = snapshot.head;
    const stash: GitStashValue | undefined = snapshot.stash === undefined ? undefined : {
      label: t("Stashed changes ({stashFilesCount, plural, one {# file} other {# files}})", { stashFilesCount: snapshot.stashFiles.length }), files: snapshot.stashFiles,
    };
    const selectionStamp = status.entries.map((entry) => selectionKey(entry.path, this.selection(entry.path))).join(";");
    return {
      id, name, unborn, remote, files, includeAll, worktrees: this.worktreeItems(snapshot), worktreeHome: this.worktreeHome(),
      ...(branch !== undefined ? { branch } : {}),
      branchLabel: branch ?? (status.oid === undefined ? "HEAD" : t("Detached HEAD ({oid})", { oid: status.oid.slice(0, 7) })),
      branchDetail: branch === undefined ? t("Not on a branch") : unborn ? t("No commits yet") : t({ message: "Current branch", context: "git" }),
      changesLabel: changesLabel(files.length),
      commitLabel: commitLabel(branch, included),
      canCommit: operation === undefined && included > 0,
      ...(operation === undefined && files.length > 0 && included === 0 ? { commitHint: t("Choose files to commit.") } : {}),
      ...(operation !== undefined ? {
        conflict: conflictValue({ kind: operation.kind, conflicted: conflicted.length, unresolved, ...(ours !== undefined ? { ours } : {}), ...(operation.theirs !== undefined ? { theirs: operation.theirs } : {}) }),
      } : {}),
      ...(stash !== undefined ? { stash } : {}),
      ...(head !== undefined ? {
        lastCommit: {
          sha: head.sha, summary: head.summary, at: toISO(new Date(head.authoredAt * 1000)),
          undoable: !snapshot.headPushed && head.parents.length <= 1 && operation === undefined,
          message: commitMessage(head),
          recent: this.committed === head.sha,
        },
      } : {}),
      ...(snapshot.author !== undefined ? { author: identity(snapshot.author.name, snapshot.author.email) } : {}),
      ...(this.busy !== undefined ? { busy: this.busy.label } : {}),
      ...(this.busy?.action !== undefined ? { busyAction: this.busy.action } : {}),
      ...(status.oid !== undefined ? { head: status.oid } : {}),
      ...(this.notice !== undefined ? { notice: this.notice } : {}),
      ...(this.error !== undefined ? { error: this.error } : {}),
      stamp: Bun.hash(`${snapshot.stamp}\0${selectionStamp}`).toString(36),
    };
  }

  private selection(path: string): FileSelection {
    return this.selections.get(path) ?? ALL;
  }

  private worktreeItems(snapshot: Snapshot): GitWorktreeItem[] {
    const items = snapshot.worktrees.map((entry): GitWorktreeItem => {
      const locked = entry.main ? t("The main worktree can't be removed or moved.")
        : entry.locked ? t("This worktree is locked. Unlock it with git worktree unlock in Terminal first.")
        : this.worktreeLock(entry.path);
      return {
        path: entry.path, name: basename(entry.path), location: this.shorten(entry.path),
        description: entry.branch ?? (entry.head === "" ? "—" : entry.head.slice(0, 7)),
        main: entry.main, current: entry.path === this.root, missing: entry.prunable,
        ...(entry.branch !== undefined ? { branch: entry.branch } : {}),
        ...(locked !== undefined ? { locked } : {}),
      };
    });
    return items.sort((a, b) => Number(b.main) - Number(a.main) || a.name.localeCompare(b.name));
  }

  get mainRoot(): string {
    return this.snapshot?.worktrees.find((entry) => entry.main)?.path ?? this.root;
  }

  private worktreeHome(): { path: string; location: string } {
    const path = join(this.mainRoot, ".claude", "worktrees");
    return { path, location: this.shorten(path) };
  }

  private shorten(path: string): string {
    return path === this.home ? "~" : path.startsWith(`${this.home}/`) ? `~${path.slice(this.home.length)}` : path;
  }

  private entry(path: string): StatusEntry {
    const entry = this.snapshot?.status.entries.find((candidate) => candidate.path === path);
    if (entry === undefined) throw new GitError(t("This file isn't in the list of changes. Refresh the list."));
    return entry;
  }

  include(paths: readonly string[] | undefined, include: boolean): Promise<void> {
    return this.exclusive(undefined, async () => {
      this.notice = undefined;
      const targets = paths ?? this.snapshot?.status.entries.map((entry) => entry.path) ?? [];
      for (const path of targets) this.selections.set(path, include ? ALL : NONE);
    }, { refresh: false });
  }

  includeLines(path: string, version: string, lines: readonly number[], include: boolean): Promise<void> {
    return this.exclusive(undefined, async () => {
      this.notice = undefined;
      const entry = this.entry(path);
      const diff = await this.workingDiff(entry);
      if (diff.version !== version) throw new GitError(t("The file changed in the meantime. Choose again."));
      const mark = this.snapshot?.marks.get(path) ?? "-";
      this.selections.set(path, withLines(this.selection(path), { version, selectable: selectableLines(diff), mark }, lines, include));
    }, { refresh: false });
  }

  async diff(args: GitDiffArgs): Promise<GitDiffValue> {
    const source = args.source;
    if (source.kind !== "working") return storedFileDiff(this.git, args, source, this.snapshot?.stash);
    const entry = this.entry(args.path);
    const hide = args.hideWhitespace === true;
    const selectable = !hide && this.snapshot?.operation === undefined;
    return workingFileDiff(this.git, entry, {
      hide, force: args.force === true, oid: this.snapshot?.status.oid,
      ...(selectable ? { selection: this.selection(entry.path) } : {}),
    });
  }

  private workingDiff(entry: StatusEntry, base: "head" | "index" = "head"): Promise<ParsedDiff> {
    return workingDiff(this.git, entry, { hide: false, oid: this.snapshot?.status.oid, base });
  }

  commit(args: GitCommitArgs): Promise<void> {
    return this.exclusive(t("Committing…"), async () => {
      this.notice = undefined;
      const snapshot = this.settledSnapshot();
      const summary = args.summary.trim();
      if (summary === "") throw new GitError(t("Enter a summary."));
      const description = args.description.trim();
      const amend = args.amend === true;
      if (amend && snapshot.head === undefined) throw new GitError(t("There's no commit to amend."));
      const files = snapshot.status.entries.filter((entry) => this.selection(entry.path).kind !== "none");
      if (files.length === 0 && !amend) throw new GitError(t("Choose files to commit."));
      await this.unstageAll(snapshot);
      await this.stageFiles(files);
      const message = description === "" ? `${summary}\n` : `${summary}\n\n${description}\n`;
      const trailers = (args.coAuthors ?? []).flatMap((person) => ["--trailer", `${CO_AUTHOR_TOKEN}: ${person.name} <${person.email}>`]);
      await withTempFile(message, async (path) => {
        if (trailers.length > 0) await this.git.run(["interpret-trailers", "--in-place", ...trailers, path], { action: t("Couldn't add co-authors") });
        await this.git.run(["commit", "-F", path, ...(amend ? ["--amend"] : [])], { action: t("Couldn't commit") });
      });
      this.committed = (await this.git.run(["rev-parse", "HEAD"])).trim();
      for (const [path, selection] of this.selections) if (selection.kind === "partial") this.selections.set(path, NONE);
    }, { action: "commit" });
  }

  private async unstageAll(snapshot: Snapshot): Promise<void> {
    if (snapshot.status.oid === undefined) await this.git.run(["read-tree", "--empty"], { action: t("Couldn't clear the index") });
    else await this.git.run(["reset", "-q", "--", "."], { okCodes: [0, 1], action: t("Couldn't reset the index") });
  }

  private async stageFiles(files: readonly StatusEntry[]): Promise<void> {
    const normal: string[] = [];
    const removed: string[] = [];
    const partial: StatusEntry[] = [];
    for (const file of files) {
      if (this.selection(file.path).kind !== "all") {
        partial.push(file);
        continue;
      }
      normal.push(file.path);
      if (file.status === "renamed" && file.oldPath !== undefined) removed.push(file.oldPath);
      else if (file.status === "deleted") removed.push(file.path);
    }
    await this.updateIndex(normal, ["--add", "--remove", "--replace"]);
    await this.updateIndex(removed, ["--remove", "--force-remove"]);
    for (const file of partial) await this.applyToIndex(file);
  }

  private async updateIndex(paths: readonly string[], flags: readonly string[]): Promise<void> {
    for (let start = 0; start < paths.length; start += PATH_CHUNK) {
      await this.git.run(["update-index", ...flags, "--", ...paths.slice(start, start + PATH_CHUNK)], { action: t("Couldn't stage files") });
    }
  }

  private async applyToIndex(file: StatusEntry): Promise<void> {
    const selection = this.selection(file.path);
    if (selection.kind !== "partial") return;
    let base: "head" | "index" = "head";
    if (file.status === "renamed" && file.oldPath !== undefined) {
      await this.git.run(["add", "--update", "--", file.oldPath], { action: t("Couldn't stage files") });
      const tree = (await this.git.run(["ls-tree", "HEAD", "--", file.oldPath])).split("\t", 1)[0] ?? "";
      const [mode = "", , oid = ""] = tree.split(" ");
      await this.git.run(["update-index", "--add", "--cacheinfo", `${mode},${oid},${file.path}`], { action: t("Couldn't stage files") });
      base = "index";
    }
    const diff = await this.workingDiff(file, base);
    if (diff.version !== selection.version) {
      this.selections.set(file.path, NONE);
      throw new GitError(t("{path} changed in the meantime. Choose again.", { path: file.path }));
    }
    const patch = formatPatch(file.path, isNewFile(file.status), diff, (id) => selection.included.has(id));
    if (patch === null) return;
    await withTempFile(patch, (path) => this.git.run(["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", path], { action: t("Couldn't stage the selected lines") }));
  }

  undoCommit(): Promise<GitCommitMessage> {
    return this.exclusive(t("Undoing commit…"), async () => {
      const snapshot = this.requireSnapshot();
      const head = snapshot.head;
      if (head === undefined || snapshot.headPushed) throw new GitError(t("A commit that's already pushed can't be undone."));
      if (snapshot.operation !== undefined) throw new GitError(t("Resolve the conflicts first."));
      if (head.parents.length === 0) await this.git.run(["update-ref", "-d", "HEAD"], { action: t("Couldn't undo the commit") });
      else await this.git.run(["reset", "--soft", "HEAD^"], { action: t("Couldn't undo the commit") });
      this.committed = undefined;
      return commitMessage(head);
    });
  }

  discard(paths: readonly string[]): Promise<void> {
    return this.exclusive(t("Discarding changes…"), async () => {
      const snapshot = this.requireSnapshot();
      const entries = paths.map((path) => this.entry(path));
      const reset: string[] = [];
      const checkout: string[] = [];
      const uncache: string[] = [];
      for (const entry of entries) {
        if (entry.status !== "deleted" && !entry.submodule) {
          const absolute = join(this.root, entry.path);
          if ((await stat(absolute).catch(() => undefined)) !== undefined) await this.moveToTrash(absolute);
        }
        if (entry.status === "untracked") continue;
        if (entry.status === "added") {
          uncache.push(entry.path);
          continue;
        }
        reset.push(entry.path);
        if ((entry.status === "renamed" || entry.status === "copied") && entry.oldPath !== undefined) {
          reset.push(entry.oldPath);
          checkout.push(entry.oldPath);
          if (entry.status === "renamed") continue;
        }
        if (entry.status === "copied") continue;
        checkout.push(entry.path);
      }
      for (let start = 0; start < uncache.length; start += PATH_CHUNK) {
        await this.git.run(["rm", "--cached", "-q", "--ignore-unmatch", "--", ...uncache.slice(start, start + PATH_CHUNK)], { action: t("Couldn't discard changes") });
      }
      if (snapshot.status.oid !== undefined) {
        for (let start = 0; start < reset.length; start += PATH_CHUNK) {
          await this.git.run(["reset", "-q", "HEAD", "--", ...reset.slice(start, start + PATH_CHUNK)], { okCodes: [0, 1], action: t("Couldn't discard changes") });
        }
        for (let start = 0; start < checkout.length; start += PATH_CHUNK) {
          await this.git.run(["checkout", "HEAD", "--", ...checkout.slice(start, start + PATH_CHUNK)], { action: t("Couldn't discard changes") });
        }
      }
      for (const path of paths) this.selections.delete(path);
    });
  }

  discardLines(path: string, version: string, lines: readonly number[]): Promise<void> {
    return this.exclusive(t("Discarding lines…"), async () => {
      const entry = this.entry(path);
      const diff = await this.workingDiff(entry);
      if (diff.version !== version) throw new GitError(t("The file changed in the meantime. Choose again."));
      const chosen = new Set(lines);
      const patch = formatDiscardPatch(path, diff, (id) => chosen.has(id));
      if (patch === null) return;
      await withTempFile(patch, (file) => this.git.run(["apply", "--unidiff-zero", "--whitespace=nowarn", file], { action: t("Couldn't discard lines") }));
      this.selections.delete(path);
    });
  }

  ignore(path: string): Promise<void> {
    return this.exclusive(undefined, async () => {
      const file = join(this.root, ".gitignore");
      const existing = await readFile(file, "utf8").catch(() => "");
      const line = path.replace(/^([#!])/, "\\$1").replace(/ +$/, (spaces) => spaces.replace(/ /g, "\\ "));
      await appendFile(file, `${existing === "" || existing.endsWith("\n") ? "" : "\n"}${line}\n`, "utf8");
      this.selections.delete(path);
    });
  }

  fetch(options: { quiet?: boolean } = {}): Promise<void> {
    return this.exclusive(options.quiet === true ? undefined : t("Fetching…"), async () => {
      const remote = this.remoteFor();
      await this.git.run(["fetch", "--prune", "--", remote], { network: true, action: t("Couldn't fetch") });
    }, { action: "fetch" });
  }

  pull(): Promise<GitActionReply> {
    return this.exclusive(t("Pulling…"), async () => {
      const snapshot = this.requireSnapshot();
      if (snapshot.status.branch === undefined) throw new GitError(t("Can't pull while not on a branch."));
      if (snapshot.status.ahead === undefined) throw new GitError(t("There's no upstream branch."));
      const ff = await this.git.optional(["config", "--get", "pull.ff"]) === undefined ? ["--ff"] : [];
      const result = await this.git.raw(["pull", ...ff, "--recurse-submodules"], { network: true });
      if (result.exitCode === 0) return {};
      if (/CONFLICT/.test(result.stdout + result.stderr)) return { message: t("Pulling caused conflicts. Resolve them, then continue.") };
      throw new GitError(gitFailure(result, t("Couldn't pull")), result);
    });
  }

  push(options: { force?: boolean } = {}): Promise<void> {
    return this.exclusive(options.force === true ? t("Force pushing…") : t("Pushing…"), async () => {
      const snapshot = this.requireSnapshot();
      const branch = snapshot.status.branch;
      if (branch === undefined) throw new GitError(t("Can't push while not on a branch."));
      if (snapshot.status.oid === undefined) throw new GitError(t("Make the first commit before pushing."));
      const upstream = snapshot.status.ahead === undefined || snapshot.status.upstream === undefined ? undefined : splitRemoteBranch(snapshot.status.upstream);
      const force = options.force === true ? ["--force-with-lease"] : [];
      const tags = [...this.tagsToPush].map((tag) => `refs/tags/${tag}`);
      if (upstream === undefined) {
        await this.git.run(["push", "--set-upstream", ...force, "--", this.remoteFor(), branch, ...tags], { network: true, action: t("Couldn't publish the branch") });
      } else {
        await this.git.run(["push", ...force, "--", upstream.remote, `${branch}:${upstream.branch}`, ...tags], { network: true, action: t("Couldn't push") });
      }
      this.tagsToPush.clear();
    });
  }

  private remoteFor(): string {
    const snapshot = this.requireSnapshot();
    const remote = pushRemote(snapshot);
    if (remote === undefined) throw new GitError(t("This repository has no remote."));
    return remote;
  }

  async branches(filter: string): Promise<GitBranchesValue> {
    const refs = await this.refs();
    const snapshot = this.requireSnapshot();
    const reflog = await this.git.optional(["log", "-g", "--format=%gs", "-n", "2500", "HEAD", "--"]) ?? "";
    const current = snapshot.status.branch;
    const defaultBranch = await this.defaultBranch(refs);
    const elsewhere = new Map(snapshot.worktrees.filter((entry) => entry.path !== this.root && entry.branch !== undefined && !entry.prunable)
      .map((entry) => [entry.branch!, { path: entry.path, name: basename(entry.path) }]));
    return {
      groups: branchGroups({
        refs, recent: recentBranchNames(reflog, 10), filter, worktrees: elsewhere,
        ...(current !== undefined ? { current } : {}), ...(defaultBranch !== undefined ? { defaultBranch } : {}),
      }),
      hasChanges: snapshot.status.entries.length > 0,
      ...(current !== undefined ? { current } : {}),
      ...carryLabels(current),
    };
  }

  private async refs(): Promise<RefRecord[]> {
    return parseRefs(await this.git.run(["for-each-ref", ...REF_FORMAT_ARGS, "refs/heads", "refs/remotes"], { action: t("Couldn't read branches") }));
  }

  private async remoteBranch(name: string): Promise<RefRecord> {
    const candidates = (await this.refs()).filter((ref) => ref.fullName.startsWith("refs/remotes/") && ref.shortName.slice(ref.shortName.indexOf("/") + 1) === name);
    const found = candidates.find((ref) => ref.shortName.startsWith("origin/")) ?? candidates[0];
    if (found === undefined) throw new GitError(t("Couldn't find the remote branch."));
    return found;
  }

  private async defaultBranch(refs: readonly RefRecord[]): Promise<string | undefined> {
    const head = (await this.git.optional(["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]))?.trim();
    if (head !== undefined && head.startsWith("origin/")) return head.slice("origin/".length);
    const names = new Set(refs.map((ref) => ref.fullName));
    for (const name of ["main", "master"]) if (names.has(`refs/heads/${name}`) || names.has(`refs/remotes/origin/${name}`)) return name;
    return undefined;
  }

  checkout(args: GitCheckoutArgs): Promise<void> {
    return this.exclusive(t("Switching to {branch}…", { branch: args.branch }), async () => {
      const snapshot = this.settledSnapshot();
      if (args.branch === snapshot.status.branch && args.remote !== true) return;
      const stashed = await this.leaveChanges(snapshot, args.changes);
      try {
        if (args.remote === true) {
          const remote = await this.remoteBranch(args.branch);
          await this.git.run(["checkout", "-b", args.branch, "--track", remote.shortName], { action: t("Couldn't switch branches") });
        } else {
          await this.git.run(["checkout", args.branch, "--"], { action: t("Couldn't switch branches") });
        }
      } catch (error) {
        if (stashed) await this.git.run(["stash", "pop", "--quiet"]).catch(() => undefined);
        throw error;
      }
      this.selections.clear();
    });
  }

  createBranch(args: GitCreateBranchArgs): Promise<void> {
    return this.exclusive(t("Creating {name}…", { name: args.name }), async () => {
      const snapshot = this.requireSnapshot();
      await this.git.run(["check-ref-format", "--branch", args.name], { action: t("Couldn't create the branch") });
      const stashed = await this.leaveChanges(snapshot, args.changes);
      try {
        await this.git.run(["checkout", "-b", args.name, ...(args.from !== undefined ? [args.from] : [])], { action: t("Couldn't create the branch") });
      } catch (error) {
        if (stashed) await this.git.run(["stash", "pop", "--quiet"]).catch(() => undefined);
        throw error;
      }
    });
  }

  private async leaveChanges(snapshot: Snapshot, changes: "stash" | "bring" | undefined): Promise<boolean> {
    if (changes !== "stash" || snapshot.status.entries.length === 0) return false;
    const branch = snapshot.status.branch;
    if (branch === undefined) throw new GitError(t("Can't stash changes while not on a branch."));
    if (snapshot.stash !== undefined) throw new GitError(t("{branch} already has stashed changes. Restore or discard them first.", { branch }));
    await this.createStash(snapshot, branch);
    return true;
  }

  renameBranch(name: string, next: string): Promise<void> {
    return this.exclusive(undefined, async () => {
      await this.git.run(["check-ref-format", "--branch", next], { action: t("Couldn't rename the branch") });
      await this.git.run(["branch", "-m", "--", name, next], { action: t("Couldn't rename the branch") });
    });
  }

  deleteBranch(name: string, remote: boolean): Promise<void> {
    return this.exclusive(t("Deleting {name}…", { name }), async () => {
      const snapshot = this.requireSnapshot();
      if (name === snapshot.status.branch) throw new GitError(t("You can't delete the current branch. Switch to another branch first."));
      const upstream = (await this.refs()).find((ref) => ref.fullName === `refs/heads/${name}`)?.upstream;
      await this.git.run(["branch", "-D", "--", name], { action: t("Couldn't delete the branch") });
      const target = upstream === undefined ? undefined : splitRemoteBranch(upstream);
      if (remote && target !== undefined) {
        await this.git.run(["push", "--", target.remote, `:refs/heads/${target.branch}`], { network: true, action: t("Couldn't delete the remote branch") });
      }
    });
  }

  merge(branch: string, remote = false): Promise<GitActionReply> {
    return this.exclusive(t("Merging {branch}…", { branch }), async () => {
      const snapshot = this.settledSnapshot();
      const target = remote ? (await this.remoteBranch(branch)).shortName : branch;
      if (target.startsWith("-")) throw new GitError(t("Couldn't find the branch to merge."));
      const result = await this.git.raw(["merge", "--no-edit", target]);
      const output = result.stdout + result.stderr;
      if (result.exitCode === 0) return { message: /Already up to date/i.test(output) ? t("Already up to date.") : t("Merged {branch}.", { branch }) };
      if (/CONFLICT/.test(output)) return { message: t("There are conflicts. Resolve them, then commit the merge.") };
      throw new GitError(gitFailure(result, t("Couldn't merge")), result);
    });
  }

  revert(sha: string): Promise<GitActionReply> {
    return this.exclusive(t("Reverting commit…"), async () => {
      this.settledSnapshot();
      const commit = await requireCommit(this.git, sha);
      const result = await this.git.raw(["revert", "--no-edit", ...(commit.parents.length > 1 ? ["-m", "1"] : []), commit.sha]);
      if (result.exitCode === 0) return { message: t("Created a commit that reverts {shortSha}.", { shortSha: commit.shortSha }) };
      if (/CONFLICT|could not revert/i.test(result.stdout + result.stderr)) return { message: t("Reverting caused conflicts. Resolve them, then continue.") };
      throw new GitError(gitFailure(result, t("Couldn't revert")), result);
    });
  }

  resolveConflict(path: string, side: "ours" | "theirs"): Promise<void> {
    return this.exclusive(undefined, async () => {
      const result = await this.git.raw(["checkout", `--${side}`, "--", path]);
      if (result.exitCode === 0) await this.git.run(["add", "--", path], { action: t("Couldn't resolve the conflict") });
      else await this.git.run(["rm", "-q", "--", path], { action: t("Couldn't resolve the conflict") });
    });
  }

  continueConflict(): Promise<GitActionReply> {
    return this.exclusive(t("Continuing…"), async () => {
      const snapshot = this.requireSnapshot();
      const operation = snapshot.operation;
      if (operation === undefined) return {};
      const unresolved = snapshot.status.entries.filter((entry) => entry.status === "conflicted" && snapshot.markers.get(entry.path) !== 0);
      if (unresolved.length > 0) {
        const paths = unresolved.map((entry) => entry.path).join(", ");
        throw new GitError(t("Some files still have conflicts: {paths}", { paths }));
      }
      const conflicted = snapshot.status.entries.filter((entry) => entry.status === "conflicted").map((entry) => entry.path);
      await this.git.run(["add", "-u", "--", "."], { action: t("Couldn't stage changes") });
      await this.updateIndex(conflicted, ["--add", "--remove", "--replace"]);
      if (operation.kind === "merge" || operation.kind === "revert") {
        await this.git.run(["commit", "--no-edit", "--cleanup=strip"], { action: t("Couldn't commit") });
        return {};
      }
      const sequence = operation.kind === "rebase" ? "rebase" : "cherry-pick";
      if (operation.kind === "cherryPick" && (await this.git.raw(["diff", "--cached", "--quiet"])).exitCode === 0) {
        await this.git.run(["commit", "--allow-empty", "--no-edit", "--cleanup=strip"], { action: t("Couldn't commit") });
        if (!existsSync(join(snapshot.gitDir, "sequencer"))) return {};
      }
      const result = await this.git.raw([sequence, "--continue"]);
      if (result.exitCode === 0) return {};
      if (await this.readOperation() !== undefined) return { message: t("The next commit has conflicts too. Resolve them, then continue.") };
      throw new GitError(gitFailure(result, operation.kind === "rebase" ? t("Couldn't continue the rebase") : t("Couldn't continue the cherry-pick")), result);
    });
  }

  abortConflict(): Promise<void> {
    return this.exclusive(t("Aborting…"), async () => {
      const operation = this.requireSnapshot().operation;
      if (operation === undefined) return;
      const command = { merge: "merge", rebase: "rebase", cherryPick: "cherry-pick", revert: "revert" }[operation.kind];
      await this.git.run([command, "--abort"], { action: t("Couldn't abort") });
    });
  }

  stash(): Promise<void> {
    return this.exclusive(t("Stashing changes…"), async () => {
      const snapshot = this.requireSnapshot();
      const branch = snapshot.status.branch;
      if (branch === undefined) throw new GitError(t("Can't stash changes while not on a branch."));
      if (snapshot.status.entries.length === 0) throw new GitError(t("There are no changes to stash."));
      if (snapshot.stash !== undefined) throw new GitError(t("{branch} already has stashed changes. Restore or discard them first.", { branch }));
      await this.createStash(snapshot, branch);
      this.selections.clear();
    });
  }

  private async createStash(snapshot: Snapshot, branch: string): Promise<void> {
    await this.updateIndex(snapshot.status.entries.filter((entry) => entry.status === "untracked").map((entry) => entry.path), ["--add"]);
    const result = await this.git.raw(["stash", "push", "-m", `!!GitHub_Desktop<${branch}>`]);
    if (result.exitCode !== 0 && (result.exitCode !== 1 || /^error: /m.test(result.stderr))) {
      throw new GitError(gitFailure(result, t("Couldn't stash changes")), result);
    }
  }

  restoreStash(): Promise<void> {
    return this.exclusive(t("Restoring stashed changes…"), async () => {
      const stash = await this.currentStash();
      await this.git.run(["stash", "pop", "--quiet", stash.name], { action: t("Couldn't restore stashed changes") });
    });
  }

  dropStash(): Promise<void> {
    return this.exclusive(undefined, async () => {
      const stash = await this.currentStash();
      await this.git.run(["stash", "drop", stash.name], { action: t("Couldn't discard stashed changes") });
    });
  }

  private async currentStash(): Promise<StashEntry> {
    const known = this.snapshot?.stash;
    const found = known === undefined ? undefined : (await readStashes(this.git)).find((entry) => entry.sha === known.sha);
    if (found === undefined) throw new GitError(t("Couldn't find the stashed changes."));
    return found;
  }

  private cleanupPlan(): Promise<CleanupPlan> {
    const snapshot = this.requireSnapshot();
    const remote = pushRemote(snapshot);
    return readCleanup(this.git, {
      worktrees: snapshot.worktrees, now: this.now(), lock: this.worktreeLock, shorten: (path) => this.shorten(path),
      ...(snapshot.status.branch !== undefined ? { current: snapshot.status.branch } : {}),
      ...(remote !== undefined ? { remote } : {}),
      ...(snapshot.fetchedAt !== undefined ? { fetchedAt: snapshot.fetchedAt } : {}),
    });
  }

  async cleanup(): Promise<GitCleanupValue> {
    return (await this.cleanupPlan()).value;
  }

  deleteBranches(args: GitCleanupBranchesArgs): Promise<GitActionReply> {
    return this.exclusive(t("Cleaning up branches…"), async () => {
      const plan = await this.cleanupPlan();
      const confirmed = new Set(args.force ?? []);
      const deleted: string[] = [];
      const failed: string[] = [];
      for (const name of [...new Set(args.names)]) {
        const candidate = plan.deletable.get(name);
        if (candidate === undefined) {
          failed.push(t("{name} (no longer a cleanup candidate)", { name }));
          continue;
        }
        if (candidate.force && !confirmed.has(name)) {
          failed.push(t("{name} (unmerged branches need separate confirmation)", { name }));
          continue;
        }
        let result = await this.git.raw(["branch", candidate.force ? "-D" : "-d", "--", name]);
        if (result.exitCode !== 0 && !candidate.force && /not fully merged/i.test(result.stderr)) result = await this.git.raw(["branch", "-D", "--", name]);
        if (result.exitCode === 0) deleted.push(name);
        else failed.push(`${name}(${gitFailure(result)})`);
      }
      const failures = failed.join(", ");
      if (deleted.length === 0) throw new GitError(t("Couldn't delete branches: {failures}", { failures }));
      return {
        message: [
          t("Deleted {deletedCount, plural, one {# branch} other {# branches}}.", { deletedCount: deleted.length }),
          ...(failed.length > 0 ? [t("Not deleted: {failures}", { failures })] : []),
        ].join(" "),
      };
    });
  }

  dropStashes(shas: readonly string[]): Promise<GitActionReply> {
    return this.exclusive(t("Discarding stashed changes…"), async () => {
      let dropped = 0;
      let missing = 0;
      for (const sha of [...new Set(shas)]) {
        const found = (await readAllStashes(this.git)).find((entry) => entry.sha === sha);
        if (found === undefined) {
          missing += 1;
          continue;
        }
        await this.git.run(["stash", "drop", found.name], { action: t("Couldn't discard stashed changes") });
        dropped += 1;
      }
      if (dropped === 0) throw new GitError(t("Couldn't find the selected stashes. Refresh the list."));
      return {
        message: (missing > 0 ? t("Discarded {dropped, plural, one {# stash} other {# stashes}}. Skipped {missing} that no longer exist.", { dropped, missing }) : t("Discarded {dropped, plural, one {# stash} other {# stashes}}.", { dropped })),
      };
    });
  }

  sync(): Promise<Pick<GitPullAllRow, "status" | "label" | "detail">> {
    return this.exclusive(undefined, async () => {
      await this.read();
      const before = this.snapshot;
      if (before === undefined) return { status: "failed", label: t("Couldn't read"), detail: this.error ?? t("Couldn't read the repository.") };
      const remote = pushRemote(before);
      if (remote === undefined) return { status: "skipped", label: t("Skipped"), detail: t("No remote.") };
      const fetched = await this.git.raw(["fetch", "--prune", "--", remote], { network: true });
      if (fetched.exitCode !== 0) return { status: "failed", label: t("Couldn't fetch"), detail: gitFailure(fetched) };
      await this.read();
      const snapshot = this.snapshot ?? before;
      const { status } = snapshot;
      const skipped = (detail: string) => ({ status: "skipped" as const, label: t("Fetched only"), detail });
      const branch = status.branch;
      if (branch === undefined) return skipped(t("Not on a branch (detached HEAD)."));
      if (snapshot.operation !== undefined) return skipped(t("A merge or rebase is in progress."));
      if (status.ahead === undefined || status.upstream === undefined) return skipped(t("{branch} has no upstream branch.", { branch }));
      if (status.entries.length > 0) return skipped(t("{entriesCount, plural, one {# uncommitted change} other {# uncommitted changes}}.", { entriesCount: status.entries.length }));
      const ahead = status.ahead;
      const behind = status.behind ?? 0;
      if (behind === 0) return { status: "current", label: t("Up to date"), detail: ahead > 0 ? t("{branch} · {ahead, plural, one {# unpushed commit} other {# unpushed commits}}", { branch, ahead }) : branch };
      if (ahead > 0) return skipped(t("{branch} has diverged from {upstream} (↑{ahead} ↓{behind}), so it can't be fast-forwarded.", { branch, upstream: status.upstream, ahead, behind }));
      const pulled = await this.git.raw(["pull", "--ff-only"], { network: true });
      if (pulled.exitCode !== 0) return { status: "failed", label: t("Couldn't pull"), detail: gitFailure(pulled) };
      return { status: "updated", label: t("Pulled {behind, plural, one {# commit} other {# commits}}", { behind }), detail: `${branch} ← ${status.upstream}` };
    });
  }

  async history(skip: number): Promise<GitHistoryValue> {
    return readHistory(this.git, this.requireSnapshot(), skip, this.tagsToPush);
  }

  async coAuthorCandidates(query: string): Promise<GitIdentity[]> {
    return coAuthorCandidates(this.git, this.requireSnapshot(), query);
  }

  async commitDetail(sha: string): Promise<GitCommitDetailValue> {
    return commitDetail(this.git, this.requireSnapshot(), sha);
  }

  async commitRange(shas: readonly string[]): Promise<GitCommitRangeValue> {
    return commitRange(this.git, shas);
  }

  reset(sha: string): Promise<void> {
    return this.exclusive(t("Resetting to commit…"), async () => {
      this.settledSnapshot();
      const commit = await requireCommit(this.git, sha);
      await this.git.run(["reset", "--mixed", "-q", commit.sha, "--"], { action: t("Couldn't reset to the commit") });
      this.selections.clear();
      this.committed = undefined;
    });
  }

  checkoutCommit(sha: string): Promise<void> {
    return this.exclusive(t("Checking out {sha}…", { sha: sha.slice(0, 7) }), async () => {
      const snapshot = this.settledSnapshot();
      const commit = await requireCommit(this.git, sha);
      if (commit.sha === snapshot.status.oid) return;
      await this.git.run(["checkout", "--detach", commit.sha], { action: t("Couldn't check out the commit") });
      this.selections.clear();
    });
  }

  cherryPick(args: GitCherryPickArgs): Promise<GitActionReply> {
    const target = args.branch.trim();
    return this.exclusive(t("Cherry-picking {shasCount, plural, one {# commit} other {# commits}} to {target}…", { shasCount: args.shas.length, target }), async () => {
      const snapshot = this.settledSnapshot();
      if (args.create !== true && args.remote !== true && target === snapshot.status.branch) {
        throw new GitError(t("You can't cherry-pick onto the current branch. Choose another branch."));
      }
      const commits = (await historyOrder(this.git, args.shas)).reverse();
      let start: string | undefined;
      if (args.create === true) {
        await this.git.run(["check-ref-format", "--branch", target], { action: t("Couldn't create the branch") });
        start = await this.defaultStart();
        if (start === undefined) throw new GitError(t("Couldn't find a default branch to start the new branch from."));
      }
      const stashed = await this.setAside(snapshot, args.changes, CHERRY_PICK);
      try {
        if (start !== undefined) await this.git.run(["checkout", "--no-track", "-b", target, start], { action: t("Couldn't create the branch") });
        else if (args.remote === true) {
          const remote = await this.remoteBranch(target);
          await this.git.run(["checkout", "-b", target, "--track", remote.shortName], { action: t("Couldn't switch branches") });
        } else await this.git.run(["checkout", target, "--"], { action: t("Couldn't switch branches") });
      } catch (error) {
        if (stashed) await this.git.run(["stash", "pop", "--quiet"]).catch(() => undefined);
        throw error;
      }
      this.selections.clear();
      const result = await this.git.raw(["cherry-pick", ...commits.map((commit) => commit.sha), "--empty=keep", "-m", "1"]);
      if (result.exitCode === 0) return { message: t("Cherry-picked {commitsCount, plural, one {# commit} other {# commits}} to {target}.", { commitsCount: commits.length, target }) };
      if (await this.readOperation() !== undefined) return { message: t("Cherry-picking to {target} caused conflicts. Resolve them, then continue.", { target }) };
      throw new GitError(gitFailure(result, t("Couldn't cherry-pick")), result);
    });
  }

  reorder(args: GitReorderArgs): Promise<GitActionReply> {
    return this.exclusive(t("Reordering {shasCount, plural, one {# commit} other {# commits}}…", { shasCount: args.shas.length }), async () => {
      const range = await this.rewriteRange([...args.shas, ...(args.before !== undefined ? [args.before] : [])], REORDER);
      const moving = new Set(args.shas.map(range.resolve));
      const before = args.before === undefined ? undefined : range.resolve(args.before);
      if (before !== undefined && moving.has(before)) return {};
      const lines = reorderTodo(range.commits, moving, before);
      if (unchanged(range.commits, lines)) return {};
      return this.rebaseInteractive(todoText(lines), range.base, args.changes, {
        what: REORDER, done: t("Reordered {shasCount, plural, one {# commit} other {# commits}}.", { shasCount: args.shas.length }),
      });
    });
  }

  async squashMessage(shas: readonly string[], onto: string): Promise<GitCommitMessage> {
    const commits = await historyOrder(this.git, [...shas, onto]);
    const target = commits.find((commit) => commit.sha.startsWith(onto));
    if (target === undefined) throw new GitError(t("Couldn't find the commit to squash onto."));
    return squashMessage(commits.filter((commit) => commit !== target), target);
  }

  squash(args: GitSquashArgs): Promise<GitActionReply> {
    const count = args.shas.length + 1;
    return this.exclusive(t("Squashing {count, plural, one {# commit} other {# commits}}…", { count }), async () => {
      const summary = args.summary.trim();
      if (summary === "") throw new GitError(t("Enter a summary."));
      const range = await this.rewriteRange([...args.shas, args.onto], SQUASH);
      const lines = squashTodo(range.commits, new Set(args.shas.map(range.resolve)), range.resolve(args.onto));
      const description = args.description.trim();
      const trailers = (args.coAuthors ?? []).flatMap((person) => ["--trailer", `${CO_AUTHOR_TOKEN}: ${person.name} <${person.email}>`]);
      return withTempFile(description === "" ? `${summary}\n` : `${summary}\n\n${description}\n`, async (message) => {
        if (trailers.length > 0) await this.git.run(["interpret-trailers", "--in-place", ...trailers, message], { action: t("Couldn't add co-authors") });
        return this.rebaseInteractive(todoText(lines), range.base, args.changes, {
          what: SQUASH, done: t("Squashed {count} commits into one.", { count }), message,
        });
      });
    });
  }

  private async rewriteRange(shas: readonly string[], what: RewriteWhat): Promise<{
    base?: string; commits: { sha: string; summary: string }[];
    resolve: (sha: string) => string;
  }> {
    const snapshot = this.settledSnapshot();
    if (snapshot.status.branch === undefined) throw new GitError(what.offBranch());
    const oldest = (await historyOrder(this.git, shas)).at(-1)!;
    const base = oldest.parents[0];
    const range = base === undefined ? ["HEAD"] : [`${base}..HEAD`];
    const merges = (await this.git.optional(["rev-list", "--merges", "-n", "1", ...range, "--"]))?.trim();
    if (merges !== undefined && merges !== "") {
      throw new GitError(what.mergeInRange());
    }
    const output = await this.git.run(["log", "--reverse", "--no-show-signature", "-z", "--format=%H%x00%s", ...range, "--"], { action: t("Couldn't read history") });
    const fields = output.split("\0").map((field) => field.replace(/^\n/, ""));
    const commits: { sha: string; summary: string }[] = [];
    for (let index = 0; index + 1 < fields.length; index += 2) if (fields[index] !== "") commits.push({ sha: fields[index]!, summary: fields[index + 1]! });
    const resolve = (sha: string) => commits.find((commit) => commit.sha.startsWith(sha))?.sha ?? sha;
    return { ...(base !== undefined ? { base } : {}), commits, resolve };
  }

  private async rebaseInteractive(
    todo: string, base: string | undefined, changes: "stash" | undefined, options: { what: RewriteWhat; done: string; message?: string },
  ): Promise<GitActionReply> {
    const stashed = await this.setAside(this.requireSnapshot(), changes, options.what);
    return withTempFile(todo, async (path) => {
      const result = await this.git.raw(["rebase", "-i", base ?? "--root"], {
        environment: { GIT_SEQUENCE_EDITOR: `cat "${path}" >`, ...(options.message !== undefined ? { GIT_EDITOR: `cat "${options.message}" >` } : {}) },
      });
      this.committed = undefined;
      if (result.exitCode === 0) return { message: options.done };
      if (await this.readOperation() !== undefined) return { message: t("Rebasing caused conflicts. Resolve them, then continue.") };
      if (stashed) await this.git.run(["stash", "pop", "--quiet"]).catch(() => undefined);
      throw new GitError(gitFailure(result, t("Couldn't rebase")), result);
    });
  }

  private async setAside(snapshot: Snapshot, changes: "stash" | undefined, what: RewriteWhat): Promise<boolean> {
    if (snapshot.status.entries.length === 0) return false;
    if (changes !== "stash") throw new GitError(what.uncommitted());
    const stashed = await this.leaveChanges(snapshot, "stash");
    this.selections.clear();
    return stashed;
  }

  private async defaultStart(): Promise<string | undefined> {
    const refs = await this.refs();
    const name = await this.defaultBranch(refs);
    if (name === undefined) return undefined;
    if (refs.some((ref) => ref.fullName === `refs/heads/${name}`)) return name;
    return refs.some((ref) => ref.fullName === `refs/remotes/origin/${name}`) ? `origin/${name}` : undefined;
  }

  createTag(name: string, sha: string): Promise<void> {
    return this.exclusive(undefined, async () => {
      if ((await this.git.raw(["check-ref-format", `refs/tags/${name}`])).exitCode !== 0) throw new GitError(t("The tag name has characters that aren't allowed."));
      await this.git.run(["tag", "-a", "-m", "", "--", name, sha], { action: t("Couldn't create the tag") });
      this.tagsToPush.add(name);
    });
  }

  deleteTag(name: string): Promise<void> {
    return this.exclusive(undefined, async () => {
      await this.git.run(["tag", "-d", "--", name], { action: t("Couldn't delete the tag") });
      this.tagsToPush.delete(name);
    });
  }

  private async planWorktree(args: GitAddWorktreeArgs): Promise<{
    name: string; branch: string; parent: string; path: string; local: boolean; remote?: RefRecord; hint: string; blocked?: string;
  }> {
    const name = args.name.trim();
    const branch = args.branch?.trim() || sanitizedRefName(name);
    const parent = args.parent ?? this.worktreeHome().path;
    const path = join(parent, name);
    const base = { name, branch, parent, path, local: false };
    if (!validFolderName(name)) return { ...base, hint: "", blocked: name === "" ? t("Enter a name.") : t("The worktree name has characters that aren't allowed.") };
    if (branch === "" || (await this.git.raw(["check-ref-format", "--branch", branch])).exitCode !== 0) {
      return { ...base, hint: "", blocked: t("The branch name has characters that aren't allowed.") };
    }
    if (existsSync(path)) return { ...base, hint: "", blocked: t("A folder already exists there. Choose another name.") };
    const refs = await this.refs();
    if (refs.some((ref) => ref.fullName === `refs/heads/${branch}`)) {
      const user = this.snapshot?.worktrees.find((entry) => entry.branch === branch && !entry.prunable);
      if (user !== undefined) return { ...base, local: true, hint: "", blocked: t("{branch} is in use by the {path} worktree, so it can't be checked out.", { branch, path: basename(user.path) }) };
      return { ...base, local: true, hint: t("Checks out the existing branch {branch}.", { branch }) };
    }
    const remotes = refs.filter((ref) => ref.fullName.startsWith("refs/remotes/") && ref.shortName.slice(ref.shortName.indexOf("/") + 1) === branch);
    const remote = remotes.find((ref) => ref.shortName.startsWith("origin/")) ?? remotes[0];
    if (remote !== undefined) return { ...base, remote, hint: t("Creates {branch} tracking the remote branch {shortName}.", { branch, shortName: remote.shortName }) };
    return { ...base, hint: t("Creates a new branch {branch} from the current HEAD.", { branch }) };
  }

  async previewWorktree(args: GitAddWorktreeArgs): Promise<GitWorktreePreview> {
    const plan = await this.planWorktree(args);
    return { branch: plan.branch, location: this.shorten(plan.path), hint: plan.hint, ...(plan.blocked !== undefined ? { blocked: plan.blocked } : {}) };
  }

  addWorktree(args: GitAddWorktreeArgs): Promise<string> {
    return this.exclusive(t("Creating worktree {name}…", { name: args.name.trim() }), async () => {
      const plan = await this.planWorktree(args);
      if (plan.blocked !== undefined) throw new GitError(plan.blocked);
      if (args.parent === undefined) await excludeWorktreeFolder(this.git.process, this.mainRoot);
      await mkdir(plan.parent, { recursive: true });
      const command = plan.local ? ["worktree", "add", "--", plan.path, plan.branch]
        : plan.remote !== undefined ? ["worktree", "add", "--track", "-b", plan.branch, "--", plan.path, plan.remote.shortName]
        : ["worktree", "add", "-b", plan.branch, "--", plan.path];
      await this.git.run(command, { action: t("Couldn't create the worktree") });
      return realpath(plan.path).catch(() => plan.path);
    });
  }

  removeWorktree(path: string, force: boolean): Promise<void> {
    return this.exclusive(t("Removing worktree {path}…", { path: basename(path) }), async () => {
      if (path === this.root) throw new GitError(t("Switch to another worktree before removing this one."));
      const entry = this.requireWorktree(path);
      if (entry.prunable) {
        await this.git.run(["worktree", "prune"], { action: t("Couldn't prune worktrees") });
        return;
      }
      await this.git.run(["worktree", "remove", ...(force ? ["--force"] : []), path], { action: t("Couldn't remove the worktree") });
    });
  }

  moveWorktree(path: string, name: string): Promise<string> {
    const next = name.trim();
    return this.exclusive(t("Renaming {path}…", { path: basename(path) }), async () => {
      if (!validFolderName(next)) throw new GitError(t("The worktree name has characters that aren't allowed."));
      const entry = this.requireWorktree(path);
      if (entry.main) throw new GitError(t("The main worktree can't be moved."));
      const target = join(dirname(path), next);
      if (existsSync(target)) throw new GitError(t("A folder already exists there. Choose another name."));
      await this.git.run(["worktree", "move", path, target], { action: t("Couldn't move the worktree") });
      return realpath(target).catch(() => target);
    });
  }

  pruneWorktrees(): Promise<void> {
    return this.exclusive(undefined, async () => {
      await this.git.run(["worktree", "prune"], { action: t("Couldn't prune worktrees") });
    });
  }

  private requireWorktree(path: string): WorktreeEntry {
    const entry = this.requireSnapshot().worktrees.find((candidate) => candidate.path === path);
    if (entry === undefined) throw new GitError(t("Couldn't find the worktree. Refresh the list."));
    const locked = entry.main ? undefined : entry.locked ? t("This worktree is locked. Unlock it with git worktree unlock in Terminal first.") : this.worktreeLock(entry.path);
    if (locked !== undefined) throw new GitError(locked);
    return entry;
  }

  private requireSnapshot(): Snapshot {
    if (this.snapshot === undefined) throw new GitError(this.error ?? t("The repository hasn't been read yet."));
    return this.snapshot;
  }

  private settledSnapshot(): Snapshot {
    const snapshot = this.requireSnapshot();
    if (snapshot.operation !== undefined) throw new GitError(t("Resolve the conflicts first."));
    return snapshot;
  }
}

function commitMessage(commit: LogCommit): GitCommitMessage {
  return {
    summary: commit.summary, description: withoutCoAuthors(commit.body, commit.coAuthors),
    ...(commit.coAuthors.length > 0 ? { coAuthors: commit.coAuthors.map((person) => identity(person.name, person.email)) } : {}),
  };
}
