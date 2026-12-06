import { appendFileSync, constants, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { gitOutput } from "../../data/git-output.ts";
import type { ProcessRunning } from "../../data/process-runner.ts";

const LOCKFILES = ["package-lock.json", "bun.lock", "bun.lockb", "yarn.lock", "pnpm-lock.yaml"] as const;
const NEVER_COPIED = new Set([".claude/settings.local.json"]);
const MAX_FILES = 2_000;

const TIMEOUT = 120;

const git = (runner: ProcessRunning, directory: string, args: string[]): Promise<string | undefined> => gitOutput(runner, directory, args, TIMEOUT);

const CHECK_BATCH = 200;

function nulList(output: string | undefined): string[] {
  return (output ?? "").split("\0").filter((entry) => entry !== "");
}

function copyInto(repoRoot: string, worktree: string, relative: string): void {
  const source = join(repoRoot, relative);
  const target = join(worktree, relative);
  try {
    if (existsSync(target) || !statSync(source).isFile()) return;
    mkdirSync(dirname(target), { recursive: true });
    copyFileSync(source, target, constants.COPYFILE_FICLONE);
  } catch {
  }
}

async function includedFiles(runner: ProcessRunning, repoRoot: string): Promise<string[]> {
  if (!existsSync(join(repoRoot, ".worktreeinclude"))) return [];
  const matched = nulList(await git(runner, repoRoot, ["ls-files", "--others", "--ignored", "--exclude-from=.worktreeinclude", "-z"])).slice(0, MAX_FILES);
  const ignored: string[] = [];
  for (let start = 0; start < matched.length; start += CHECK_BATCH) {
    const output = await git(runner, repoRoot, ["-c", "core.quotepath=false", "check-ignore", "--", ...matched.slice(start, start + CHECK_BATCH)]);
    ignored.push(...(output ?? "").split("\n").filter((line) => line !== ""));
  }
  return ignored;
}

async function cloneInto(runner: ProcessRunning, repoRoot: string, worktree: string, relative: string): Promise<void> {
  const target = join(worktree, relative);
  if (existsSync(target)) return;
  try {
    mkdirSync(dirname(target), { recursive: true });
    await runner.run("cp", ["-c", "-R", join(repoRoot, relative), target], { timeout: 300 });
  } catch {
  }
}

async function claudeLocalEntries(runner: ProcessRunning, repoRoot: string): Promise<string[]> {
  if (!existsSync(join(repoRoot, ".claude"))) return [];
  const entries = nulList(await git(runner, repoRoot, ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z", "--", ".claude"]));
  const expanded = entries.flatMap((path) => path !== ".claude/" ? [path] : readdirSync(join(repoRoot, ".claude"), { withFileTypes: true })
    .map((entry) => `.claude/${entry.name}${entry.isDirectory() ? "/" : ""}`));
  return expanded.filter((path) => !path.startsWith(".claude/worktrees/") && !NEVER_COPIED.has(path));
}

async function seedNodeModules(runner: ProcessRunning, repoRoot: string, worktree: string): Promise<void> {
  const source = join(repoRoot, "node_modules");
  const target = join(worktree, "node_modules");
  if (!existsSync(source) || existsSync(target)) return;
  const same = LOCKFILES.some((name) => {
    try {
      return existsSync(join(worktree, name)) && readFileSync(join(repoRoot, name)).equals(readFileSync(join(worktree, name)));
    } catch {
      return false;
    }
  });
  if (!same) return;
  try {
    await runner.run("cp", ["-c", "-R", source, target], { timeout: 300 });
  } catch {
  }
}

export async function seedWorktree(runner: ProcessRunning, repoRoot: string, worktree: string): Promise<void> {
  for (const path of await claudeLocalEntries(runner, repoRoot)) {
    if (path.endsWith("/")) await cloneInto(runner, repoRoot, worktree, path.slice(0, -1));
    else copyInto(repoRoot, worktree, path);
  }
  for (const path of await includedFiles(runner, repoRoot)) {
    if (NEVER_COPIED.has(path)) continue;
    copyInto(repoRoot, worktree, path);
  }
  await seedNodeModules(runner, repoRoot, worktree);
}

export async function excludeWorktreeFolder(runner: ProcessRunning, repoRoot: string, pattern = "/.claude/worktrees/"): Promise<void> {
  const common = (await git(runner, repoRoot, ["rev-parse", "--path-format=absolute", "--git-common-dir"]))?.trim();
  if (common === undefined || common === "") return;
  const path = join(common, "info", "exclude");
  try {
    const current = existsSync(path) ? readFileSync(path, "utf8") : "";
    if (current.split("\n").some((line) => line.trim() === pattern)) return;
    mkdirSync(dirname(path), { recursive: true });
    appendFileSync(path, `${current === "" || current.endsWith("\n") ? "" : "\n"}${pattern}\n`);
  } catch {
  }
}
