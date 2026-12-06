import { describe, expect, test } from "bun:test";
import { chmodSync, mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  BASE_ENVIRONMENT, SessionShellContext, parseEnvironmentDump, resolveExecutable, shellPlan, type ShellRunner,
} from "../shell-environment.ts";

describe("shellPlan — 셸에 줄 env", () => {
  test("passwd 셸 → $SHELL → /bin/zsh 순으로 고르고, 선별 상속·PATH 보강·extra 를 얹는다", () => {
    const plan = shellPlan({
      passwdShell: "/bin/fish", home: "/Users/me",
      inherited: { SHELL: "/bin/bash", PATH: "/usr/bin", USER: "me", LANG: "", SECRET_TOKEN: "새면 안 된다" },
      extra: { SOGUEM_TASK_ID: "t1" },
    });
    expect(plan.shell).toBe("/bin/fish");
    expect(plan.environment).toEqual({
      COLORTERM: "truecolor", HOME: "/Users/me", SOGUEM_TASK_ID: "t1", LANG: "en_US.UTF-8",
      PATH: "/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin", SHELL: "/bin/fish",
      TERM: "xterm-256color", TERM_PROGRAM: "soguem", USER: "me",
    });
    expect(shellPlan({ passwdShell: undefined, inherited: { SHELL: "/bin/bash" }, home: "/h" }).shell).toBe("/bin/bash");
    expect(shellPlan({ passwdShell: undefined, inherited: {}, home: "/h" }).shell).toBe("/bin/zsh");
    expect(BASE_ENVIRONMENT).toEqual(["TERM=xterm-256color", "COLORTERM=truecolor"]);
  });
});

describe("parseEnvironmentDump — 표식 뒤의 env -0", () => {
  const dump = (entries: string[], noise = ""): string => `${noise}__SOGUEM_SESSION_ENV__${entries.join("\0")}\0`;

  test("rc 파일이 찍은 줄은 버리고 표식 뒤만 읽는다", () => {
    expect(parseEnvironmentDump(dump(["PATH=/a:/b", "NODE_EXTRA_CA_CERTS=/ca.pem"], "nvm loaded\nPATH=가짜\n")))
      .toEqual({ PATH: "/a:/b", NODE_EXTRA_CA_CERTS: "/ca.pem" });
  });

  test("값의 줄바꿈과 등호를 지킨다", () => {
    expect(parseEnvironmentDump(dump(["MULTI=첫 줄\n둘째 줄", "EXPR=a=b=c", "EMPTY="])))
      .toEqual({ MULTI: "첫 줄\n둘째 줄", EXPR: "a=b=c", EMPTY: "" });
  });

  test("셸이 스스로 채우는 값은 싣지 않는다", () => {
    expect(parseEnvironmentDump(dump(["PATH=/a", "_=/usr/bin/env", "SHLVL=1", "PWD=/Users/me", "OLDPWD=/"]))).toEqual({ PATH: "/a" });
  });

  test("표식이 없거나 비었으면 undefined", () => {
    expect(parseEnvironmentDump("zsh: command not found")).toBeUndefined();
    expect(parseEnvironmentDump("__SOGUEM_SESSION_ENV__")).toBeUndefined();
  });
});

describe("SessionShellContext", () => {
  const plan = () => ({ shell: "/bin/zsh", environment: { PATH: "/planned", HOME: "/h" } });

  test("로그인·인터랙티브 셸을 한 번 띄워 그 env 를 쥔다", async () => {
    const runs: { shell: string; args: string[]; env: Record<string, string>; cwd: string }[] = [];
    const runner: ShellRunner = async (shell, args, env, cwd) => {
      runs.push({ shell, args, env, cwd });
      return "motd\n__SOGUEM_SESSION_ENV__PATH=/login/bin:/planned\0HOME=/h\0";
    };
    const context = new SessionShellContext(runner, plan, "/h");
    const [first, second] = await Promise.all([context.environment(), context.environment()]);
    expect(first).toEqual({ PATH: "/login/bin:/planned", HOME: "/h" });
    expect(second).toBe(first);
    expect(runs).toHaveLength(1);
    expect(runs[0]).toMatchObject({ shell: "/bin/zsh", env: { PATH: "/planned", HOME: "/h" }, cwd: "/h" });
    expect(runs[0]!.args.slice(0, 3)).toEqual(["-l", "-i", "-c"]);
    expect(runs[0]!.args[3]).toContain("/usr/bin/env -0");

    context.invalidate();
    await context.environment();
    expect(runs).toHaveLength(2);
  });

  test("셸이 실패하면 셸에 주려던 env 로 물러선다", async () => {
    expect(await new SessionShellContext(async () => undefined, plan, "/h").environment()).toEqual({ PATH: "/planned", HOME: "/h" });
    expect(await new SessionShellContext(async () => "깨진 출력", plan, "/h").environment()).toEqual({ PATH: "/planned", HOME: "/h" });
  });
});

describe("resolveExecutable — 셸이 exec 할 때 하던 PATH 찾기", () => {
  test("PATH 순서대로 실행 가능한 파일을 찾고 링크는 끝까지 따라간다", () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "sessions-exec-")));
    try {
      for (const dir of ["a", "b", "real", "a/claude-dir"]) mkdirSync(join(root, dir), { recursive: true });
      writeFileSync(join(root, "a/notexec"), "x");
      writeFileSync(join(root, "real/cli.js"), "#!/usr/bin/env node\n");
      chmodSync(join(root, "real/cli.js"), 0o755);
      symlinkSync(join(root, "real/cli.js"), join(root, "b/claude"));
      const path = `${join(root, "missing")}::${join(root, "a")}:${join(root, "b")}`;
      expect(resolveExecutable("claude", path)).toBe(join(root, "real/cli.js"));
      expect(resolveExecutable("notexec", path)).toBeUndefined();
      expect(resolveExecutable("claude-dir", path)).toBeUndefined();
      expect(resolveExecutable("nope", path)).toBeUndefined();
      expect(resolveExecutable("claude", undefined)).toBeUndefined();
      expect(resolveExecutable("", path)).toBeUndefined();
      expect(resolveExecutable(join(root, "b/claude"), "")).toBe(join(root, "real/cli.js"));
      expect(resolveExecutable("/no/such/claude", path)).toBe("/no/such/claude");
      expect(resolveExecutable("bin/claude", path)).toBeUndefined();
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
