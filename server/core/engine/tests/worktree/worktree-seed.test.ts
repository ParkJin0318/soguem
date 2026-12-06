import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ShellProcessRunner } from "../../../data/process-runner.ts";
import { excludeWorktreeFolder, seedWorktree } from "../../worktree/worktree-seed.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

const runner = new ShellProcessRunner();

async function git(cwd: string, ...args: string[]): Promise<void> {
  const result = await runner.run("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", ...args], { currentDirectory: cwd });
  if (result.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${result.stderr}`);
}

describe("seedWorktree", () => {
  test("포함 패턴의 무시된 파일·.claude 의 개인 파일·node_modules 를 채우고 settings.local.json 은 옮기지 않는다", async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "worktree-seed-")));
    roots.push(root);
    const repo = join(root, "repo");
    mkdirSync(join(repo, ".claude"), { recursive: true });
    mkdirSync(join(repo, "node_modules", "left-pad"), { recursive: true });
    await git(root, "init", "-q", "repo");
    writeFileSync(join(repo, ".gitignore"), ".env\n.env.example.local\n.claude/local.md\n.claude/settings.local.json\nnode_modules/\nbuild/\n");
    writeFileSync(join(repo, ".worktreeinclude"), ".env\nREADME.md\n");
    writeFileSync(join(repo, "README.md"), "추적 파일\n");
    writeFileSync(join(repo, "package-lock.json"), "{\"lockfileVersion\":3}\n");
    await git(repo, "add", "-A");
    await git(repo, "commit", "-q", "-m", "init");
    writeFileSync(join(repo, ".env"), "TOKEN=x\n");
    writeFileSync(join(repo, ".env.example.local"), "not listed\n");
    writeFileSync(join(repo, ".claude", "local.md"), "개인 메모\n");
    writeFileSync(join(repo, ".claude", "settings.local.json"), "{}\n");
    writeFileSync(join(repo, "node_modules", "left-pad", "index.js"), "module.exports = 1;\n");
    const worktree = join(root, "wt");
    await git(repo, "worktree", "add", "-q", "--detach", worktree, "HEAD");

    await seedWorktree(runner, repo, worktree);
    expect(readFileSync(join(worktree, ".env"), "utf8")).toBe("TOKEN=x\n");
    expect(existsSync(join(worktree, ".env.example.local"))).toBe(false);
    expect(readFileSync(join(worktree, ".claude", "local.md"), "utf8")).toBe("개인 메모\n");
    expect(existsSync(join(worktree, ".claude", "settings.local.json"))).toBe(false);
    expect(readFileSync(join(worktree, "node_modules", "left-pad", "index.js"), "utf8")).toBe("module.exports = 1;\n");

    await excludeWorktreeFolder(runner, repo);
    await excludeWorktreeFolder(runner, repo);
    const exclude = readFileSync(join(repo, ".git", "info", "exclude"), "utf8");
    expect(exclude.split("\n").filter((line) => line === "/.claude/worktrees/")).toHaveLength(1);
  });

  test(".claude 의 통째로 무시된 폴더는 파일 수와 무관하게 폴더째 심는다 — 프로젝트 MCP 서버의 node_modules 가 잘리지 않는다", async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "worktree-seed-")));
    roots.push(root);
    const repo = join(root, "repo");
    const server = join(repo, ".claude", "mcp-servers", "api");
    mkdirSync(server, { recursive: true });
    await git(root, "init", "-q", "repo");
    writeFileSync(join(repo, ".gitignore"), ".claude/mcp-servers/**/dist/\n.claude/mcp-servers/**/node_modules/\n");
    writeFileSync(join(server, "index.ts"), "추적 파일\n");
    await git(repo, "add", "-A");
    await git(repo, "commit", "-q", "-m", "init");
    mkdirSync(join(server, "dist"));
    writeFileSync(join(server, "dist", "index.js"), "import \"zod\";\n");
    for (let index = 0; index < 2_001; index += 1) {
      const name = join(server, "node_modules", `pkg-${String(index).padStart(4, "0")}`);
      mkdirSync(name, { recursive: true });
      writeFileSync(join(name, "index.js"), `${index}\n`);
    }
    mkdirSync(join(server, "node_modules", "zod"));
    writeFileSync(join(server, "node_modules", "zod", "index.js"), "export {};\n");
    mkdirSync(join(server, "node_modules", ".bin"));
    symlinkSync("../zod/index.js", join(server, "node_modules", ".bin", "zod"));
    const worktree = join(root, "wt");
    await git(repo, "worktree", "add", "-q", "--detach", worktree, "HEAD");

    await seedWorktree(runner, repo, worktree);
    const copied = join(worktree, ".claude", "mcp-servers", "api");
    expect(readFileSync(join(copied, "dist", "index.js"), "utf8")).toBe("import \"zod\";\n");
    expect(readFileSync(join(copied, "node_modules", "zod", "index.js"), "utf8")).toBe("export {};\n");
    expect(readdirSync(join(copied, "node_modules")).filter((name) => name.startsWith("pkg-"))).toHaveLength(2_001);
    expect(lstatSync(join(copied, "node_modules", ".bin", "zod")).isSymbolicLink()).toBe(true);
  });

  test(".claude 가 통째로 무시돼 한 줄로 접혀도 펼쳐서 심는다 — worktree 자리와 settings.local.json 은 옮기지 않는다", async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "worktree-seed-")));
    roots.push(root);
    const repo = join(root, "repo");
    await git(root, "init", "-q", "repo");
    writeFileSync(join(repo, ".gitignore"), ".claude/\n");
    await git(repo, "add", "-A");
    await git(repo, "commit", "-q", "-m", "init");
    mkdirSync(join(repo, ".claude", "agents"), { recursive: true });
    mkdirSync(join(repo, ".claude", "worktrees", "old"), { recursive: true });
    writeFileSync(join(repo, ".claude", "agents", "a.md"), "에이전트\n");
    writeFileSync(join(repo, ".claude", "worktrees", "old", "file"), "다른 worktree\n");
    writeFileSync(join(repo, ".claude", "settings.local.json"), "{}\n");
    const worktree = join(root, "wt");
    await git(repo, "worktree", "add", "-q", "--detach", worktree, "HEAD");

    await seedWorktree(runner, repo, worktree);
    expect(readFileSync(join(worktree, ".claude", "agents", "a.md"), "utf8")).toBe("에이전트\n");
    expect(existsSync(join(worktree, ".claude", "worktrees"))).toBe(false);
    expect(existsSync(join(worktree, ".claude", "settings.local.json"))).toBe(false);
  });
});
