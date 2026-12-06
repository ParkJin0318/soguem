import { describe, expect, test } from "bun:test";
import { clockText, hourMinute, localDayStamp, localDayTime, localMinuteStamp, minuteSecond, pad2, timerText } from "../time-text.ts";

describe("스탬프", () => {
  const date = new Date(2026, 9, 5, 9, 7, 30);

  test("두 자리 채우기와 HH:mm", () => {
    expect(pad2(7)).toBe("07");
    expect(pad2(12)).toBe("12");
    expect(hourMinute(9, 7)).toBe("09:07");
  });

  test("날짜·분 스탬프와 M월 d일", () => {
    expect(localDayStamp(date)).toBe("2026-10-05");
    expect(localMinuteStamp(date)).toBe("2026-10-05 09:07");
    expect(localDayTime(date)).toBe("10월 5일 09:07");
  });
});

describe("timerText", () => {
  test("한 시간 미만은 mm:ss, 넘으면 h:mm:ss", () => {
    expect(timerText(0)).toBe("00:00");
    expect(timerText(187.9)).toBe("03:07");
    expect(timerText(3787)).toBe("1:03:07");
    expect(timerText(-5)).toBe("00:00");
    expect(timerText(Number.NaN)).toBe("00:00");
  });
});

describe("clockText", () => {
  test("Timer 의 clock 꼴과 같다 — 분은 채우지 않고 한 시간부터 시를 붙인다", () => {
    expect(clockText(0)).toBe("0:00");
    expect(clockText(187.9)).toBe("3:07");
    expect(clockText(754)).toBe("12:34");
    expect(clockText(3787)).toBe("1:03:07");
    expect(clockText(-5)).toBe("0:00");
  });
});

describe("minuteSecond", () => {
  test("한 시간을 넘겨도 분으로 센다 — 저장된 전사의 시각 줄", () => {
    expect(minuteSecond(187.9)).toBe("03:07");
    expect(minuteSecond(3776)).toBe("62:56");
    expect(minuteSecond(-1)).toBe("00:00");
  });
});
