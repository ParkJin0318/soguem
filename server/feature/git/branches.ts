import type { GitBranchGroup, GitBranchItem } from "../../../shared/protocol/git.ts";
import { toISO } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";

export interface RefRecord {
  fullName: string;
  shortName: string;
  upstream?: string;
  sha: string;
  committedAt: number;
}

const SEPARATOR = "\x1f";

export const REF_FORMAT_ARGS = [
  `--format=${["%(refname)", "%(refname:short)", "%(upstream:short)", "%(objectname)", "%(symref)", "%(committerdate:unix)"].join("%1f")}`,
];

export function parseRefs(output: string): RefRecord[] {
  const refs: RefRecord[] = [];
  for (const line of output.split("\n")) {
    const [fullName = "", shortName = "", upstream = "", sha = "", symref = "", committed = ""] = line.split(SEPARATOR);
    if (fullName === "" || symref !== "") continue;
    refs.push({ fullName, shortName, sha, committedAt: Number(committed) || 0, ...(upstream !== "" ? { upstream } : {}) });
  }
  return refs;
}

const MOVING = /^checkout: moving from (?:refs\/heads\/)?(.+?) to (?:refs\/heads\/)?(.+?)$/;

export function recentBranchNames(reflog: string, limit: number): string[] {
  const names: string[] = [];
  for (const line of reflog.split("\n")) {
    const match = MOVING.exec(line.trim());
    if (match === null) continue;
    for (const name of [match[2]!, match[1]!]) {
      if (names.includes(name) || /^[0-9a-f]{7,40}$/.test(name)) continue;
      names.push(name);
      if (names.length >= limit) return names;
    }
  }
  return names;
}

export interface BranchListInput {
  refs: RefRecord[];
  current?: string;
  defaultBranch?: string;
  recent: string[];
  filter: string;
  worktrees?: ReadonlyMap<string, { path: string; name: string }>;
}

const RECENT_LIMIT = 5;

export function branchGroups(input: BranchListInput): GitBranchGroup[] {
  const local = input.refs.filter((ref) => ref.fullName.startsWith("refs/heads/"));
  const localNames = new Set(local.map((ref) => ref.shortName));
  const items: GitBranchItem[] = local.map((ref) => {
    const worktree = input.worktrees?.get(ref.shortName);
    return { ...item(ref.shortName, false, ref, input.current), ...(worktree !== undefined ? { worktree } : {}) };
  });
  const tracked = new Set(local.map((ref) => ref.upstream).filter((name) => name !== undefined));
  for (const ref of input.refs) {
    if (!ref.fullName.startsWith("refs/remotes/") || tracked.has(ref.shortName)) continue;
    const name = ref.shortName.slice(ref.shortName.indexOf("/") + 1);
    if (localNames.has(name) || items.some((existing) => existing.remoteOnly && existing.name === name)) continue;
    items.push(item(name, true, ref, input.current));
  }
  const needle = input.filter.trim().toLowerCase();
  const visible = needle === "" ? items : items.filter((branch) => branch.name.toLowerCase().includes(needle));
  const byName = new Map(visible.map((branch) => [branch.name, branch]));
  const used = new Set<string>();
  const take = (name: string | undefined): GitBranchItem[] => {
    if (name === undefined || used.has(name)) return [];
    const found = byName.get(name);
    if (found === undefined) return [];
    used.add(name);
    return [found];
  };
  const groups: GitBranchGroup[] = [];
  const defaults = take(input.defaultBranch);
  if (defaults.length > 0) groups.push({ title: t("Default branch"), branches: defaults });
  const recent = input.recent.filter((name) => name !== input.defaultBranch).slice(0, RECENT_LIMIT).flatMap(take);
  if (recent.length > 0) groups.push({ title: t("Recent branches"), branches: recent });
  const others = [...byName.keys()].sort((a, b) => a.localeCompare(b)).flatMap(take);
  if (others.length > 0) groups.push({ title: t("Other branches"), branches: others });
  return groups;
}

function item(name: string, remoteOnly: boolean, ref: RefRecord, current: string | undefined): GitBranchItem {
  return {
    name, remoteOnly, current: !remoteOnly && name === current,
    ...(ref.committedAt > 0 ? { at: toISO(new Date(ref.committedAt * 1000)) } : {}),
    ...(ref.upstream !== undefined ? { upstream: ref.upstream } : {}),
  };
}

export function splitRemoteBranch(upstream: string): { remote: string; branch: string } | undefined {
  const at = upstream.indexOf("/");
  return at <= 0 ? undefined : { remote: upstream.slice(0, at), branch: upstream.slice(at + 1) };
}
