import { describe, expect, test } from "bun:test";
import { parseISOSeconds } from "../time.ts";

describe("parseISOSeconds", () => {
  test("Z 와 오프셋 표기 셋을 UTC 초 단위로 맞춘다", () => {
    expect(parseISOSeconds("2026-08-01T03:00:00Z")).toBe("2026-08-01T03:00:00Z");
    expect(parseISOSeconds("2026-08-01T12:00:00+09:00")).toBe("2026-08-01T03:00:00Z");
    expect(parseISOSeconds("2026-08-01T12:00:00+0900")).toBe("2026-08-01T03:00:00Z");
    expect(parseISOSeconds("2026-08-01T12:00:00+09")).toBe("2026-08-01T03:00:00Z");
    expect(parseISOSeconds("2026-07-31T22:30:00-04:30")).toBe("2026-08-01T03:00:00Z");
  });

  test("24시는 다음 날 0시, 없는 날짜는 다음 달로 넘어간다", () => {
    expect(parseISOSeconds("2026-08-01T24:00:00Z")).toBe("2026-08-02T00:00:00Z");
    expect(parseISOSeconds("2026-02-31T00:00:00Z")).toBe("2026-03-03T00:00:00Z");
  });

  test("앞의 공백과 뒤에 붙은 글자는 무시한다", () => {
    expect(parseISOSeconds("  2026-08-01T03:00:00Z (edited)")).toBe("2026-08-01T03:00:00Z");
  });

  test("소수 초·시간대 없는 값·범위 밖·문자열이 아닌 값은 null", () => {
    expect(parseISOSeconds("2026-08-01T03:00:00.123Z")).toBeNull();
    expect(parseISOSeconds("2026-08-01T03:00:00")).toBeNull();
    expect(parseISOSeconds("2026-13-01T03:00:00Z")).toBeNull();
    expect(parseISOSeconds("2026-08-01T03:60:00Z")).toBeNull();
    expect(parseISOSeconds("9999-12-31T23:59:59-01:00")).toBeNull();
    expect(parseISOSeconds(1_786_000_000)).toBeNull();
    expect(parseISOSeconds(undefined)).toBeNull();
  });
});
