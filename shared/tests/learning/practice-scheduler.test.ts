import { describe, expect, test } from "bun:test";
import {
  dailyReviewCounts,
  practiceAnalytics,
  reviewAccuracy,
  reviewStreak,
  type PracticeReviewEvent,
} from "../../learning/practice-analytics.ts";
import {
  dayBounds,
  isDue,
  newReviewState,
  reviewRatingSchema,
  reviewStateSchema,
  scheduleReview,
  type ReviewRating,
  type ReviewState,
} from "../../learning/practice-scheduler.ts";

const DAY = 86_400_000;
const NOW = new Date("2026-03-08T12:00:00Z");

function after(state: ReviewState): Date {
  return new Date(state.dueAt);
}

function run(ratings: readonly ReviewRating[], start: Date = NOW): ReviewState {
  let state = newReviewState(start);
  let now = start;
  for (const rating of ratings) {
    state = scheduleReview(state, rating, now);
    now = after(state);
  }
  return state;
}

describe("newReviewState", () => {
  test("새 문제는 간격 1일·ease 2.5 로 시작하고 바로 복습 대상이다", () => {
    const state = newReviewState(NOW);
    expect(state).toEqual({
      intervalDays: 1,
      ease: 2.5,
      streak: 0,
      lapses: 0,
      dueAt: "2026-03-08T12:00:00Z",
      lastReviewAt: null,
      reviewCount: 0,
      version: 0,
    });
    expect(isDue(state, NOW)).toBe(true);
    expect(reviewStateSchema.parse(state)).toEqual(state);
  });
});

describe("scheduleReview", () => {
  test("첫 good 은 3일, 다음 good 은 ease 를 곱한다", () => {
    const good = scheduleReview(newReviewState(NOW), "good", NOW);
    expect(good.intervalDays).toBe(3);
    expect(good.ease).toBe(2.5);
    expect(good.streak).toBe(1);
    expect(good.dueAt).toBe("2026-03-11T12:00:00Z");
    expect(good.lastReviewAt).toBe("2026-03-08T12:00:00Z");
    const better = scheduleReview(good, "good", after(good));
    expect(better.intervalDays).toBe(7.5);
    expect(better.streak).toBe(2);
    expect(good.intervalDays).toBeLessThan(better.intervalDays);
  });

  test("again 은 10분 뒤로 돌리고 lapse 를 센다", () => {
    const better = run(["good", "good"]);
    const now = after(better);
    const again = scheduleReview(better, "again", now);
    expect(again.intervalDays).toBe(0.007);
    expect(again.intervalDays).toBeGreaterThan(0);
    expect(again.intervalDays).toBeLessThan(1);
    expect(again.lapses).toBe(1);
    expect(again.streak).toBe(0);
    expect(again.reviewCount).toBe(3);
    expect(again.version).toBe(3);
    expect(again.ease).toBeCloseTo(2.3, 10);
    const waitSeconds = (after(again).getTime() - now.getTime()) / 1000;
    expect(waitSeconds).toBeGreaterThanOrEqual(600);
    expect(waitSeconds).toBeLessThan(606);
  });

  test("easy 는 good 보다 멀리 잡고 ease 를 올린다", () => {
    const good = scheduleReview(newReviewState(NOW), "good", NOW);
    const easy = scheduleReview(newReviewState(NOW), "easy", NOW);
    expect(easy.intervalDays).toBe(3.9);
    expect(easy.ease).toBeCloseTo(2.65, 10);
    expect(after(easy).getTime()).toBeGreaterThan(after(good).getTime());
  });

  test("hard 는 간격을 1.2배로 늘리되 연속 기록을 끊는다", () => {
    const better = run(["good", "good"]);
    const hard = scheduleReview(better, "hard", NOW);
    expect(hard.intervalDays).toBe(9);
    expect(hard.ease).toBeCloseTo(2.35, 10);
    expect(hard.streak).toBe(0);
    expect(hard.lapses).toBe(0);
    expect(scheduleReview(hard, "good", NOW).intervalDays).toBeGreaterThanOrEqual(scheduleReview(hard, "hard", NOW).intervalDays);
    expect(scheduleReview(newReviewState(NOW), "hard", NOW).intervalDays).toBe(1.2);
  });

  test("again 뒤의 good 은 다시 3일부터 시작한다", () => {
    const state = run(["good", "good", "again", "good"]);
    expect(state.intervalDays).toBe(3);
    expect(state.streak).toBe(1);
    expect(state.lapses).toBe(1);
  });

  test("ease 는 1.3 아래로도 3.0 위로도 가지 않는다", () => {
    expect(run(Array<ReviewRating>(12).fill("again")).ease).toBeCloseTo(1.3, 10);
    expect(run(Array<ReviewRating>(12).fill("hard")).ease).toBeCloseTo(1.3, 10);
    expect(run(Array<ReviewRating>(12).fill("easy")).ease).toBe(3);
  });

  test("간격은 365일에서 멈춘다", () => {
    const state = run(Array<ReviewRating>(12).fill("easy"));
    expect(state.intervalDays).toBe(365);
    expect(scheduleReview(state, "good", NOW).intervalDays).toBe(365);
    expect(after(scheduleReview(state, "good", NOW)).getTime() - NOW.getTime()).toBe(365 * DAY);
  });

  test("간격은 소수 셋째 자리로 파이썬과 같게 반올림한다", () => {
    const base: ReviewState = { ...newReviewState(NOW), intervalDays: 9.75, ease: 2.65, reviewCount: 2 };
    expect(scheduleReview(base, "good", NOW).intervalDays).toBe(25.837);
    expect(scheduleReview({ ...base, intervalDays: 2.125, ease: 2.5 }, "good", NOW).intervalDays).toBe(5.312);
    expect(scheduleReview({ ...base, intervalDays: 2.375, ease: 2.5 }, "good", NOW).intervalDays).toBe(5.938);
    expect(scheduleReview({ ...base, intervalDays: 3.9 }, "easy", NOW).intervalDays).toBe(13.435);
  });

  test("받은 상태를 고치지 않고 새 상태를 돌려준다", () => {
    const state = newReviewState(NOW);
    const frozen = { ...state };
    scheduleReview(state, "easy", NOW);
    expect(state).toEqual(frozen);
  });

  test("평점은 네 가지뿐이다", () => {
    expect(reviewRatingSchema.options).toEqual(["again", "hard", "good", "easy"]);
    expect(reviewRatingSchema.safeParse("mastered").success).toBe(false);
  });
});

describe("isDue", () => {
  test("예정 시각과 같거나 지나면 복습 대상이다", () => {
    const state = scheduleReview(newReviewState(NOW), "good", NOW);
    const due = after(state);
    expect(isDue(state, new Date(due.getTime() - 1000))).toBe(false);
    expect(isDue(state, due)).toBe(true);
    expect(isDue(state, new Date(due.getTime() + 1000))).toBe(true);
  });
});

describe("dayBounds", () => {
  test("서머타임이 시작되는 날은 23시간이다", () => {
    const { start, end } = dayBounds("America/New_York", NOW);
    expect(end.getTime() - start.getTime()).toBe(23 * 3_600_000);
    expect(start.toISOString()).toBe("2026-03-08T05:00:00.000Z");
  });

  test("보통 날은 그 시간대의 자정부터 24시간이다", () => {
    const { start, end } = dayBounds("Asia/Seoul", new Date("2026-12-11T03:00:00Z"));
    expect(start.toISOString()).toBe("2026-12-10T15:00:00.000Z");
    expect(end.getTime() - start.getTime()).toBe(DAY);
  });

  test("모르는 시간대는 오류 코드를 던진다", () => {
    expect(() => dayBounds("not/a-zone", NOW)).toThrow("unknown_timezone");
  });
});

describe("practiceAnalytics", () => {
  const event = (at: string, rating: ReviewRating = "good", correct = rating !== "again"): PracticeReviewEvent => ({ at, rating, correct });
  const now = new Date("2026-09-19T12:00:00Z");

  test("이벤트가 없으면 0 으로 채운 날짜와 빈 정확도를 낸다", () => {
    const report = practiceAnalytics([], now, "Asia/Seoul");
    expect(report.days).toBe(7);
    expect(report.daily.length).toBe(7);
    expect(report.startDate).toBe("2026-09-13");
    expect(report.endDate).toBe("2026-09-19");
    expect(report.totals).toEqual({ reviews: 0, correct: 0, mistakes: 0 });
    expect(report.accuracy).toBeNull();
    expect(report.streak).toBe(0);
    expect(reviewAccuracy([])).toBeNull();
  });

  test("그 시간대의 날짜별로 복습·정답·오답을 센다", () => {
    const events = [
      event("2026-09-18T14:59:00Z"),
      event("2026-09-18T15:01:00Z", "again"),
      event("2026-09-19T03:00:00Z", "easy"),
      event("2026-09-19T04:00:00Z", "hard", false),
    ];
    const report = practiceAnalytics(events, now, "Asia/Seoul", 7);
    expect(report.daily[5]).toEqual({ date: "2026-09-18", reviews: 1, correct: 1, mistakes: 0 });
    expect(report.daily[6]).toEqual({ date: "2026-09-19", reviews: 3, correct: 1, mistakes: 2 });
    expect(report.totals).toEqual({ reviews: 4, correct: 2, mistakes: 2 });
    expect(report.accuracy).toBe(0.5);
    expect(reviewAccuracy(events)).toBe(0.5);
  });

  test("기간 밖과 지금보다 뒤의 이벤트는 세지 않는다", () => {
    const events = [
      event("2026-09-12T14:59:59Z"),
      event("2026-09-12T15:00:00Z"),
      event("2026-09-19T12:00:00Z"),
      event("2026-09-19T12:00:01Z"),
      event("not a date"),
    ];
    const daily = dailyReviewCounts(events, now, "Asia/Seoul", 7);
    expect(daily[0]).toEqual({ date: "2026-09-13", reviews: 1, correct: 1, mistakes: 0 });
    expect(daily.reduce((sum, day) => sum + day.reviews, 0)).toBe(2);
  });

  test("서머타임 전환일의 자정 앞뒤를 다른 날로 나눈다", () => {
    const events = [event("2026-03-08T04:59:00Z"), event("2026-03-08T05:01:00Z")];
    const daily = dailyReviewCounts(events, new Date("2026-03-10T12:00:00Z"), "America/New_York", 7);
    const byDay = new Map(daily.map((day) => [day.date, day.reviews]));
    expect(byDay.get("2026-03-07")).toBe(1);
    expect(byDay.get("2026-03-08")).toBe(1);
    expect(byDay.get("2026-03-09")).toBe(0);
  });

  test("연속 학습 일수는 오늘이나 어제부터 거슬러 센다", () => {
    const days = ["2026-09-19T01:00:00Z", "2026-09-18T01:00:00Z", "2026-09-17T01:00:00Z", "2026-09-15T01:00:00Z"].map((at) => event(at));
    expect(reviewStreak(days, now, "Asia/Seoul")).toBe(3);
    expect(reviewStreak(days.slice(1), now, "Asia/Seoul")).toBe(2);
    expect(reviewStreak(days.slice(2), now, "Asia/Seoul")).toBe(0);
    expect(reviewStreak([...days, ...days], now, "Asia/Seoul")).toBe(3);
  });

  test("기간은 1일 이상의 정수, 시간대는 아는 것이어야 한다", () => {
    expect(practiceAnalytics([], now, "UTC", 1).daily).toEqual([{ date: "2026-09-19", reviews: 0, correct: 0, mistakes: 0 }]);
    expect(practiceAnalytics([], now, "UTC", 90).daily.length).toBe(90);
    expect(() => practiceAnalytics([], now, "UTC", 0)).toThrow("invalid_days");
    expect(() => practiceAnalytics([], now, "UTC", 7.5)).toThrow("invalid_days");
    expect(() => practiceAnalytics([], now, "not/a-zone", 7)).toThrow("unknown_timezone");
    expect(() => reviewStreak([], now, "")).toThrow("unknown_timezone");
  });
});
