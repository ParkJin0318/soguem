import { readFile, realpath, stat } from "node:fs/promises";
import { isAbsolute, join } from "node:path";
import { splitRemoteBranch } from "./branches.ts";
import type { GitAt } from "./git-runner.ts";
import { parseIdent, parseRawNumstat, readCommits, type LogCommit } from "./log.ts";
import type { OperationKind } from "./presentation.ts";
import { parseStatus, statusLabel, type StatusSnapshot } from "./status.ts";
import { parseWorktrees, type WorktreeEntry } from "./worktrees.ts";
import { t } from "../../../shared/i18n.ts";

export interface Operation {
  kind: OperationKind;
  theirs?: string;
}

export interface StashEntry {
  name: string;
  sha: string;
  branch: string;
}

export interface Snapshot {
  status: StatusSnapshot;
  marks: Map<string, string>;
  operation?: Operation;
  markers: Map<string, number>;
  stash?: StashEntry;
  stashFiles: { path: string; statusLabel: string }[];
  remotes: string[];
  worktrees: WorktreeEntry[];
  fetchedAt?: Date;
  head?: LogCommit;
  headPushed: boolean;
  author?: { name: string; email: string };
  gitDir: string;
  fetchHead?: string;
  stamp: string;
}

const MARKER_BYTES = 5 * 1024 * 1024;
const MARKED_FILES = 2_000;

const DESKTOP_STASH = /!!GitHub_Desktop<(.+)>$/;

export async function readSnapshot(git: GitAt, previous: Snapshot | undefined): Promise<Snapshot> {
  const [raw, remoteNames, fetchHead, worktrees, ident] = await Promise.all([
    git.run(["--no-optional-locks", "status", "--untracked-files=all", "--branch", "--porcelain=2", "-z"], { action: t("Couldn't read the repository status") }),
    git.optional(["remote"]),
    previous?.fetchHead ?? fetchHeadPath(git),
    readWorktrees(git),
    git.optional(["var", "GIT_AUTHOR_IDENT"]),
  ]);
  const status = parseStatus(raw);
  const gitDir = previous?.gitDir ?? (await git.run(["rev-parse", "--absolute-git-dir"])).trim();
  const marks = new Map<string, string>();
  for (const entry of status.entries.slice(0, MARKED_FILES)) {
    const stats = await stat(join(git.root, entry.path)).catch(() => undefined);
    marks.set(entry.path, stats === undefined ? "-" : `${stats.size}:${Math.round(stats.mtimeMs)}`);
  }
  const operation = await readOperation(git, gitDir);
  const markers = new Map<string, number>();
  for (const entry of status.entries) {
    if (entry.status !== "conflicted") continue;
    const count = await countMarkers(join(git.root, entry.path), entry.code);
    if (count !== undefined) markers.set(entry.path, count);
  }
  const remotes = (remoteNames ?? "").split("\n").map((name) => name.trim()).filter((name) => name !== "");
  const oid = status.oid;
  const branch = status.branch;
  const [fetchedStats, head, headPushed, stash] = await Promise.all([
    fetchHead === undefined ? undefined : stat(fetchHead).catch(() => undefined),
    oid === undefined ? undefined : previous?.head?.sha === oid ? previous.head : readCommits(git, ["-1", oid]).then((commits) => commits[0]),
    oid === undefined || remotes.length === 0 ? false
      : git.optional(["rev-list", "-n", "1", oid, "--not", "--remotes"]).then((output) => output?.trim() === ""),
    branch === undefined ? undefined : readStashes(git).then((entries) => entries.find((entry) => entry.branch === branch)),
  ]);
  const stashFiles = stash === undefined ? [] : previous?.stash?.sha === stash.sha ? previous.stashFiles : await readStashFiles(git, stash.sha);
  const author = parseIdent(ident ?? "");
  const stamp = Bun.hash([
    raw, [...marks].join(";"), JSON.stringify(operation ?? null), [...markers].join(";"), stash?.sha ?? "",
  ].join("\0")).toString(36);
  return {
    status, marks, markers, remotes, headPushed, stashFiles, stamp, worktrees, gitDir,
    ...(fetchHead !== undefined ? { fetchHead } : {}),
    ...(operation !== undefined ? { operation } : {}),
    ...(stash !== undefined ? { stash } : {}),
    ...(fetchedStats !== undefined ? { fetchedAt: fetchedStats.mtime } : {}),
    ...(head !== undefined ? { head } : {}),
    ...(author !== undefined ? { author } : {}),
  };
}

export async function readOperation(git: GitAt, gitDir: string | undefined): Promise<Operation | undefined> {
  if (gitDir === undefined) return undefined;
  const has = async (name: string) => (await stat(join(gitDir, name)).catch(() => undefined)) !== undefined;
  const text = async (name: string) => (await readFile(join(gitDir, name), "utf8").catch(() => "")).trim();
  if (await has("rebase-merge") || await has("rebase-apply")) {
    const onto = await text("rebase-merge/onto") || await text("rebase-apply/onto");
    const name = onto === "" ? undefined : (await git.optional(["name-rev", "--name-only", "--no-undefined", onto]))?.trim();
    return { kind: "rebase", ...(name !== undefined && name !== "" ? { theirs: name.replace(/^remotes\//, "") } : {}) };
  }
  if (await has("MERGE_HEAD")) {
    const message = await text("MERGE_MSG");
    const match = /^Merge (?:remote-tracking )?branch '([^']+)'/.exec(message);
    return { kind: "merge", ...(match !== null ? { theirs: match[1]! } : {}) };
  }
  if (await has("CHERRY_PICK_HEAD")) return { kind: "cherryPick", theirs: (await text("CHERRY_PICK_HEAD")).slice(0, 7) };
  if (await has("REVERT_HEAD")) return { kind: "revert", theirs: (await text("REVERT_HEAD")).slice(0, 7) };
  return undefined;
}

export async function readStashes(git: GitAt): Promise<StashEntry[]> {
  const output = await git.optional(["log", "-g", "-z", "--format=%gD%x00%H%x00%gs", "refs/stash", "--"]);
  if (output === undefined) return [];
  const records = output.split("\0");
  const entries: StashEntry[] = [];
  for (let index = 0; index + 3 <= records.length; index += 3) {
    const name = records[index]!.trim();
    const sha = records[index + 1]!.trim();
    const branch = DESKTOP_STASH.exec(records[index + 2]!.trim())?.[1];
    if (name !== "" && branch !== undefined) entries.push({ name, sha, branch });
  }
  return entries;
}

async function fetchHeadPath(git: GitAt): Promise<string | undefined> {
  const path = (await git.optional(["rev-parse", "--git-path", "FETCH_HEAD"]))?.trim();
  if (path === undefined || path === "") return undefined;
  return isAbsolute(path) ? path : join(git.root, path);
}

async function readStashFiles(git: GitAt, sha: string): Promise<{ path: string; statusLabel: string }[]> {
  const output = await git.optional(["log", sha, "-m", "-1", "--first-parent", "--raw", "--numstat", "-z", "--format=format:", "--"]);
  return parseRawNumstat(output ?? "").map((file) => ({ path: file.path, statusLabel: statusLabel(file.status) }));
}

async function readWorktrees(git: GitAt): Promise<WorktreeEntry[]> {
  const output = await git.optional(["worktree", "list", "--porcelain", "-z"]);
  const entries = parseWorktrees(output ?? "").filter((entry) => !entry.bare);
  return Promise.all(entries.map(async (entry) => ({ ...entry, path: entry.prunable ? entry.path : await realpath(entry.path).catch(() => entry.path) })));
}

async function countMarkers(path: string, code: string): Promise<number | undefined> {
  if (code === "DD" || code === "UD" || code === "DU") return undefined;
  const stats = await stat(path).catch(() => undefined);
  if (stats === undefined || stats.size > MARKER_BYTES) return undefined;
  const text = await readFile(path, "utf8").catch(() => undefined);
  if (text === undefined) return undefined;
  return text.split("\n").filter((line) => line.startsWith("<<<<<<< ")).length;
}

export function pushRemote(snapshot: Snapshot): string | undefined {
  const upstream = snapshot.status.upstream === undefined ? undefined : splitRemoteBranch(snapshot.status.upstream);
  if (upstream !== undefined && snapshot.remotes.includes(upstream.remote)) return upstream.remote;
  return snapshot.remotes.includes("origin") ? "origin" : snapshot.remotes[0];
}
