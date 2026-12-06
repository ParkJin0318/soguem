import { describe, expect, test } from "bun:test";
import {
  bareTimeText, dayTimeText, elapsedText, fullDayText, longDayTimeText, relativeTime, secondsTimeText, timeText,
} from "./time-text.ts";

describe("시각의 꼴", () => {
  const at = new Date(2026, 9, 6, 15, 4, 5);

  test("ISO 문자열·epoch ms·Date 가 같은 글이 된다", () => {
    expect(timeText(at.toISOString())).toBe(timeText(at));
    expect(timeText(at.getTime())).toBe(timeText(at));
  });

  test("꼴마다 한 가지 글", () => {
    expect(timeText(at)).toBe("오후 3:04");
    expect(bareTimeText(at)).toBe("3:04");
    expect(dayTimeText(at)).toBe("10. 6. 오후 3:04");
    expect(longDayTimeText(at)).toBe("10월 6일 오후 3:04");
    expect(secondsTimeText(at)).toBe("15:04:05");
    expect(fullDayText(at)).toBe("10월 6일 화요일");
  });
});

describe("elapsedText", () => {
  test("1분 미만은 초만, 그 이상은 분·초", () => {
    expect(elapsedText("2026-10-01T00:00:00Z", "2026-10-01T00:00:59Z")).toBe("59초");
    expect(elapsedText("2026-10-01T00:00:00Z", "2026-10-01T00:02:05Z")).toBe("2분 5초");
    expect(elapsedText(0, 42_900)).toBe("42초");
    expect(elapsedText(0, 192_000)).toBe("3분 12초");
  });

  test("끝이 시작보다 앞서면 0초", () => {
    expect(elapsedText("2026-10-01T00:00:10Z", "2026-10-01T00:00:00Z")).toBe("0초");
    expect(elapsedText(10, 0)).toBe("0초");
  });
});

describe("relativeTime", () => {
  const now = new Date(2026, 9, 6, 12, 0, 0).getTime();

  test("가까우면 상대 시각, 한 달이 넘으면 날짜", () => {
    expect(relativeTime(now - 30_000, now)).toBe("방금");
    expect(relativeTime(now - 3 * 60_000, now)).toBe("3분 전");
    expect(relativeTime(now - 2 * 3600_000, now)).toBe("2시간 전");
    expect(relativeTime(now - 86400_000, now)).toBe("어제");
    expect(relativeTime(new Date(2026, 7, 3, 12, 0, 0), now)).toBe("2026년 8월 3일");
  });
});
