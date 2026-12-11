import { describe, expect, test } from "bun:test";
import {
  compareReviewQueue,
  DEFAULT_DESIRED_RETENTION,
  forgettingRisk,
  INTERVAL_SEQUENCES,
  intervalFromStability,
  intervalSequencesSchema,
  isReviewDue,
  knowledgeTypeSchema,
  newPointReview,
  pointReviewSchema,
  replayMasteryReviews,
  rescaleDesiredRetention,
  resolvedQuality,
  retrievability,
  reviewPriority,
  scheduleMasteryReview,
  stabilityFromInterval,
  validateDesiredRetention,
  type IntervalSequences,
  type KnowledgeType,
  type PointReview,
  type ReviewOutcome,
  type ReviewRecord,
} from "../../learning/mastery-scheduler.ts";

const DAY = 86_400;
const START = 1_700_000_000;
const RIGHT: ReviewOutcome = { correct: true };
const WRONG: ReviewOutcome = { correct: false };

function at(seconds: number): Date {
  return new Date(seconds * 1000);
}

function seconds(iso: string | null): number {
  if (iso === null) throw new Error("missing time");
  return new Date(iso).getTime() / 1000;
}

function quality(value: number, extra: Partial<ReviewOutcome> = {}): ReviewOutcome {
  return { correct: value >= 0.5, quality: value, ...extra };
}

function review(state: PointReview, type: KnowledgeType, outcome: ReviewOutcome, when: number): PointReview {
  return scheduleMasteryReview(state, type, outcome, at(when));
}

describe("INTERVAL_SEQUENCES", () => {
  test("지식 종류마다 정해진 복습 간격을 쓴다", () => {
    expect(INTERVAL_SEQUENCES.memory).toEqual([0, 1, 3, 7, 14, 30, 60]);
    expect(INTERVAL_SEQUENCES.concept).toEqual([3, 7, 14, 30]);
    expect(INTERVAL_SEQUENCES.procedure).toEqual([3, 7, 14]);
    expect(INTERVAL_SEQUENCES.design).toEqual([14, 28]);
    expect(knowledgeTypeSchema.options).toEqual(["memory", "procedure", "concept", "design"]);
    expect(DEFAULT_DESIRED_RETENTION).toBe(0.9);
  });

  test("사용자 간격은 네 종류를 모두 채우고 줄어들지 않아야 한다", () => {
    const valid = { memory: [0, 2, 5], concept: [1, 4], procedure: [2, 2, 6], design: [7] };
    expect(intervalSequencesSchema.safeParse(valid).success).toBe(true);
    expect(intervalSequencesSchema.safeParse({ ...valid, design: [] }).success).toBe(false);
    expect(intervalSequencesSchema.safeParse({ ...valid, design: [7, 3] }).success).toBe(false);
    expect(intervalSequencesSchema.safeParse({ ...valid, design: [1, 0] }).success).toBe(false);
    expect(intervalSequencesSchema.safeParse({ ...valid, design: [366] }).success).toBe(false);
    expect(intervalSequencesSchema.safeParse({ ...valid, design: [1.5] }).success).toBe(false);
    expect(intervalSequencesSchema.safeParse({ ...valid, design: Array(17).fill(1) }).success).toBe(false);
    expect(intervalSequencesSchema.safeParse({ memory: [0], concept: [1], procedure: [1] }).success).toBe(false);
  });
});

describe("newPointReview", () => {
  test("기억형은 바로 복습 대상으로 시작한다", () => {
    const state = newPointReview("memory", at(START));
    expect(state).toEqual({
      intervalIndex: 0,
      consecutiveCorrect: 0,
      consecutiveWrong: 0,
      dueAt: "2023-11-14T22:13:20Z",
      difficulty: 0.3,
      stability: 0.5,
      retrievability: 1,
      desiredRetention: 0.9,
      reviewCount: 0,
      scheduledRound: 0,
      lapseCount: 0,
      lastReviewAt: null,
      lastScheduledAt: "2023-11-14T22:13:20Z",
      scheduledAfterFailure: false,
    });
    expect(isReviewDue(state, at(START))).toBe(true);
    expect(pointReviewSchema.parse(state)).toEqual(state);
  });

  test("설계형은 14일 뒤로 잡고 종류마다 처음 난이도가 다르다", () => {
    const design = newPointReview("design", at(START));
    expect(seconds(design.dueAt) - START).toBeCloseTo(14 * DAY, -1);
    expect(design.stability).toBeCloseTo(14 / -Math.log(0.9), 10);
    expect(design.difficulty).toBe(0.6);
    expect(newPointReview("concept", at(START)).difficulty).toBe(0.4);
    expect(newPointReview("procedure", at(START)).difficulty).toBe(0.5);
    expect(isReviewDue(design, at(START + 13 * DAY))).toBe(false);
    expect(isReviewDue(design, at(START + 14 * DAY))).toBe(true);
  });

  test("목표 기억률이 높을수록 첫 복습이 가깝다", () => {
    const high = newPointReview("concept", at(START), 0.97);
    const low = newPointReview("concept", at(START), 0.7);
    expect(seconds(high.dueAt)).toBeLessThan(START + 3 * DAY);
    expect(seconds(low.dueAt)).toBeGreaterThan(START + 3 * DAY);
    expect(high.stability).toBe(low.stability);
  });

  test("0.7~0.99 밖의 목표 기억률은 거절한다", () => {
    for (const invalid of [0.5, 1, 0.69, Number.NaN, Number.POSITIVE_INFINITY]) {
      expect(() => newPointReview("memory", at(START), invalid)).toThrow("desired_retention_out_of_range");
    }
    expect(validateDesiredRetention(0.7)).toBe(0.7);
    expect(validateDesiredRetention(0.99)).toBe(0.99);
  });
});

describe("scheduleMasteryReview", () => {
  test("첫 정답은 안정도를 키우고 다음 복습을 뒤로 민다", () => {
    const initial = newPointReview("memory", at(START));
    const state = review(initial, "memory", RIGHT, START);
    expect(state.consecutiveCorrect).toBe(1);
    expect(state.consecutiveWrong).toBe(0);
    expect(state.reviewCount).toBe(1);
    expect(state.scheduledRound).toBe(1);
    expect(state.stability).toBeGreaterThan(initial.stability);
    expect(seconds(state.dueAt)).toBeGreaterThan(seconds(initial.dueAt));
    expect(state.lastReviewAt).toBe("2023-11-14T22:13:20Z");
    expect(state.retrievability).toBe(1);
  });

  test("받은 상태는 고치지 않는다", () => {
    const initial = newPointReview("concept", at(START));
    const frozen = { ...initial };
    review(initial, "concept", RIGHT, START);
    review(initial, "concept", WRONG, START);
    expect(initial).toEqual(frozen);
  });

  test("같은 자리에서 또 맞혀도 복습 날짜와 안정도는 그대로다", () => {
    const first = review(newPointReview("memory", at(START)), "memory", RIGHT, START);
    const second = review(first, "memory", RIGHT, START);
    expect(second.consecutiveCorrect).toBe(1);
    expect(second.stability).toBe(first.stability);
    expect(second.dueAt).toBe(first.dueAt);
    expect(second.reviewCount).toBe(2);
    expect(second.scheduledRound).toBe(1);
    expect(second.lapseCount).toBe(0);
  });

  test("1분 간격으로 여섯 번 맞혀도 긴 간격이 되지 않는다", () => {
    let state = review(newPointReview("concept", at(START)), "concept", quality(1), START);
    const first = state;
    for (let index = 1; index < 6; index += 1) state = review(state, "concept", quality(1), START + index * 60);
    expect(state.stability).toBe(first.stability);
    expect(state.dueAt).toBe(first.dueAt);
    expect(state.reviewCount).toBe(6);
    expect(seconds(state.lastReviewAt)).toBe(START + 300);
  });

  test("예정 시각에 맞히면 간격이 늘어난다", () => {
    const first = review(newPointReview("memory", at(START)), "memory", quality(1), START);
    const due = seconds(first.dueAt);
    const second = review(first, "memory", quality(1), due);
    expect(second.stability).toBeGreaterThan(first.stability);
    expect(seconds(second.dueAt)).toBeGreaterThan(due);
    expect(seconds(second.dueAt) - due).toBeGreaterThan(due - START);
  });

  test("틀리면 안정도와 간격이 줄고 lapse 가 는다", () => {
    const success = review(newPointReview("memory", at(START)), "memory", RIGHT, START);
    const failure = review(success, "memory", WRONG, START);
    expect(failure.consecutiveWrong).toBe(1);
    expect(failure.consecutiveCorrect).toBe(0);
    expect(failure.lapseCount).toBe(1);
    expect(failure.scheduledAfterFailure).toBe(true);
    expect(failure.stability).toBeLessThan(success.stability);
    expect(seconds(failure.dueAt) - seconds(failure.lastReviewAt)).toBeLessThan(seconds(success.dueAt) - seconds(success.lastReviewAt));
    expect(failure.retrievability).toBe(0.2);
  });

  test("연달아 두 번 틀리면 연속 오답 수를 0으로 돌린다", () => {
    let state = review(newPointReview("memory", at(START)), "memory", RIGHT, START);
    state = review(state, "memory", WRONG, START);
    state = review(state, "memory", WRONG, START);
    expect(state.consecutiveWrong).toBe(0);
    expect(state.lapseCount).toBe(2);
  });

  test("처음부터 틀려도 안정도와 간격은 0 아래로 가지 않는다", () => {
    let state = newPointReview("memory", at(START));
    for (let index = 0; index < 8; index += 1) state = review(state, "memory", WRONG, START + index * DAY);
    expect(state.intervalIndex).toBe(0);
    expect(state.stability).toBeGreaterThanOrEqual(0.05);
    expect(seconds(state.dueAt)).toBeGreaterThan(seconds(state.lastReviewAt));
    expect(state.difficulty).toBeLessThanOrEqual(0.95);
  });

  test("간격 번호는 가장 가까운 정해진 간격을 가리킨다", () => {
    expect(review(newPointReview("design", at(START)), "design", RIGHT, START).intervalIndex).toBe(1);
    expect(review(newPointReview("concept", at(START)), "concept", RIGHT, START).intervalIndex).toBe(1);
    let state = newPointReview("memory", at(START));
    let now = START;
    for (let index = 0; index < 12; index += 1) {
      state = review(state, "memory", RIGHT, now);
      now = seconds(state.dueAt);
    }
    expect(state.intervalIndex).toBe(INTERVAL_SEQUENCES.memory.length - 1);
  });

  test("답의 질이 높을수록 안정도와 간격이 크다", () => {
    const easy = review(newPointReview("memory", at(START)), "memory", quality(1), START);
    const hard = review(newPointReview("memory", at(START)), "memory", quality(0.6), START);
    expect(easy.stability).toBeGreaterThan(hard.stability);
    expect(seconds(easy.dueAt)).toBeGreaterThan(seconds(hard.dueAt));
  });

  test("질 0.5 는 통과, 그 아래는 실패로 친다", () => {
    const initial = newPointReview("concept", at(START));
    const pass = review(initial, "concept", quality(0.5), START);
    const fail = review(initial, "concept", quality(0.49), START);
    expect(pass.lapseCount).toBe(0);
    expect(pass.stability).toBe(initial.stability);
    expect(pass.scheduledAfterFailure).toBe(false);
    expect(fail.lapseCount).toBe(1);
    expect(fail.scheduledAfterFailure).toBe(true);
  });

  test("미뤄 둔 뒤의 정답이 바로 되풀이한 정답보다 많이 자란다", () => {
    const first = review(newPointReview("concept", at(START)), "concept", quality(1), START);
    const immediate = review(first, "concept", quality(1), START + 60);
    const delayed = review(first, "concept", quality(1), START + 7 * DAY);
    expect(delayed.stability).toBeGreaterThan(immediate.stability);
    expect(delayed.difficulty).toBeLessThan(immediate.difficulty);
  });

  test("늦게 도착한 기록이 마지막 복습 시각을 거꾸로 돌리지 못한다", () => {
    let state = review(newPointReview("concept", at(START)), "concept", quality(1), START);
    state = review(state, "concept", quality(0), START + 7 * DAY);
    const late = review(state, "concept", quality(1), START + DAY);
    expect(seconds(late.lastReviewAt)).toBe(START + 7 * DAY);
    expect(late.dueAt).toBe(state.dueAt);
    expect(late.reviewCount).toBe(3);
  });

  test("서술 평가의 부분 답이 이어져도 lapse 와 안정도 손실이 겹치지 않는다", () => {
    const partial = quality(0.2, { correct: false, partial: true, qualitative: true });
    let state: PointReview = {
      intervalIndex: 0,
      consecutiveCorrect: 0,
      consecutiveWrong: 0,
      dueAt: at(START).toISOString(),
      difficulty: 0.4,
      stability: 2,
      retrievability: 0.7,
      desiredRetention: 0.7,
      reviewCount: 1,
      scheduledRound: 1,
      lapseCount: 0,
      lastReviewAt: at(START - Math.round(-2 * Math.log(0.7) * DAY)).toISOString(),
      lastScheduledAt: at(START).toISOString(),
      scheduledAfterFailure: false,
    };
    expect(retrievability(state, at(START))).toBeCloseTo(0.7, 5);

    state = review(state, "concept", partial, START);
    expect(state.lapseCount).toBe(1);
    expect(state.reviewCount).toBe(2);
    expect(state.stability).toBeCloseTo(0.6585, 3);
    expect(state.scheduledAfterFailure).toBe(true);
    const due = state.dueAt;
    expect((seconds(due) - START) / 60).toBeCloseTo(169.107, 0);

    state = review(state, "concept", partial, START + 4 * 60);
    expect(state.lapseCount).toBe(1);
    expect(state.reviewCount).toBe(3);
    expect(state.stability).toBeCloseTo(0.6585, 3);
    expect(state.dueAt).toBe(due);
    expect(state.retrievability).toBeCloseTo(0.2, 10);

    state = review(state, "concept", quality(1, { qualitative: true }), START + 8 * 60);
    expect(state.lapseCount).toBe(1);
    expect(state.reviewCount).toBe(4);
    expect(state.stability).toBeCloseTo(0.6585, 3);
    expect(state.dueAt).toBe(due);
    expect(state.retrievability).toBe(1);
    expect(state.consecutiveWrong).toBe(0);

    const later = seconds(due) + 60;
    const success = review(state, "concept", quality(1, { qualitative: true }), later);
    expect(success.lapseCount).toBe(1);
    expect(success.stability).toBeGreaterThan(state.stability);
    expect(success.scheduledAfterFailure).toBe(false);
    expect(seconds(success.dueAt)).toBeGreaterThan(later);

    const failure = review(state, "concept", partial, later);
    expect(failure.lapseCount).toBe(2);
    expect(failure.stability).toBeLessThan(state.stability);
    expect(failure.scheduledAfterFailure).toBe(true);
  });

  test("같은 자리의 퀴즈 오답은 수습 중이어도 새 lapse 다", () => {
    let state = review(newPointReview("concept", at(START)), "concept", quality(0.2), START);
    expect(state.lapseCount).toBe(1);
    state = review(state, "concept", quality(0.2), START + 60);
    expect(state.lapseCount).toBe(2);
  });

  test("목표 기억률을 함께 주면 먼저 예정을 다시 잡고 채점한다", () => {
    const first = review(newPointReview("concept", at(START)), "concept", quality(1), START);
    const due = seconds(first.dueAt);
    const strict = scheduleMasteryReview(first, "concept", quality(1), at(due), 0.97);
    const loose = scheduleMasteryReview(first, "concept", quality(1), at(due), 0.7);
    expect(strict.desiredRetention).toBe(0.97);
    expect(seconds(strict.dueAt)).toBeLessThan(seconds(loose.dueAt));
    expect(scheduleMasteryReview(first, "concept", quality(1), at(due), 0.9)).toEqual(review(first, "concept", quality(1), due));
    expect(() => scheduleMasteryReview(first, "concept", RIGHT, at(due), 0.5)).toThrow("desired_retention_out_of_range");
  });

  test("사용자 간격을 주면 회차마다 그 간격을 따르고 끝 간격에서 머문다", () => {
    const custom: IntervalSequences = { memory: [0, 2, 5], concept: [1, 4, 9], procedure: [2, 2, 6], design: [7] };
    let state = newPointReview("concept", at(START), 0.9, custom);
    expect(seconds(state.dueAt) - START).toBeCloseTo(DAY, -1);
    const gaps: number[] = [];
    let now = START;
    for (let index = 0; index < 4; index += 1) {
      state = scheduleMasteryReview(state, "concept", RIGHT, at(now), undefined, custom);
      gaps.push(Math.round((seconds(state.dueAt) - now) / DAY));
      now = seconds(state.dueAt);
    }
    expect(gaps).toEqual([4, 9, 9, 9]);
    const failed = scheduleMasteryReview(state, "concept", WRONG, at(now), undefined, custom);
    expect(seconds(failed.dueAt) - now).toBeLessThan(9 * DAY);
  });
});

describe("resolvedQuality", () => {
  test("질을 주지 않으면 결과와 힌트·재시도로 정한다", () => {
    expect(resolvedQuality({ correct: true })).toBe(1);
    expect(resolvedQuality({ correct: false })).toBe(0);
    expect(resolvedQuality({ correct: false, partial: true })).toBe(0.4);
    expect(resolvedQuality({ correct: true, hintsUsed: 1 })).toBeCloseTo(0.92, 10);
    expect(resolvedQuality({ correct: true, hintsUsed: 9 })).toBeCloseTo(0.75, 10);
    expect(resolvedQuality({ correct: true, attemptCount: 3 })).toBeCloseTo(0.9, 10);
    expect(resolvedQuality({ correct: true, hintsUsed: 9, attemptCount: 9 })).toBeCloseTo(0.55, 10);
    expect(resolvedQuality({ correct: false, hintsUsed: 3 })).toBe(0);
  });

  test("질을 주면 0~1 로 자르고 힌트 감점은 하지 않는다", () => {
    expect(resolvedQuality({ correct: true, quality: 0.6, hintsUsed: 5 })).toBe(0.6);
    expect(resolvedQuality({ correct: true, quality: 1.7 })).toBe(1);
    expect(resolvedQuality({ correct: false, quality: -1 })).toBe(0);
  });
});

describe("retrievability", () => {
  test("마지막 복습에서 지난 날수에 따라 지수로 줄어든다", () => {
    const state = review(newPointReview("concept", at(START)), "concept", RIGHT, START);
    expect(retrievability(state, at(START))).toBe(1);
    expect(retrievability(state, at(START - DAY))).toBe(1);
    expect(retrievability(state, at(START + state.stability * DAY))).toBeCloseTo(Math.exp(-1), 4);
    expect(retrievability(state, at(seconds(state.dueAt)))).toBeCloseTo(0.9, 4);
  });

  test("복습한 적이 없으면 예정 시각부터 줄어든다", () => {
    const state = newPointReview("design", at(START));
    expect(retrievability(state, at(START + 14 * DAY))).toBeCloseTo(1, 4);
    expect(retrievability(state, at(START + 28 * DAY))).toBeCloseTo(0.9, 4);
  });

  test("안정도와 간격은 목표 기억률로 서로 바뀐다", () => {
    expect(intervalFromStability(stabilityFromInterval(7, 0.9), 0.9)).toBeCloseTo(7, 10);
    expect(stabilityFromInterval(0, 0.9)).toBe(0.5);
    expect(stabilityFromInterval(0.01, 0.9)).toBe(0.5);
    expect(intervalFromStability(0, 0.9)).toBeGreaterThan(0);
  });
});

describe("forgettingRisk", () => {
  test("밀린 날수·활성 오답·lapse 가 위험도를 올린다", () => {
    const base = review(newPointReview("concept", at(START)), "concept", RIGHT, START);
    const due = seconds(base.dueAt);
    expect(forgettingRisk(base, at(START))).toBe(0);
    expect(forgettingRisk(base, at(due))).toBeCloseTo(0.1, 4);
    expect(forgettingRisk(base, at(due), true)).toBeCloseTo(0.3, 4);
    expect(forgettingRisk({ ...base, lapseCount: 1 }, at(START))).toBeCloseTo(0.1, 10);
    expect(forgettingRisk({ ...base, lapseCount: 5 }, at(START))).toBeCloseTo(0.2, 10);
    expect(forgettingRisk(base, at(due + 400 * DAY), true)).toBe(1);
  });

  test("복습 줄은 위험도, 밀린 정도, 우선순위 순으로 선다", () => {
    const now = at(START);
    const risky = { id: "risky", dueAt: at(START - 5 * DAY).toISOString(), forgettingRisk: 0.9, priority: 5 };
    const overdue = { id: "overdue", dueAt: at(START - 2 * DAY).toISOString(), forgettingRisk: 0.4, priority: 5 };
    const urgent = { id: "urgent", dueAt: at(START - DAY).toISOString(), forgettingRisk: 0.4, priority: 1 };
    const plain = { id: "plain", dueAt: at(START - DAY).toISOString(), forgettingRisk: 0.4, priority: 3 };
    const order = [plain, urgent, overdue, risky].sort((left, right) => compareReviewQueue(left, right, now)).map((entry) => entry.id);
    expect(order).toEqual(["risky", "overdue", "urgent", "plain"]);
    expect(reviewPriority("design")).toBe(5);
    expect(reviewPriority("memory")).toBe(2);
    expect(reviewPriority("concept", true)).toBe(1);
  });
});

describe("rescaleDesiredRetention", () => {
  test("목표를 올리면 예정이 당겨지고 내리면 밀리되 복습 횟수는 그대로다", () => {
    const state = review(newPointReview("concept", at(START)), "concept", quality(1), START);
    const high = rescaleDesiredRetention(state, "concept", 0.97, at(START));
    const low = rescaleDesiredRetention(high, "concept", 0.7, at(START));
    expect(seconds(high.dueAt)).toBeLessThan(seconds(state.dueAt));
    expect(seconds(low.dueAt)).toBeGreaterThan(seconds(state.dueAt));
    expect(low.reviewCount).toBe(state.reviewCount);
    expect(low.stability).toBe(state.stability);
    expect(low.desiredRetention).toBe(0.7);
    expect(rescaleDesiredRetention(low, "concept", 0.9, at(START))).toEqual(state);
  });

  test("한 번도 복습하지 않은 기억형은 목표를 바꿔도 바로 복습 대상이다", () => {
    const state = newPointReview("memory", at(START));
    expect(rescaleDesiredRetention(state, "memory", 0.7, at(START)).dueAt).toBe(state.dueAt);
  });

  test("예정 기준 시각이 없는 옛 상태는 남은 간격만 비율로 바꾼다", () => {
    const state = review(newPointReview("concept", at(START)), "concept", quality(1), START);
    const legacy: PointReview = { ...state, lastScheduledAt: null };
    const scaled = rescaleDesiredRetention(legacy, "concept", 0.7, at(START));
    const ratio = Math.log(0.7) / Math.log(0.9);
    expect(seconds(scaled.dueAt) - START).toBeCloseTo((seconds(state.dueAt) - START) * ratio, -1);
    const bare: PointReview = { ...newPointReview("design", at(START)), lastScheduledAt: null };
    expect(seconds(rescaleDesiredRetention(bare, "design", 0.7, at(START)).dueAt) - START).toBeCloseTo(14 * DAY * ratio, -1);
    expect(rescaleDesiredRetention(bare, "design", 0.7, at(START + 20 * DAY)).dueAt).toBe(bare.dueAt);
  });
});

describe("replayMasteryReviews", () => {
  const record = (offset: number, outcome: ReviewOutcome): ReviewRecord => ({ at: at(START + offset).toISOString(), outcome });

  test("기록을 다시 돌린 결과는 하나씩 적용한 결과와 같다", () => {
    const records = [
      record(0, quality(0.9, { qualitative: true })),
      record(60, quality(1)),
      record(DAY, quality(0)),
      record(DAY + 60, quality(1)),
      record(8 * DAY, quality(1)),
    ];
    let live = newPointReview("concept", at(START), 0.82);
    for (const item of records) live = scheduleMasteryReview(live, "concept", item.outcome, new Date(item.at));
    const replayed = replayMasteryReviews("concept", records, at(START + 30 * DAY), 0.82);
    expect(replayed).toEqual(live);
    expect(replayed.lapseCount).toBe(1);
    expect(replayed.reviewCount).toBe(5);
  });

  test("기록이 없으면 지금 시각의 새 상태다", () => {
    expect(replayMasteryReviews("design", [], at(START))).toEqual(newPointReview("design", at(START)));
  });

  test("목표를 바꾼 뒤의 상태는 새 목표로 다시 돌린 결과와 같다", () => {
    const records = [record(0, quality(1)), record(7 * DAY, quality(1))];
    let live = newPointReview("concept", at(START));
    for (const item of records) live = scheduleMasteryReview(live, "concept", item.outcome, new Date(item.at));
    const changed = rescaleDesiredRetention(live, "concept", 0.97, at(START + 7 * DAY));
    const replayed = replayMasteryReviews("concept", records, at(START + 7 * DAY), 0.97);
    expect(changed.stability).toBe(live.stability);
    expect(replayed.stability).toBeCloseTo(changed.stability, 10);
    expect(replayed.difficulty).toBeCloseTo(changed.difficulty, 10);
    expect(replayed.dueAt).toBe(changed.dueAt);
    expect({ ...replayed, stability: 0, difficulty: 0 }).toEqual({ ...changed, stability: 0, difficulty: 0 });
  });
});
