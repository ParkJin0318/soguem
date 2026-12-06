import { describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { GitWorktreeManager, ProcessError, ShellProcessRunner, type ProcessResult, type ProcessRunning } from "../../worktree/git-worktree-manager.ts";

class GitRunner implements ProcessRunning {
  commands: string[][] = [];

  async run(executable: string, args: string[]): Promise<ProcessResult> {
    this.commands.push([executable, ...args]);
    return { exitCode: 0, stdout: "", stderr: "" };
  }
}

const git = async (cwd: string, ...args: string[]): Promise<string> => {
  const result = await new ShellProcessRunner().run("git", ["-C", cwd, ...args], { timeout: 60 });
  if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`);
  return result.stdout.trim();
};

describe("GitWorktreeManager", () => {
  test("prepareAt 은 고른 ref 에서 분리된 worktree 를 만들고, 있으면 git 을 다시 부르지 않는다. remove 는 지운다", async () => {
    const sandbox = realpathSync(mkdtempSync(join(tmpdir(), "wt-real-")));
    try {
      const repo = join(sandbox, "repo");
      mkdirSync(repo);
      const identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
      await git(repo, "init", "-q", "-b", "main");
      writeFileSync(join(repo, "a.txt"), "1");
      await git(repo, "add", ".");
      await git(repo, ...identity, "commit", "-q", "-m", "one");
      const head = await git(repo, "rev-parse", "HEAD");

      const worktrees = new GitWorktreeManager({ repoRoot: repo, worktreesRoot: join(sandbox, "worktrees") });
      const path = await worktrees.prepareAt("tab-1", "HEAD");
      expect(path).toBe(join(sandbox, "worktrees", "tab-1"));
      expect(await git(path, "rev-parse", "HEAD")).toBe(head);
      expect(await git(path, "rev-parse", "--abbrev-ref", "HEAD")).toBe("HEAD");

      const recorder = new GitRunner();
      const again = new GitWorktreeManager({ repoRoot: repo, worktreesRoot: join(sandbox, "worktrees"), runner: recorder });
      expect(await again.prepareAt("tab-1", "HEAD")).toBe(path);
      expect(recorder.commands).toEqual([]);

      await worktrees.remove(path);
      expect(existsSync(path)).toBe(false);
      await expect(worktrees.remove(join(sandbox, "worktrees", "없음"))).rejects.toBeInstanceOf(ProcessError);
    } finally {
      rmSync(sandbox, { recursive: true, force: true });
    }
  }, 60_000);

  test("worktree add 가 실패하면 stderr 를 담아 launchFailed 로 던진다", async () => {
    const root = join(tmpdir(), `wt-fail-${process.pid}`);
    const failing: ProcessRunning = {
      run: async (_executable, args) =>
        args.includes("add") ? { exitCode: 128, stdout: "", stderr: "fatal: 잠김" } : { exitCode: 0, stdout: "", stderr: "" },
    };
    try {
      const error = await new GitWorktreeManager({ repoRoot: "/repo", worktreesRoot: root, runner: failing }).prepareAt("tab-3", "HEAD").catch((e: unknown) => e);
      expect(error).toBeInstanceOf(ProcessError);
      expect((error as ProcessError).kind).toBe("launchFailed");
      expect((error as ProcessError).message).toBe("git worktree add 실패: fatal: 잠김");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
