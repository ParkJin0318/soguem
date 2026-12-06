import { basename } from "node:path";
import type { GitCleanupBranch, GitCleanupBranchGroup, GitCleanupStash, GitCleanupValue, GitCleanupWorktree } from "../../../shared/protocol/git.ts";
import { toISO } from "../../../shared/time.ts";
import type { GitAt } from "./git-runner.ts";
import { sinceLabel } from "./presentation.ts";
import type { WorktreeEntry } from "./worktrees.ts";
import { t } from "../../../shared/i18n.ts";

export const PROTECTED_BRANCH = /^(?:main|master|develop|trunk)$|^releases?(?:[/-]|$)/;

const SEPARATOR = "\x1f";
const BRANCH_FORMAT = `--format=${["%(refname:short)", "%(objectname)", "%(upstream:short)", "%(upstream:track)", "%(committerdate:unix)"].join("%1f")}`;
const STASH_SUBJECT = /^(?:WIP on|On) (.+?): ([\s\S]*)$/;
const DESKTOP_MARK = /^!!GitHub_Desktop<(.+)>$/;

export interface LocalBranch {
  name: string;
  sha: string;
  upstream?: string;
  gone: boolean;
  committedAt: number;
}

export function parseLocalBranches(output: string): LocalBranch[] {
  const branches: LocalBranch[] = [];
  for (const line of output.split("\n")) {
    const [name = "", sha = "", upstream = "", track = "", committed = ""] = line.split(SEPARATOR);
    if (name === "") continue;
    branches.push({ name, sha, gone: track.trim() === "[gone]", committedAt: Number(committed) || 0, ...(upstream !== "" ? { upstream } : {}) });
  }
  return branches;
}

export interface StashRecord {
  name: string;
  sha: string;
  subject: string;
  at: number;
}

export async function readAllStashes(git: GitAt): Promise<StashRecord[]> {
  const output = await git.optional(["log", "-g", "-z", "--format=%gD%x00%H%x00%gs%x00%ct", "refs/stash", "--"]);
  if (output === undefined) return [];
  const records = output.split("\0");
  const stashes: StashRecord[] = [];
  for (let index = 0; index + 4 <= records.length; index += 4) {
    const name = records[index]!.trim();
    const sha = records[index + 1]!.trim();
    if (name === "" || sha === "") continue;
    stashes.push({ name, sha, subject: records[index + 2]!.trim(), at: Number(records[index + 3]!.trim()) || 0 });
  }
  return stashes;
}

export function stashItem(record: StashRecord, current: string | undefined): GitCleanupStash {
  const match = STASH_SUBJECT.exec(record.subject);
  const raw = match?.[2]?.trim() ?? record.subject;
  const where = match?.[1];
  const desktop = DESKTOP_MARK.exec(raw);
  const branch = desktop?.[1] ?? (where === undefined || where === "(no branch)" ? undefined : where);
  const message = desktop !== null ? t("Changes left behind when switching branches")
    : record.subject.startsWith("WIP on ") ? t("Work in progress · {raw}", { raw })
    : raw === "" ? t("No message") : raw;
  return {
    sha: record.sha, name: record.name.replace(/^refs\//, ""), message, at: toISO(new Date(record.at * 1000)), desktop: desktop !== null,
    current: desktop !== null && branch !== undefined && branch === current,
    ...(branch !== undefined ? { branch } : {}),
  };
}

export interface CleanupInput {
  current?: string;
  worktrees: readonly WorktreeEntry[];
  remote?: string;
  fetchedAt?: Date;
  now: Date;
  lock: (path: string) => string | undefined;
  shorten: (path: string) => string;
}

export interface CleanupPlan {
  value: GitCleanupValue;
  deletable: Map<string, { force: boolean }>;
}

export async function readCleanup(git: GitAt, input: CleanupInput): Promise<CleanupPlan> {
  const branches = parseLocalBranches(await git.run(["for-each-ref", BRANCH_FORMAT, "refs/heads"], { action: t("Couldn't read branches") }));
  const base = await resolveBase(git, input, branches);
  const merged = new Set<string>();
  for (const ref of base?.refs ?? []) {
    const output = await git.optional(["for-each-ref", `--merged=${ref}`, "--format=%(refname:short)", "refs/heads"]) ?? "";
    for (const name of output.split("\n")) if (name.trim() !== "") merged.add(name.trim());
  }
  const holders = new Map(input.worktrees.filter((entry) => entry.branch !== undefined).map((entry) => [entry.branch!, entry]));
  const baseName = base?.name;
  const candidates: GitCleanupBranch[] = [];
  const unmerged: GitCleanupBranch[] = [];
  const kept: GitCleanupBranch[] = [];
  const deletable = new Map<string, { force: boolean }>();
  for (const branch of branches) {
    if (branch.name === baseName || PROTECTED_BRANCH.test(branch.name)) continue;
    const isMerged = merged.has(branch.name);
    if (!isMerged && !branch.gone) continue;
    const at = branch.committedAt > 0 ? { at: toISO(new Date(branch.committedAt * 1000)) } : {};
    const holder = holders.get(branch.name);
    const keep = branch.name === input.current ? t("This is the current branch.")
      : holder === undefined ? undefined
      : holder.prunable ? t("Held by the {path} worktree, whose folder is gone. Prune that worktree first.", { path: basename(holder.path) })
      : t("In use by the {path} worktree.", { path: basename(holder.path) });
    if (keep !== undefined) {
      kept.push({ name: branch.name, detail: keep, force: !isMerged, checked: false, kept: true, ...at });
      continue;
    }
    if (isMerged) {
      const detail = branch.gone ? t("{upstream} is gone from the remote.", { upstream: branch.upstream })
        : branch.upstream !== undefined ? t("Tracks {upstream}.", { upstream: branch.upstream }) : t("Local only.");
      candidates.push({ name: branch.name, detail, force: false, checked: true, kept: false, ...at });
      deletable.set(branch.name, { force: false });
      continue;
    }
    const ahead = base === undefined ? undefined
      : Number((await git.optional(["rev-list", "--count", branch.sha, "--not", ...base.refs]))?.trim() ?? Number.NaN);
    const extra = ahead !== undefined && Number.isFinite(ahead) && ahead > 0 ? ahead : undefined;
    const upstream = branch.upstream;
    const detail = extra === undefined
      ? (upstream === undefined ? t("The remote branch is gone from the remote.") : t("{upstream} is gone from the remote.", { upstream }))
      : upstream === undefined
        ? t("The remote branch is gone from the remote · {extra, plural, one {# commit} other {# commits}} not in {baseName}.", { extra, baseName })
        : t("{upstream} is gone from the remote · {extra, plural, one {# commit} other {# commits}} not in {baseName}.", { upstream, extra, baseName });
    unmerged.push({ name: branch.name, detail, force: true, checked: false, kept: false, ...at });
    deletable.set(branch.name, { force: true });
  }
  const byName = (a: GitCleanupBranch, b: GitCleanupBranch) => a.name.localeCompare(b.name);
  const branchGroups: GitCleanupBranchGroup[] = [];
  if (candidates.length > 0) {
    branchGroups.push({
      title: t("Merged into {baseName}", { baseName }),
      detail: t("All their commits are in {baseName}, so deleting them loses nothing.", { baseName }),
      branches: candidates.sort(byName),
    });
  }
  if (unmerged.length > 0) {
    branchGroups.push({
      title: base === undefined ? t("Gone from remote") : t("Gone from remote · Not merged"),
      detail: base === undefined
        ? t("Their upstream branches are gone. Without a default branch, there's no way to tell whether they were merged. Only the ones you check are force-deleted.")
        : t("Their upstream branches are gone, but they have commits that aren't in {baseName}. Squash merges don't show up in the history. Only the ones you check are force-deleted.", { baseName }),
      branches: unmerged.sort(byName),
    });
  }
  if (kept.length > 0) {
    branchGroups.push({ title: t("Kept branches"), detail: t("Merged or gone from the remote, but in use, so they won't be deleted."), branches: kept.sort(byName) });
  }

  const stashes = (await readAllStashes(git)).map((record) => stashItem(record, input.current));
  const worktrees = cleanupWorktrees(input, merged, new Set(branches.filter((branch) => branch.gone).map((branch) => branch.name)), baseName);
  const since = input.fetchedAt === undefined ? undefined : sinceLabel(input.fetchedAt, input.now);
  const fetched = input.remote === undefined ? t({ message: "No remote", context: "git" })
    : since === undefined ? t("Never fetched") : t("Last fetched {since}", { since });
  const protectedNote = "보호 이름(main·master·develop·trunk·release 류)";
  const protectedNoteEn = "protected names (main, master, develop, trunk, release and the like)";
  return {
    deletable,
    value: {
      ...(baseName !== undefined ? { base: baseName } : {}),
      baseLabel: baseName === undefined
        ? t("Couldn't find the default branch · {fetched}", { fetched })
        : t("Compared with {baseName} · {fetched}", { baseName, fetched }),
      canFetch: input.remote !== undefined,
      branchGroups,
      branchNote: baseName === undefined
        ? t("Branches with {protectedNoteEn} aren't listed.", { protectedNoteEn, protectedNote })
        : t("The default branch ({baseName}) and branches with {protectedNoteEn} aren't listed.", { baseName, protectedNoteEn, protectedNote }),
      stashes, worktrees,
      empty: candidates.length === 0 && unmerged.length === 0 && stashes.length === 0 && worktrees.length === 0,
    },
  };
}

function cleanupWorktrees(input: CleanupInput, merged: ReadonlySet<string>, gone: ReadonlySet<string>, base: string | undefined): GitCleanupWorktree[] {
  const items: GitCleanupWorktree[] = [];
  for (const entry of input.worktrees) {
    if (entry.main || entry.bare) continue;
    const common = {
      path: entry.path, name: basename(entry.path), location: input.shorten(entry.path),
      description: entry.branch ?? (entry.head === "" ? "—" : entry.head.slice(0, 7)),
    };
    if (entry.prunable) {
      items.push({ ...common, action: "prune", detail: t("The folder is gone. Only its registration in the repository is pruned.") });
      continue;
    }
    const branch = entry.branch;
    if (branch === undefined || branch === base || PROTECTED_BRANCH.test(branch)) continue;
    const detail = merged.has(branch) ? t("Uses a branch merged into {base}.", { base }) : gone.has(branch) ? t("Uses a branch that's gone from the remote.") : undefined;
    if (detail === undefined) continue;
    const locked = entry.locked ? t("This worktree is locked. Unlock it with git worktree unlock in Terminal first.") : input.lock(entry.path);
    items.push({ ...common, action: "remove", detail, ...(locked !== undefined ? { locked } : {}) });
  }
  return items.sort((a, b) => Number(b.action === "prune") - Number(a.action === "prune") || a.name.localeCompare(b.name));
}

async function resolveBase(git: GitAt, input: CleanupInput, branches: readonly LocalBranch[]): Promise<{ name: string; refs: string[] } | undefined> {
  const local = new Set(branches.map((branch) => branch.name));
  const remote = input.remote;
  const remoteHead = remote === undefined ? undefined : (await git.optional(["symbolic-ref", "--quiet", "--short", `refs/remotes/${remote}/HEAD`]))?.trim();
  const names = [
    remoteHead !== undefined && remote !== undefined && remoteHead.startsWith(`${remote}/`) ? remoteHead.slice(remote.length + 1) : undefined,
    "main", "master",
  ].filter((name): name is string => name !== undefined && name !== "");
  for (const name of [...new Set(names)]) {
    const refs: string[] = [];
    if (local.has(name)) refs.push(`refs/heads/${name}`);
    if (remote !== undefined && await git.optional(["rev-parse", "--verify", "--quiet", `refs/remotes/${remote}/${name}`]) !== undefined) refs.push(`refs/remotes/${remote}/${name}`);
    if (refs.length > 0) return { name, refs };
  }
  return undefined;
}
