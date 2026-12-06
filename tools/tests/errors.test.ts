import { describe, expect, test } from "bun:test";
import { memoryIO } from "../src/core/io.ts";
import { ApiError, AppUnavailableError, AuthError, DryRunAbort, reportError, UsageError, WtError } from "../src/core/errors.ts";

describe("종료 코드", () => {
  test("사용법 2, 자격증명 3, 앱 미기동 4, dry-run 멈춤 0, 그 밖은 1", () => {
    expect([new UsageError("x"), new AuthError("x"), new AppUnavailableError("x"), new DryRunAbort("x"), new WtError("x")].map((e) => e.exitCode)).toEqual([
      2, 3, 4, 0, 1,
    ]);
  });

  test("ApiError 는 401·403 이면 자격증명(3), 나머지는 1 이다", () => {
    const code = (status: number) => new ApiError({ service: "Confluence", status, url: "https://x.test/a", body: "" }).exitCode;
    expect([401, 403, 404, 429, 500].map(code)).toEqual([3, 3, 1, 1, 1]);
  });
});

describe("ApiError", () => {
  const hint = (status: number) => new ApiError({ service: "Confluence", status, url: "https://x.test/a", body: "" }).hint;

  test("상태마다 다음에 할 일을 고른다", () => {
    expect(hint(401)).toBe("Confluence 자격증명이 없거나 만료되었습니다. `soguem auth login confluence`로 다시 등록하세요.");
    expect(hint(403)).toContain("`soguem doctor`");
    expect(hint(404)).toContain("접근 권한을 확인하세요");
    expect(hint(429)).toContain("레이트 리밋");
    expect(hint(503)).toBe("원격 서비스 장애입니다. 잠시 후 재시도하세요.");
    expect(hint(400)).toBeUndefined();
    expect(new ApiError({ service: "Confluence", status: 400, url: "https://x.test", body: "", hint: "직접 준 안내" }).hint).toBe("직접 준 안내");
  });

  test("메시지는 토큰류 쿼리를 가린 주소와 600 자로 자른 본문이다", () => {
    const error = new ApiError({ service: "Confluence", status: 500, url: "https://x.test/a?token=abc", body: "가".repeat(700) });
    expect(error.message).toBe(`Confluence API 500 — https://x.test/a?token=%C2%ABredacted%C2%BB\n${"가".repeat(600)}…`);
    expect([error.service, error.status, error.url, error.body.length]).toEqual(["Confluence", 500, "https://x.test/a?token=abc", 700]);
  });
});

describe("reportError", () => {
  test("WtError 는 error·hint 두 줄을 stderr 에 쓰고 그 종료 코드를 돌려준다", () => {
    const io = memoryIO();
    expect(reportError(new AuthError("토큰 없음", "login 하세요"), io)).toBe(3);
    expect(io.written).toEqual({ stdout: "", stderr: "error: 토큰 없음\nhint:  login 하세요\n" });
  });

  test("dry-run 멈춤은 오류가 아니라 stdout 에 쓰고 0 이다", () => {
    const io = memoryIO();
    expect(reportError(new DryRunAbort("--confirm 을 붙이면 실행합니다"), io)).toBe(0);
    expect(io.written).toEqual({ stdout: "--confirm 을 붙이면 실행합니다\n", stderr: "" });
  });

  test("모르는 오류는 스택째, 오류가 아닌 값은 글자로 쓰고 1 이다", () => {
    const io = memoryIO();
    expect(reportError(new Error("터짐"), io)).toBe(1);
    expect(io.written.stderr).toStartWith("error: Error: 터짐\n");
    const other = memoryIO();
    expect(reportError("문자열", other)).toBe(1);
    expect(other.written.stderr).toBe("error: 문자열\n");
  });

  test("스택이 빈 오류(DOMException)도 이름과 메시지를 쓴다 — 빈 「error:」 한 줄로 끝나지 않게", () => {
    const io = memoryIO();
    const timeout = new DOMException("The operation timed out.", "TimeoutError");
    Object.defineProperty(timeout, "stack", { value: "" });
    expect(reportError(timeout, io)).toBe(1);
    expect(io.written.stderr).toBe("error: TimeoutError: The operation timed out.\n");
  });
});
