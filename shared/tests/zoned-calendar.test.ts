import { describe, expect, test } from "bun:test";
import { dateFrom, dayStamp, startOfDay, wallClock } from "../calendar/zoned-calendar.ts";

describe("dayStamp", () => {
  test("UTC 로는 어제여도 그 시간대의 날짜로 적는다", () => {
    const at = new Date("2026-11-17T15:30:00Z");
    expect(dayStamp(at, "Asia/Seoul")).toBe("2026-11-18");
    expect(dayStamp(at, "UTC")).toBe("2026-11-17");
    expect(dayStamp(at, "America/Los_Angeles")).toBe("2026-11-17");
  });

  test("한 자리 월·일을 두 자리로 채운다", () => {
    expect(dayStamp(new Date("2026-03-04T03:00:00Z"), "Asia/Seoul")).toBe("2026-03-04");
  });

  test("자정은 그날이다", () => {
    expect(dayStamp(new Date("2026-11-17T15:00:00Z"), "Asia/Seoul")).toBe("2026-11-18");
    expect(wallClock(new Date("2026-11-17T15:00:00Z"), "Asia/Seoul").hour).toBe(0);
  });
});

describe("자정", () => {
  test("서머타임이 자정에 시작해 자정이 없는 날은 그날의 첫 순간이다", () => {
    const start = dateFrom({ year: 2018, month: 11, day: 4 }, "America/Sao_Paulo");
    expect(start.toISOString()).toBe("2018-11-04T03:00:00.000Z");
    expect(dayStamp(start, "America/Sao_Paulo")).toBe("2018-11-04");
    expect(dayStamp(new Date(start.getTime() - 1000), "America/Sao_Paulo")).toBe("2018-11-03");
  });

  test("서머타임이 낮에 바뀌는 날의 자정은 바뀌기 전 오프셋이다", () => {
    expect(startOfDay(new Date("2026-03-08T20:00:00Z"), "America/Los_Angeles").toISOString()).toBe("2026-03-08T08:00:00.000Z");
    expect(startOfDay(new Date("2026-03-09T20:00:00Z"), "America/Los_Angeles").toISOString()).toBe("2026-03-09T07:00:00.000Z");
  });
});
