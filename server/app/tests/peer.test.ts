import { describe, expect, test } from "bun:test";
import type { ProcessResult, ProcessRunning } from "../../core/data/process-runner.ts";
import { CodeSignaturePeer, unsealedReason } from "../peer.ts";

function codesign(result: ProcessResult): ProcessRunning & { calls: string[][] } {
  const calls: string[][] = [];
  return { calls, run: async (executable, args) => { calls.push([executable, ...args]); return result; } };
}

describe("상대의 코드 서명", () => {
  test("요건으로 pid 를 검증하고 맞으면 통과한다", async () => {
    const runner = codesign({ exitCode: 0, stdout: "", stderr: "" });
    expect(await new CodeSignaturePeer('cdhash H"ab"', runner).verify(42)).toBeUndefined();
    expect(runner.calls).toEqual([["/usr/bin/codesign", "--verify", '-R=cdhash H"ab"', "42"]]);
  });

  test("요건이 다르면 다른 앱이라고 알린다", async () => {
    const runner = codesign({ exitCode: 3, stdout: "", stderr: "test-requirement: code failed to satisfy specified code requirement(s)\n" });
    expect(await new CodeSignaturePeer('cdhash H"ab"', runner).verify(42)).toBe("soguem 앱이 아닌 프로세스입니다");
  });

  test("리소스 봉인이 없는 번들(npm 의 Electron.app)은 그 까닭을 알린다 — 판정은 낮추지 않는다", async () => {
    const runner = codesign({ exitCode: 3, stdout: "", stderr: "test-requirement: code has no resources but signature indicates they must be present\n" });
    expect(await new CodeSignaturePeer('cdhash H"ab"', runner).verify(42)).toBe(unsealedReason());
    expect(runner.calls[0]).not.toContain("--ignore-resources");
  });

  test("요건이 없으면 codesign 을 부르지 않고 거절한다", async () => {
    const runner = codesign({ exitCode: 0, stdout: "", stderr: "" });
    expect(await new CodeSignaturePeer(undefined, runner).verify(42)).toContain("클라이언트 요건이 없습니다");
    expect(runner.calls).toEqual([]);
  });
});
