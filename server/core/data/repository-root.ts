import { readFileSync, statSync } from "node:fs";
import { dirname, isAbsolute, join, resolve, sep } from "node:path";

const WORKTREE_MARK = `${sep}.git${sep}worktrees${sep}`;

export function mainRepositoryRoot(directory: string): string | undefined {
  const found = findDotGit(directory);
  if (found === undefined) return undefined;
  return found.kind === "directory" ? found.checkout : worktreeOrigin(found.path, found.checkout) ?? found.checkout;
}

export function currentBranch(directory: string): string | undefined {
  const found = findDotGit(directory);
  if (found === undefined) return undefined;
  return branchOf(found.kind === "directory" ? found.path : worktreeGitDir(found.path, found.checkout));
}

function findDotGit(directory: string): { path: string; kind: "file" | "directory"; checkout: string } | undefined {
  let current = resolve(directory);
  for (;;) {
    const path = join(current, ".git");
    const kind = entryKind(path);
    if (kind !== undefined) return { path, kind, checkout: current };
    const parent = dirname(current);
    if (parent === current) return undefined;
    current = parent;
  }
}

function entryKind(path: string): "file" | "directory" | undefined {
  try {
    const stats = statSync(path);
    return stats.isDirectory() ? "directory" : stats.isFile() ? "file" : undefined;
  } catch {
    return undefined;
  }
}

function worktreeOrigin(dotGitFile: string, checkout: string): string | undefined {
  const gitdir = worktreeGitDir(dotGitFile, checkout);
  if (gitdir === undefined) return undefined;
  const index = gitdir.lastIndexOf(WORKTREE_MARK);
  return index === -1 ? undefined : gitdir.slice(0, index);
}

function worktreeGitDir(dotGitFile: string, checkout: string): string | undefined {
  try {
    const raw = /^gitdir:\s*(.+)$/m.exec(readFileSync(dotGitFile, "utf8"))?.[1]?.trim();
    if (raw === undefined || raw === "") return undefined;
    return isAbsolute(raw) ? raw : resolve(checkout, raw);
  } catch {
    return undefined;
  }
}

function branchOf(gitDir: string | undefined): string | undefined {
  if (gitDir === undefined) return undefined;
  try {
    const head = readFileSync(join(gitDir, "HEAD"), "utf8").trim();
    return /^ref:\s*refs\/heads\/(.+)$/.exec(head)?.[1];
  } catch {
    return undefined;
  }
}
