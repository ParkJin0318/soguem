import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { ensureGitHook, GIT_HOOK_MARK, gitHookScript, pageHook } from "../wiki/hook.ts";
import { runCli } from "../../../../../tools/tests/support/cli.ts";
import { wikiGateway } from "./support/wiki-gateway.ts";
import { cleanupVaults, makeVault, page } from "./support/vault.ts";
import { tempFolders } from "../../../../tests/support/temp.ts";

wikiGateway();

const temp = tempFolders();
afterEach(() => {
  cleanupVaults();
});

function git(cwd: string, ...args: string[]): string {
  const result = spawnSync("git", ["-C", cwd, ...args], { encoding: "utf8" });
  return (result.stdout ?? "").trim();
}

describe("쪽 훅", () => {
  test("vault 밖·위키 쪽이 아닌 파일·없는 파일은 아무것도 하지 않는다", () => {
    const vault = makeVault();
    const outside = join(temp("wiki-hook-out-"), "a.html");
    writeFileSync(outside, "<p>x</p>");
    for (const path of [outside, join(vault.root, "vault.json"), join(vault.root, "wiki", "concepts", "none.html")]) {
      expect(pageHook({ tool_input: { file_path: path } }, { stateDir: temp("wiki-hook-state-") })).toEqual({ code: 0 });
    }
  });

  test("새 규칙 위반은 2, 같은 결과는 말없이, 고치면 남은 것을 개수로 알린다", () => {
    const vault = makeVault();
    const stateDir = temp("wiki-hook-state-");
    const path = join(vault.root, "wiki", "concepts", "hybrid-search.html");
    const good = readFileSync(path, "utf8");
    const event = { session_id: "s", tool_input: { file_path: path } };
    writeFileSync(path, good.replace("<p>", "<p><span>강조</span> 이 문서에서는 배포 절차를 안내합니다. "));
    const first = pageHook(event, { stateDir, today: "2026-10-26" });
    expect(first.code).toBe(2);
    expect(first.stderr).toContain("wiki/concepts/hybrid-search.html verify: 새 결과 error");
    expect(first.stderr).toContain("허용하지 않는 태그 <span>");
    expect(first.stderr).not.toContain("말투");
    expect(pageHook(event, { stateDir, today: "2026-10-26" })).toEqual({ code: 0 });
    writeFileSync(path, good);
    const fixed = pageHook(event, { stateDir, today: "2026-10-26" });
    expect(fixed.code).toBe(0);
    expect(JSON.parse(fixed.stdout!).hookSpecificOutput.additionalContext).toBe("wiki/concepts/hybrid-search.html verify: 새 결과 error 0·warn 0, 앞서 알린 1건(error 0)은 그대로 남았다");
  });

  test("커맨드는 stdin 의 훅 입력을 읽고, 읽을 수 없는 입력이면 0 이다", async () => {
    expect((await runCli(["wiki", "hook", "page", "--stdin"], { stdin: "not json" })).code).toBe(0);
    expect((await runCli(["wiki", "hook", "page", "--stdin"], { stdin: JSON.stringify({ tool_input: { file_path: "/nonexistent/a.html" } }) })).code).toBe(0);
    expect((await runCli(["wiki", "hook", "nope"])).code).toBe(2);
  });
});

describe("커밋 훅", () => {
  function gitVault(): string {
    const vault = makeVault();
    git(vault.root, "init", "-q");
    return vault.root;
  }

  test("vault 의 git 공용 폴더에 깔고, 같으면 그대로 둔다", () => {
    const root = gitVault();
    const installed = ensureGitHook(root);
    expect(installed.state).toBe("installed");
    const path = join(root, ".git", "hooks", "pre-commit");
    expect(readFileSync(path, "utf8")).toBe(gitHookScript());
    expect(readFileSync(path, "utf8")).toContain(GIT_HOOK_MARK);
    expect(ensureGitHook(join(root, "wiki")).state).toBe("current");
  });

  test("vault 가 아니거나 git 이 아니면 깔지 않는다", () => {
    expect(ensureGitHook(temp("wiki-hook-plain-")).state).toBe("not-vault");
    expect(ensureGitHook(makeVault().root).state).toBe("not-git");
  });

  test("core.hooksPath 가 없어진 폴더를 가리키면 걷고, 훅이 든 폴더면 건드리지 않는다", () => {
    const root = gitVault();
    git(root, "config", "core.hooksPath", ".githooks");
    expect(ensureGitHook(root).state).toBe("installed");
    expect(git(root, "config", "--get", "core.hooksPath")).toBe("");
    mkdirSync(join(root, "hooks-elsewhere"));
    writeFileSync(join(root, "hooks-elsewhere", "pre-commit"), "#!/bin/sh\n");
    git(root, "config", "core.hooksPath", "hooks-elsewhere");
    expect(ensureGitHook(root).state).toBe("foreign");
    expect(git(root, "config", "--get", "core.hooksPath")).toBe("hooks-elsewhere");
  });

  test("사람이 깐 pre-commit 은 덮지 않는다", () => {
    const root = gitVault();
    mkdirSync(join(root, ".git", "hooks"), { recursive: true });
    writeFileSync(join(root, ".git", "hooks", "pre-commit"), "#!/bin/sh\necho mine\n");
    expect(ensureGitHook(root).state).toBe("foreign");
    expect(readFileSync(join(root, ".git", "hooks", "pre-commit"), "utf8")).toContain("echo mine");
  });

  test("깐 훅이 커밋 전에 wiki check 를 돌아 위반이면 커밋을 멈춘다", () => {
    const root = gitVault();
    ensureGitHook(root);
    const cli = join(temp("wiki-hook-cli-"), "soguem");
    writeFileSync(cli, '#!/bin/sh\n[ -f wiki/concepts/bad.html ] && { echo "위반 1건"; exit 1; }\nexit 0\n', { mode: 0o755 });
    const env = { ...process.env, SOGUEM_CLI_BIN: cli, GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@example.com", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@example.com" };
    git(root, "add", "-A");
    expect(spawnSync("git", ["-C", root, "commit", "-qm", "ok"], { env }).status).toBe(0);
    writeFileSync(join(root, "wiki", "concepts", "bad.html"), page({ title: "나쁜 쪽" }));
    git(root, "add", "-A");
    const blocked = spawnSync("git", ["-C", root, "commit", "-qm", "bad"], { env, encoding: "utf8" });
    expect(blocked.status).toBe(1);
    expect(blocked.stderr).toContain("soguem wiki check 위반을 고친 뒤 다시 커밋한다");
  });

  test("훅으로 불리면(--stdin) 말하지 않고, 손으로 부르면 상태를 보인다", async () => {
    const root = gitVault();
    const quiet = await runCli(["wiki", "hook", "git", "--stdin"], { stdin: JSON.stringify({ cwd: root }) });
    expect(quiet).toEqual({ code: 0, stdout: "", stderr: "" });
    expect(existsSync(join(root, ".git", "hooks", "pre-commit"))).toBe(true);
    const loud = await runCli(["wiki", "hook", "git", "--vault", root]);
    expect(loud.stdout).toContain("current");
  });
});
