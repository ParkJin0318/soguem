import { describe, expect, test } from "bun:test";
import { gitOutput, gitText } from "../git-output.ts";
import type { ProcessResult, ProcessRunning, ProcessRunOptions } from "../process-runner.ts";

interface Call { executable: string; args: string[]; options?: ProcessRunOptions }

function runner(answer: ProcessResult | Error): ProcessRunning & { calls: Call[] } {
  const calls: Call[] = [];
  return {
    calls,
    async run(executable, args, options) {
      calls.push({ executable, args, ...(options === undefined ? {} : { options }) });
      if (answer instanceof Error) throw answer;
      return answer;
    },
  };
}

describe("gitOutput", () => {
  test("그 폴더에서 돌려 stdout 을 그대로 준다 — 한도는 기본 60초", async () => {
    const fake = runner({ exitCode: 0, stdout: " M a.ts\0b.ts\0\n", stderr: "" });
    expect(await gitOutput(fake, "/repo", ["ls-files", "-z"])).toBe(" M a.ts\0b.ts\0\n");
    expect(fake.calls).toEqual([{ executable: "git", args: ["-C", "/repo", "ls-files", "-z"], options: { timeout: 60 } }]);
  });

  test("한도를 주면 그것으로 돈다", async () => {
    const fake = runner({ exitCode: 0, stdout: "", stderr: "" });
    await gitOutput(fake, "/repo", ["fetch"], 300);
    expect(fake.calls[0]?.options).toEqual({ timeout: 300 });
  });

  test("0 이 아닌 종료와 띄우지 못한 것은 undefined 다 — 던지지 않는다", async () => {
    expect(await gitOutput(runner({ exitCode: 128, stdout: "남은 글", stderr: "fatal" }), "/repo", ["status"])).toBeUndefined();
    expect(await gitOutput(runner(new Error("git 없음")), "/repo", ["status"])).toBeUndefined();
  });
});

describe("gitText", () => {
  test("앞뒤 공백을 뗀다. 빈 답은 빈 글이고 못 읽은 것과 다르다", async () => {
    expect(await gitText(runner({ exitCode: 0, stdout: "abc123\n", stderr: "" }), "/repo", ["rev-parse", "HEAD"])).toBe("abc123");
    expect(await gitText(runner({ exitCode: 0, stdout: "\n", stderr: "" }), "/repo", ["status", "--porcelain"])).toBe("");
    expect(await gitText(runner({ exitCode: 1, stdout: "", stderr: "" }), "/repo", ["status"])).toBeUndefined();
  });
});
