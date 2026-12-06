import { mkdtempSync, mkdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { HostServer } from "../../../core/host/host.ts";
import { ShellProcessRunner, type ProcessRunOptions, type ProcessRunning } from "../../../core/data/process-runner.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { GIT_TOPIC, type GitStateValue } from "../../../../shared/protocol/git.ts";
import { GitRunner } from "../git-runner.ts";
import { GitRepository } from "../repository.ts";
import { trashMover } from "../trash.ts";

const ISOLATED: Record<string, string> = {
  GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1",
  GIT_AUTHOR_NAME: "Tester", GIT_AUTHOR_EMAIL: "tester@example.com", GIT_COMMITTER_NAME: "Tester", GIT_COMMITTER_EMAIL: "tester@example.com",
};

export class IsolatedRunner implements ProcessRunning {
  private readonly shell = new ShellProcessRunner();
  run(executable: string, args: string[], options: ProcessRunOptions = {}) {
    return this.shell.run(executable, args, { ...options, environment: { ...options.environment, ...ISOLATED } });
  }
}

const folders: string[] = [];

export function cleanup(): void {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
}

export function temp(prefix: string): string {
  const folder = realpathSync(mkdtempSync(join(tmpdir(), prefix)));
  folders.push(folder);
  return folder;
}

export function sh(cwd: string, ...args: string[]): string {
  const result = Bun.spawnSync(["git", ...args], { cwd, env: { ...process.env, ...ISOLATED }, stdin: "ignore" });
  if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr.toString()}`);
  return result.stdout.toString();
}

export function repo(files: Record<string, string> = { "a.txt": "one\ntwo\nthree\n" }): string {
  const root = temp("soguem-git-repo-");
  sh(root, "init", "-q", "-b", "main");
  sh(root, "config", "commit.gpgsign", "false");
  for (const [path, content] of Object.entries(files)) write(root, path, content);
  sh(root, "add", "-A");
  sh(root, "commit", "-q", "-m", "first");
  return root;
}

export function write(root: string, path: string, content: string): void {
  const absolute = join(root, path);
  mkdirSync(join(absolute, ".."), { recursive: true });
  writeFileSync(absolute, content);
}

export function open(root: string, home = temp("soguem-git-home-")) {
  let changes = 0;
  const repository = new GitRepository({
    root, git: new GitRunner(new IsolatedRunner()), moveToTrash: trashMover(home), onChange: () => { changes += 1; },
  });
  return { repository, home, changes: () => changes, value: () => repository.value(root, "repo")! };
}

export class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();
  publish(topic: string, value: unknown): void { this.published.push({ topic, value: structuredClone(value) }); }
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
  state(): GitStateValue { return this.published.findLast((entry) => entry.topic === GIT_TOPIC)?.value as GitStateValue; }
  run(name: string, args: unknown = {}): Promise<unknown> { return Promise.resolve(this.intents.get(name)!(args)); }
}

