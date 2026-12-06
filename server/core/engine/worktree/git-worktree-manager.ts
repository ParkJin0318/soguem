import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { ProcessError, ShellProcessRunner, succeeded, type ProcessRunning } from "../../data/process-runner.ts";
import { t } from "../../../../shared/i18n.ts";

export { ProcessError, ShellProcessRunner, type ProcessResult, type ProcessRunOptions, type ProcessRunning } from "../../data/process-runner.ts";

export class GitWorktreeManager {
  readonly repoRoot: string;
  readonly worktreesRoot: string;
  private readonly runner: ProcessRunning;

  constructor(init: { repoRoot: string; worktreesRoot: string; runner?: ProcessRunning }) {
    this.repoRoot = init.repoRoot;
    this.worktreesRoot = init.worktreesRoot;
    this.runner = init.runner ?? new ShellProcessRunner();
  }

  async prepareAt(directoryName: string, ref: string): Promise<string> {
    mkdirSync(this.worktreesRoot, { recursive: true });
    const path = join(this.worktreesRoot, directoryName);
    if (existsSync(path)) return path;
    const result = await this.runner.run(
      "git", ["-C", this.repoRoot, "worktree", "add", "--detach", path, ref], { timeout: 300 });
    if (!succeeded(result)) throw new ProcessError("launchFailed", t("git worktree add failed: {stderr}", { stderr: result.stderr }));
    return path;
  }

  async remove(worktreePath: string): Promise<void> {
    const result = await this.runner.run(
      "git", ["-C", this.repoRoot, "worktree", "remove", "--force", worktreePath], { timeout: 120 });
    if (!succeeded(result)) throw new ProcessError("launchFailed", t("git worktree remove failed: {stderr}", { stderr: result.stderr }));
  }
}
