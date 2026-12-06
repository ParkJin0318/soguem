import { describe, expect, test } from "bun:test";
import { bindArgs, parseArgv, passArgs, assertConfirmed, type CommandDef, type Ctx } from "../src/core/command.ts";
import { DryRunAbort, UsageError } from "../src/core/errors.ts";
import { GLOBAL_FLAGS } from "../src/core/globals.ts";
import { testCtx } from "./support/cli.ts";

describe("parseArgv", () => {
  test("위치 인자와 플래그를 분리한다", () => {
    const { positional, flags } = parseArgv(["conf", "get", "123456", "--format", "json"]);
    expect(positional).toEqual(["conf", "get", "123456"]);
    expect(flags.str("format")).toBe("json");
  });

  test("--key=value 형태를 지원한다", () => {
    const { flags } = parseArgv(["--jql=project = ABC", "--limit=20"]);
    expect(flags.str("jql")).toBe("project = ABC");
    expect(flags.num("limit")).toBe(20);
  });

  test("값 없는 플래그는 boolean true", () => {
    const { flags } = parseArgv(["--confirm"]);
    expect(flags.bool("confirm")).toBe(true);
    expect(flags.bool("missing")).toBe(false);
  });

  test("--no-xxx 는 false", () => {
    const { flags } = parseArgv(["--no-spool"]);
    expect(flags.bool("spool", true)).toBe(false);
  });

  test("별칭을 정규화한다", () => {
    const { flags } = parseArgv(["-n", "5", "-f", "md"], { n: "limit", f: "format" });
    expect(flags.num("limit")).toBe(5);
    expect(flags.str("format")).toBe("md");
  });

  test("리스트 플래그는 쉼표와 반복 지정을 모두 받는다", () => {
    const { flags } = parseArgv(["--fields", "key,summary", "--fields", "status"]);
    expect(flags.list("fields")).toEqual(["key", "summary", "status"]);
  });

  test("-- 이후는 전부 위치 인자", () => {
    const { positional, flags } = parseArgv(["search", "--", "--not-a-flag"]);
    expect(positional).toEqual(["search", "--not-a-flag"]);
    expect(flags.has("not-a-flag")).toBe(false);
  });

  test("음수는 플래그로 오해하지 않는다", () => {
    const { positional } = parseArgv(["-5"]);
    expect(positional).toEqual(["-5"]);
  });

  test("플래그 뒤에 다른 플래그가 오면 boolean으로 처리한다", () => {
    const { flags } = parseArgv(["--dry-run", "--format", "json"]);
    expect(flags.bool("dry-run")).toBe(true);
    expect(flags.str("format")).toBe("json");
  });

  test("값을 받지 않는다고 알려 준 플래그는 뒤 토큰을 먹지 않는다", () => {
    const argv = ["knowledge", "search", "--fresh", "KEY", "1:2", "--source", "raw", "-q", "tail"];
    const loose = parseArgv(argv, { q: "quiet" });
    expect(loose.positional).toEqual(["knowledge", "search", "1:2"]);
    expect(loose.flags.str("fresh")).toBe("KEY");

    const strict = parseArgv(argv, { q: "quiet" }, new Set(["fresh", "quiet"]));
    expect(strict.positional).toEqual(["knowledge", "search", "KEY", "1:2", "tail"]);
    expect(strict.flags.bool("fresh")).toBe(true);
    expect(strict.flags.bool("quiet")).toBe(true);
    expect(strict.flags.str("source")).toBe("raw");
  });
});

describe("bindArgs — 선언이 곧 계약이다", () => {
  const cmd: CommandDef = {
    name: "list", summary: "", usage: "soguem work list [--state …]", async run() {},
    flags: [
      { name: "state", type: "list", choices: ["pending", "done"], description: "" },
      { name: "project", alias: "p", type: "string", description: "" },
      { name: "all", type: "boolean", description: "" },
      { name: "days", type: "number", description: "" },
      { name: "no-resolve", type: "boolean", description: "" },
    ],
  };
  const bind = (argv: string[], target: CommandDef = cmd) => bindArgs(target, ["work", "list", ...argv], GLOBAL_FLAGS, "work list");
  const usageError = (argv: string[], target?: CommandDef): UsageError => {
    try {
      bind(argv, target);
    } catch (error) {
      if (error instanceof UsageError) return error;
      throw error;
    }
    throw new Error("UsageError 가 나야 한다");
  };

  test("모르는 플래그는 커맨드가 돌기 전에 끊고, 가까운 이름을 권한다", () => {
    const error = usageError(["--stat", "done"]);
    expect(error.message).toBe("work list에 없는 플래그: --stat");
    expect(error.hint).toContain("--state 를 뜻했나요?");
    expect(error.exitCode).toBe(2);
  });

  test("커맨드의 별칭을 이름으로 푼다", () => {
    expect(bind(["-p", "login"]).flags.str("project")).toBe("login");
  });

  test("불린 플래그는 뒤 토큰을 먹지 않는다", () => {
    const { positional, flags } = bind(["--all", "extra"]);
    expect(positional).toEqual(["work", "list", "extra"]);
    expect(flags.bool("all")).toBe(true);
  });

  test("값을 받는 플래그에 값이 없으면 끊는다 — 예전엔 글자 그대로 \"true\" 가 들어갔다", () => {
    expect(usageError(["--project", "--all"]).message).toBe("--project 에 값이 없습니다.");
  });

  test("숫자·선택지(list 는 원소마다)·필수를 거른다", () => {
    expect(usageError(["--days", "three"]).message).toBe("--days에는 숫자가 필요합니다: three");
    expect(usageError(["--state", "pending,running"]).message).toBe("알 수 없는 --state: running");
    const required: CommandDef = { ...cmd, flags: [{ name: "time", type: "string", required: true, description: "" }] };
    expect(usageError([], required).message).toBe("--time 값이 필요합니다.");
  });

  test("`no-` 로 선언한 플래그와 전역 플래그를 받는다", () => {
    const { flags } = bind(["--no-resolve", "-q", "-f", "json"]);
    expect(flags.bool("resolve", true)).toBe(false);
    expect(flags.bool("no-resolve")).toBe(false);
    expect(flags.bool("quiet")).toBe(true);
    expect(flags.str("format")).toBe("json");
  });

  test("커맨드가 같은 이름을 선언하면 커맨드 것이 이긴다 — 전역 --format 의 선택지에 걸리지 않는다", () => {
    const image: CommandDef = { ...cmd, flags: [{ name: "format", type: "string", description: "png | svg" }] };
    expect(bind(["--format", "svg"], image).flags.str("format")).toBe("svg");
  });

  test("선언하지 않은 이름을 읽으면 버그로 던진다", () => {
    const { flags } = bind([]);
    expect(() => flags.str("source")).toThrow("커맨드가 선언하지 않은 플래그를 읽었습니다: --source");
  });
});

describe("passArgs — 남의 CLI 로 넘기는 커맨드", () => {
  test("이름 뒤의 토큰을 순서 그대로 넘기고 --confirm·--dry-run·-q 만 뗀다", () => {
    const { positional, flags } = passArgs(
      ["-q", "wiki", "extract", "doc.pdf", "--dir", "./src", "--confirm", "--format", "json"], ["wiki", "extract"], GLOBAL_FLAGS,
    );
    expect(positional).toEqual(["doc.pdf", "--dir", "./src", "--format", "json"]);
    expect([flags.bool("confirm"), flags.bool("quiet"), flags.bool("dry-run")]).toEqual([true, true, false]);
    expect(flags.str("format")).toBeUndefined();
  });
});

describe("assertConfirmed", () => {
  const ctx = (confirm: boolean, dryRun = false): Ctx => ({ ...testCtx(), confirm, dryRun });

  test("--confirm 없으면 DryRunAbort를 던진다", () => {
    expect(() => assertConfirmed(ctx(false), "이슈 생성")).toThrow(DryRunAbort);
  });

  test("--confirm 이 있으면 통과한다", () => {
    expect(() => assertConfirmed(ctx(true), "이슈 생성")).not.toThrow();
  });

  test("--dry-run 은 --confirm 을 이긴다", () => {
    expect(() => assertConfirmed(ctx(true, true), "이슈 생성")).toThrow(DryRunAbort);
  });

  test("중단 메시지에 미리보기가 포함된다", () => {
    try {
      assertConfirmed(ctx(false), "이슈 생성", '{"summary":"버그"}');
      throw new Error("여기 오면 안 됨");
    } catch (err) {
      expect(err).toBeInstanceOf(DryRunAbort);
      expect((err as DryRunAbort).message).toContain('{"summary":"버그"}');
      expect((err as DryRunAbort).exitCode).toBe(0);
    }
  });
});
