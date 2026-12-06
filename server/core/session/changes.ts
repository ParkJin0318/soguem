import { open, readdir, realpath, stat, writeFile } from "node:fs/promises";
import { isAbsolute, join, relative, sep } from "node:path";
import {
  SessionChangesParser, fileTree, type ChangedFile, type ChangesScope, type ChangesScopeOption, type DiffSection, type ReviewComment,
  type SessionChangesState, type SessionFile, type SessionFileSaveReply, type SessionFileTree,
} from "../../../shared/session/session-changes.ts";
import type { DiffLine } from "../../../shared/session/tool-presentation.ts";
import { succeeded, type ProcessRunning } from "../data/process-runner.ts";
import { newID } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";

interface Snapshot {
  stamp: string;
  files: ChangedFile[];
  sections: Map<string, DiffSection>;
  untracked: Set<string>;
  scopeOptions: ChangesScopeOption[];
  uncommitted: number;
  branch?: string;
}

interface Entry {
  cwd: string;
  origin: Promise<{ root: string; base: string } | undefined>;
  scope: ChangesScope;
  watchers: Set<string>;
  snapshot: Snapshot | undefined;
  comments: ReviewComment[];
  timer: ReturnType<typeof setTimeout> | undefined;
  running: Promise<void> | undefined;
  again: boolean;
}

const EMPTY: SessionChangesState = { available: false, files: [], added: 0, removed: 0, stamp: "", comments: [] };

const TREE_FILES = 5_000;
const TREE_DEPTH = 4;
const SKIPPED_DIRECTORIES = new Set([".git", "node_modules", ".gradle", "build", "dist", ".build", "DerivedData", ".next"]);

const LISTED_COMMITS = 30;

const COUNTED_BYTES = 256 * 1024;
const VIEWED_BYTES = 1024 * 1024;
const MAX_UNTRACKED = 200;
const GIT_TIMEOUT = 20;

export interface SessionChangesInit {
  runner: ProcessRunning;
  publish: (sessionID: string, state: SessionChangesState) => void;
  debounceMs?: number;
}

export class SessionChanges {
  private readonly runner: ProcessRunning;
  private readonly publish: (sessionID: string, state: SessionChangesState) => void;
  private readonly debounceMs: number;
  private readonly entries = new Map<string, Entry>();

  constructor(init: SessionChangesInit) {
    this.runner = init.runner;
    this.publish = init.publish;
    this.debounceMs = init.debounceMs ?? 500;
  }

  track(sessionID: string, cwd: string): void {
    if (this.entries.has(sessionID)) return;
    this.entries.set(sessionID, {
      cwd, origin: this.origin(cwd), scope: "base", watchers: new Set(), snapshot: undefined, comments: [], timer: undefined, running: undefined, again: false,
    });
  }

  retain(sessionIDs: ReadonlySet<string>): void {
    for (const [sessionID, entry] of this.entries) {
      if (sessionIDs.has(sessionID)) continue;
      if (entry.timer !== undefined) clearTimeout(entry.timer);
      this.entries.delete(sessionID);
    }
  }

  watch(sessionID: string, viewer: string, on: boolean): void {
    const entry = this.entries.get(sessionID);
    if (entry === undefined) return;
    if (on) entry.watchers.add(viewer);
    else entry.watchers.delete(viewer);
    if (on) void this.refresh(sessionID);
  }

  setScope(sessionID: string, scope: ChangesScope): void {
    const entry = this.entries.get(sessionID);
    if (entry === undefined || entry.scope === scope) return;
    entry.scope = scope;
    void this.refresh(sessionID);
  }

  touch(sessionID: string): void {
    const entry = this.entries.get(sessionID);
    if (entry === undefined || entry.watchers.size === 0) return;
    if (entry.timer !== undefined) clearTimeout(entry.timer);
    entry.timer = setTimeout(() => {
      entry.timer = undefined;
      void this.refresh(sessionID);
    }, this.debounceMs);
  }

  state(sessionID: string): SessionChangesState {
    const entry = this.entries.get(sessionID);
    if (entry === undefined) return EMPTY;
    const snapshot = entry.snapshot;
    if (snapshot === undefined) return { ...EMPTY, comments: entry.comments, scope: entry.scope };
    return {
      available: true, files: snapshot.files, stamp: snapshot.stamp, comments: entry.comments,
      added: snapshot.files.reduce((total, file) => total + file.added, 0),
      removed: snapshot.files.reduce((total, file) => total + file.removed, 0),
      scope: entry.scope, scopeOptions: snapshot.scopeOptions, uncommitted: snapshot.uncommitted,
      ...(snapshot.branch !== undefined ? { branch: snapshot.branch } : {}),
    };
  }

  async refresh(sessionID: string): Promise<void> {
    const entry = this.entries.get(sessionID);
    if (entry === undefined) return;
    if (entry.running !== undefined) {
      entry.again = true;
      return entry.running;
    }
    entry.running = (async () => {
      try {
        do {
          entry.again = false;
          const snapshot = await this.read(entry);
          if (this.entries.get(sessionID) !== entry) return;
          entry.snapshot = snapshot;
          this.publish(sessionID, this.state(sessionID));
        } while (entry.again);
      } finally {
        entry.running = undefined;
      }
    })();
    return entry.running;
  }

  async fileDiff(sessionID: string, path: string): Promise<DiffLine[] | null> {
    const entry = this.entries.get(sessionID);
    const snapshot = entry?.snapshot;
    if (entry === undefined || snapshot === undefined) return null;
    const section = snapshot.sections.get(path);
    if (section !== undefined) return SessionChangesParser.lines(section.raw);
    if (!snapshot.untracked.has(path)) return null;
    const origin = await entry.origin;
    if (origin === undefined) return null;
    const file = await readCapped(join(origin.root, path), VIEWED_BYTES);
    return file === undefined || file.isBinary ? [] : SessionChangesParser.linesOfNewFile(file.content);
  }

  async file(sessionID: string, path: string): Promise<SessionFile> {
    const { resolved, home } = await this.resolveInSession(sessionID, path);
    const file = await readCapped(resolved, VIEWED_BYTES);
    if (file === undefined) throw new Error(t("Couldn't read the file."));
    const stats = await stat(resolved);
    return { path: relative(home, resolved), ...file, stamp: fileStamp(stats) };
  }

  async saveFile(sessionID: string, path: string, content: string, options: { baseStamp?: string; force?: boolean } = {}): Promise<SessionFileSaveReply> {
    const { resolved } = await this.resolveInSession(sessionID, path);
    const before = await stat(resolved);
    if (options.force !== true && options.baseStamp !== undefined && fileStamp(before) !== options.baseStamp) return { conflict: true };
    await writeFile(resolved, content, "utf8");
    this.touch(sessionID);
    return { stamp: fileStamp(await stat(resolved)) };
  }

  async fileTree(sessionID: string): Promise<SessionFileTree> {
    const entry = this.entries.get(sessionID);
    if (entry === undefined) throw new Error(t("Couldn't find the session."));
    const origin = await entry.origin;
    if (origin !== undefined) {
      const listed = (await this.git(origin.root, ["ls-files", "--cached", "--others", "--exclude-standard", "-z"]) ?? "")
        .split("\0").filter((name) => name !== "");
      const unique = [...new Set(listed)];
      return { nodes: fileTree(unique.slice(0, TREE_FILES)), truncated: unique.length > TREE_FILES };
    }
    const found: string[] = [];
    const walk = async (relativeDir: string, depth: number): Promise<void> => {
      if (depth > TREE_DEPTH || found.length >= TREE_FILES) return;
      const entries = await readdir(join(entry.cwd, relativeDir), { withFileTypes: true }).catch(() => []);
      for (const child of entries) {
        if (found.length >= TREE_FILES) return;
        const childPath = relativeDir === "" ? child.name : `${relativeDir}/${child.name}`;
        if (child.isDirectory()) {
          if (!SKIPPED_DIRECTORIES.has(child.name)) await walk(childPath, depth + 1);
        } else if (child.isFile()) {
          found.push(childPath);
        }
      }
    };
    await walk("", 1);
    return { nodes: fileTree(found), truncated: found.length >= TREE_FILES };
  }

  private async resolveInSession(sessionID: string, path: string): Promise<{ resolved: string; home: string }> {
    const entry = this.entries.get(sessionID);
    if (entry === undefined) throw new Error(t("Couldn't find the session."));
    const origin = await entry.origin;
    const roots = [entry.cwd, ...(origin !== undefined ? [origin.root] : [])];
    const absolute = isAbsolute(path) ? path : join(origin?.root ?? entry.cwd, path);
    let resolved: string;
    try {
      resolved = await realpath(absolute);
    } catch {
      throw new Error(t("Couldn't find the file."));
    }
    const realRoots = await Promise.all(roots.map((root) => realpath(root).catch(() => root)));
    const home = realRoots.find((root) => resolved === root || resolved.startsWith(root + sep));
    if (home === undefined) throw new Error(t("Files outside the session folder aren't opened."));
    return { resolved, home };
  }

  addComment(sessionID: string, input: Omit<ReviewComment, "id">): void {
    const entry = this.entries.get(sessionID);
    const text = input.text.trim();
    if (entry === undefined || text === "") return;
    entry.comments = [...entry.comments, { ...input, text, id: newID() }];
    this.publish(sessionID, this.state(sessionID));
  }

  editComment(sessionID: string, commentID: string, text: string): void {
    const entry = this.entries.get(sessionID);
    const trimmed = text.trim();
    if (entry === undefined) return;
    entry.comments = trimmed === ""
      ? entry.comments.filter((comment) => comment.id !== commentID)
      : entry.comments.map((comment) => (comment.id === commentID ? { ...comment, text: trimmed } : comment));
    this.publish(sessionID, this.state(sessionID));
  }

  removeComment(sessionID: string, commentID: string): void {
    this.editComment(sessionID, commentID, "");
  }

  takeComments(sessionID: string): ReviewComment[] {
    const entry = this.entries.get(sessionID);
    if (entry === undefined || entry.comments.length === 0) return [];
    const taken = entry.comments;
    entry.comments = [];
    this.publish(sessionID, this.state(sessionID));
    return taken;
  }

  private async git(cwd: string, args: string[]): Promise<string | undefined> {
    try {
      const result = await this.runner.run("git", ["-c", "core.quotepath=false", ...args], { currentDirectory: cwd, timeout: GIT_TIMEOUT });
      return succeeded(result) ? result.stdout : undefined;
    } catch {
      return undefined;
    }
  }

  private async origin(cwd: string): Promise<{ root: string; base: string } | undefined> {
    const root = (await this.git(cwd, ["rev-parse", "--show-toplevel"]))?.trim();
    const base = (await this.git(cwd, ["rev-parse", "HEAD"]))?.trim();
    return root === undefined || root === "" || base === undefined || base === "" ? undefined : { root, base };
  }

  private async baseRef(root: string): Promise<string | undefined> {
    const head = (await this.git(root, ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]))?.trim();
    for (const candidate of [head, "origin/main", "origin/master"]) {
      if (candidate === undefined || candidate === "") continue;
      if ((await this.git(root, ["rev-parse", "--verify", "--quiet", `${candidate}^{commit}`])) !== undefined) return candidate;
    }
    return undefined;
  }

  private async branch(root: string): Promise<string | undefined> {
    const name = (await this.git(root, ["rev-parse", "--abbrev-ref", "HEAD"]))?.trim();
    return name === undefined || name === "" || name === "HEAD" ? undefined : name;
  }

  private async read(entry: Entry): Promise<Snapshot | undefined> {
    const origin = await entry.origin;
    if (origin === undefined) return undefined;
    const baseRef = await this.baseRef(origin.root);
    const mergeBase = baseRef === undefined ? undefined : (await this.git(origin.root, ["merge-base", baseRef, "HEAD"]))?.trim();
    const base = mergeBase !== undefined && mergeBase !== "" ? mergeBase : origin.base;
    const scope = entry.scope;
    const target = scope === "base" ? [base] : scope === "uncommitted" ? ["HEAD"] : [`${scope.slice("commit:".length)}^!`];
    const diff = await this.git(origin.root, ["diff", "--no-color", "--no-ext-diff", "-M", ...target]);
    if (diff === undefined) return undefined;
    const others = scope.startsWith("commit:") ? "" : await this.git(origin.root, ["ls-files", "--others", "--exclude-standard", "-z"]) ?? "";
    const log = await this.git(origin.root, ["log", "--format=%H%x09%s", "-n", String(LISTED_COMMITS), `${base}..HEAD`]) ?? "";
    const commits = log.split("\n").filter((line) => line.includes("\t")).map((line) => {
      const [sha = "", subject = ""] = line.split("\t");
      return { sha, subject };
    });
    const status = await this.git(origin.root, ["status", "--porcelain"]) ?? "";
    const branch = await this.branch(origin.root);
    const scopeOptions: ChangesScopeOption[] = [
      { value: "base", label: baseRef === undefined ? t("Everything since the session started") : t("Everything since {baseRef}", { baseRef }) },
      { value: "uncommitted", label: t("Uncommitted") },
      ...commits.map((commit): ChangesScopeOption => ({ value: `commit:${commit.sha}`, label: `${commit.sha.slice(0, 7)} ${commit.subject}` })),
    ];
    const sections = new Map<string, DiffSection>();
    for (const section of SessionChangesParser.sections(diff)) sections.set(section.file.path, section);
    const untracked = new Set<string>();
    const files: ChangedFile[] = [...sections.values()].map((section) => section.file);
    const marks: string[] = [];
    for (const path of others.split("\0").filter((name) => name !== "").slice(0, MAX_UNTRACKED)) {
      const absolute = join(origin.root, path);
      const stats = await stat(absolute).catch(() => undefined);
      if (stats === undefined || !stats.isFile()) continue;
      const counted = stats.size <= COUNTED_BYTES ? await readCapped(absolute, COUNTED_BYTES) : undefined;
      const isBinary = counted?.isBinary ?? false;
      const added = counted === undefined || isBinary ? 0 : SessionChangesParser.linesOfNewFile(counted.content, Number.POSITIVE_INFINITY).length;
      untracked.add(path);
      files.push({ path, status: "untracked", added, removed: 0, isBinary });
      marks.push(`${path}:${stats.size}:${stats.mtimeMs}`);
    }
    return {
      stamp: Bun.hash(`${scope}\0${base}\0${diff}\0${marks.join("\0")}`).toString(36),
      files: SessionChangesParser.sorted(files), sections, untracked,
      scopeOptions, uncommitted: status.split("\n").filter((line) => line.trim() !== "").length,
      ...(branch !== undefined ? { branch } : {}),
    };
  }
}

function fileStamp(stats: { size: number; mtimeMs: number }): string {
  return `${stats.size}:${Math.round(stats.mtimeMs)}`;
}

async function readCapped(path: string, limit: number): Promise<{ content: string; truncated: boolean; isBinary: boolean } | undefined> {
  let handle: Awaited<ReturnType<typeof open>> | undefined;
  try {
    handle = await open(path, "r");
    const size = (await handle.stat()).size;
    const buffer = Buffer.alloc(Math.min(size, limit));
    const { bytesRead } = await handle.read(buffer, 0, buffer.length, 0);
    const bytes = buffer.subarray(0, bytesRead);
    const isBinary = bytes.includes(0);
    return { content: isBinary ? "" : bytes.toString("utf8"), truncated: size > limit, isBinary };
  } catch {
    return undefined;
  } finally {
    await handle?.close();
  }
}
