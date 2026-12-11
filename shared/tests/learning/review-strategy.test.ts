import { describe, expect, test } from "bun:test";
import { INTERVAL_SEQUENCES, intervalSequencesSchema, newPointReview, scheduleMasteryReview } from "../../learning/mastery-scheduler.ts";
import { DEFAULT_REVIEW_STRATEGY, REVIEW_STRATEGIES, reviewIntervals } from "../../learning/review-strategy.ts";

const DAY = 24 * 60 * 60 * 1000;

describe("복습 전략", () => {
  test("기본 전략은 원래의 간격표이고 네 전략 모두 간격표 규칙을 지킨다", () => {
    expect(DEFAULT_REVIEW_STRATEGY).toBe("daily");
    expect(reviewIntervals(undefined)).toBe(INTERVAL_SEQUENCES);
    expect(Object.keys(REVIEW_STRATEGIES)).toEqual(["daily", "exam", "language", "science"]);
    for (const preset of Object.values(REVIEW_STRATEGIES)) {
      expect(intervalSequencesSchema.safeParse(preset.intervals).success).toBe(true);
      expect(preset.desiredRetention).toBeGreaterThanOrEqual(0.85);
    }
  });

  test("시험 대비는 같은 답에도 다음 복습을 더 가깝게 잡고, 과학은 더 멀리 잡는다", () => {
    const now = new Date("2026-03-02T09:00:00Z");
    const next = (strategy: keyof typeof REVIEW_STRATEGIES): number => {
      const preset = REVIEW_STRATEGIES[strategy];
      const first = newPointReview("concept", now, preset.desiredRetention, preset.intervals);
      const scheduled = scheduleMasteryReview(first, "concept", { correct: true, qualitative: true }, now, preset.desiredRetention, preset.intervals);
      return (new Date(scheduled.dueAt).getTime() - now.getTime()) / DAY;
    };
    expect(next("exam")).toBeLessThan(next("daily"));
    expect(next("science")).toBeGreaterThan(next("daily"));
  });
});
