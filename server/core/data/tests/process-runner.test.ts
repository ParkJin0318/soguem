import { describe, expect, test } from "bun:test";
import { realpathSync } from "node:fs";
import { tmpdir } from "node:os";
import { ProcessError, ShellProcessRunner } from "../process-runner.ts";

describe("ShellProcessRunner", () => {
  const runner = new ShellProcessRunner();

  test("stdout·stderr·종료 코드를 따로 받는다", async () => {
    const result = await runner.run("/bin/sh", ["-c", "printf out; printf err >&2; exit 3"], { timeout: 10 });
    expect(result).toEqual({ exitCode: 3, stdout: "out", stderr: "err" });
  });

  test("이름만 준 실행 파일은 PATH 에서 찾고, 환경은 부모 위에 덮어쓴다", async () => {
    const result = await runner.run("sh", ["-c", "printf '%s|%s' \"$MEETING_PROBE\" \"${HOME:+home}\""], {
      environment: { MEETING_PROBE: "값" }, timeout: 10,
    });
    expect(result.stdout).toBe("값|home");
  });

  test("작업 폴더에서 돈다", async () => {
    const directory = realpathSync(tmpdir());
    const result = await runner.run("/bin/pwd", ["-P"], { currentDirectory: directory, timeout: 10 });
    expect(result.stdout.trim()).toBe(directory);
  });

  test("PATH 앞에 사용자 도구 자리를 붙인다", async () => {
    const result = await runner.run("/bin/sh", ["-c", "printf '%s' \"$PATH\""], { environment: { PATH: "/usr/bin:/bin" }, timeout: 10 });
    expect(result.stdout.endsWith(":/usr/bin:/bin")).toBe(true);
    expect(result.stdout.includes("/opt/homebrew/bin")).toBe(true);
    expect(result.stdout.includes("/.local/bin")).toBe(true);
  });

  test("stdin 은 닫혀 있다 — 입력을 기다리는 자식이 멈추지 않는다", async () => {
    const result = await runner.run("/bin/cat", [], { timeout: 10 });
    expect(result).toEqual({ exitCode: 0, stdout: "", stderr: "" });
  });

  test("시간을 넘기면 종료시키고 timedOut 을 던진다", async () => {
    const started = Date.now();
    const failure = await runner.run("/bin/sleep", ["30"], { timeout: 0.2 }).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(ProcessError);
    expect((failure as ProcessError).kind).toBe("timedOut");
    expect(Date.now() - started < 5000).toBe(true);
  });

  test("없는 절대 경로는 launchFailed, 없는 이름은 종료 코드 127", async () => {
    const failure = await runner.run("/없는/실행파일", [], { timeout: 10 }).catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(ProcessError);
    expect((failure as ProcessError).kind).toBe("launchFailed");

    const missing = await runner.run("없는-명령-xyz", [], { timeout: 10 });
    expect(missing.exitCode).toBe(127);
  });

  test("줄 단위로 흘려 주고 빈 줄은 건너뛴다", async () => {
    const lines: string[] = [];
    const result = await runner.runStreaming("/bin/sh", ["-c", "printf '하나\\n\\n둘\\n셋'"], { timeout: 10 }, (line) => lines.push(line));
    expect(lines).toEqual(["하나", "둘", "셋"]);
    expect(result.stdout).toBe("하나\n\n둘\n셋");
  });

  test("onLaunch 로 받은 함수가 자식을 끝낸다", async () => {
    const result = await runner.runStreaming("/bin/sleep", ["30"], { timeout: 10 }, () => {}, (cancel) => setTimeout(cancel, 50));
    expect(result.exitCode).toBe(15);
  });

  test("깨진 UTF-8 출력은 통째로 빈 문자열이다", async () => {
    const result = await runner.run("/bin/sh", ["-c", "printf 'ok\\377'"], { timeout: 10 });
    expect(result.stdout).toBe("");
  });
});
