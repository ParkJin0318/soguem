import { describe, expect, test } from "bun:test";
import { newPointReview, scheduleMasteryReview, type KnowledgeType } from "../../learning/mastery-scheduler.ts";
import {
  attemptCredit,
  attemptSchema,
  computeMastery,
  displayMastery,
  gateKind,
  gateThreshold,
  gateWasCleared,
  isAssessedMastered,
  isMastered,
  MASTERY_GATE,
  masteryScore,
  masterySource,
  passesGate,
  pointStatus,
  QUALITATIVE_TYPES,
  type Attempt,
  type PointProgress,
} from "../../learning/mastery-score.ts";

const NOW = new Date("2026-12-11T09:00:00Z");
const REPORTED = [0, 1, 0.5, 1, 1, 1, 0.5, 1, 0.5, 1, 0.5, 0.5, 1];

function attempt(credit: number, judged: Attempt["judged"] = "deterministic"): Attempt {
  const base: Attempt = { at: "2026-12-10T09:00:00Z", correct: credit === 1, judged };
  return credit === 0 || credit === 1 ? base : { ...base, score: credit };
}

function attempts(credits: readonly number[]): Attempt[] {
  return credits.map((credit) => attempt(credit));
}

function point(type: KnowledgeType, credits: readonly number[], assessed = false): PointProgress {
  return { type, attempts: attempts(credits), assessed };
}

describe("computeMastery", () => {
  test("시도가 없으면 0", () => {
    expect(computeMastery([])).toBe(0);
    expect(masteryScore([])).toBe(0);
  });

  test("한 번 맞히면 0.5, 두 번이면 0.8 에서 막히고 세 번부터 1까지 간다", () => {
    expect(computeMastery([true])).toBe(0.5);
    expect(computeMastery([true, true])).toBe(0.8);
    expect(computeMastery([true, true, true])).toBeCloseTo(1, 10);
    expect(computeMastery([false])).toBe(0);
    expect(computeMastery([false, true])).toBeCloseTo(1 / 1.95, 10);
  });

  test("맞힌 수가 많을수록 점수가 높다", () => {
    const one = computeMastery([true, false, false, false, false]);
    const two = computeMastery([true, true, false, false, false]);
    const three = computeMastery([true, true, true, false, false]);
    expect(one).toBeLessThan(two);
    expect(two).toBeLessThan(three);
  });

  test("같은 정답 수라도 최근에 맞힌 쪽이 높다", () => {
    const recovering = computeMastery([false, true, true]);
    const declining = computeMastery([true, true, false]);
    expect(recovering).toBeGreaterThan(declining);
    expect(recovering).toBeCloseTo(0.696, 3);
    expect(declining).toBeCloseTo(0.643, 3);
  });

  test("최근 다섯 번만 본다", () => {
    expect(computeMastery([false, false, false, true, true, true, true, true])).toBeCloseTo(1, 10);
    expect(computeMastery([true, true, true, false, false, false, false, false])).toBe(0);
  });

  test("부분 점수는 0~1 로 잘라 그대로 쓴다", () => {
    expect(computeMastery([0.5, 0.5, 0.5])).toBeCloseTo(0.5, 10);
    expect(computeMastery([1.7, 1.7, 1.7])).toBeCloseTo(1, 10);
    expect(computeMastery([-0.3, true, true])).toBeCloseTo(1.95 / 2.8, 10);
  });
});

describe("masteryScore", () => {
  test("시도의 점수가 있으면 그것을, 없으면 정오를 쓴다", () => {
    expect(attemptCredit({ at: "2026-12-10T09:00:00Z", correct: true, judged: "tutor" })).toBe(1);
    expect(attemptCredit({ at: "2026-12-10T09:00:00Z", correct: false, judged: "self" })).toBe(0);
    expect(attemptCredit({ at: "2026-12-10T09:00:00Z", correct: false, score: 0.5, judged: "tutor" })).toBe(0.5);
    expect(attemptCredit({ at: "2026-12-10T09:00:00Z", correct: true, score: 3, judged: "tutor" })).toBe(1);
    expect(masteryScore(attempts([1]))).toBe(0.5);
    expect(masteryScore(attempts([1, 1]))).toBe(0.8);
    expect(masteryScore(attempts([0.5, 0.5, 0.5, 0.5, 0.5, 0.5]))).toBeCloseTo(0.5, 10);
  });

  test("보고된 시도 순서에서 최근 점수는 파이썬과 같다", () => {
    const levels = REPORTED.map((_, index) => masteryScore(attempts(REPORTED.slice(0, index + 1))));
    expect(levels[5]).toBeCloseTo(0.9125, 10);
    expect(levels[6]).toBeCloseTo(0.8125, 10);
    expect(levels[12]).toBeCloseTo(0.7125, 10);
  });

  test("시도 스키마는 채점 주체 셋만 받는다", () => {
    const value: Attempt = { at: "2026-12-10T09:00:00Z", correct: true, score: 0.5, judged: "tutor" };
    expect(attemptSchema.parse(value)).toEqual(value);
    expect(attemptSchema.safeParse({ ...value, judged: "llm" }).success).toBe(false);
    expect(attemptSchema.safeParse({ at: value.at, correct: true, judged: "self" }).success).toBe(true);
  });
});

describe("passesGate", () => {
  test("기억형과 절차형은 0.9 이상이어야 통과한다", () => {
    expect(MASTERY_GATE).toEqual({ memory: 0.9, procedure: 0.9 });
    expect(passesGate("memory", 0.8, false)).toBe(false);
    expect(passesGate("memory", 0.9, false)).toBe(true);
    expect(passesGate("procedure", 0.89, false)).toBe(false);
    expect(passesGate("procedure", 0.9, true)).toBe(true);
    expect(passesGate("memory", 0.5, true)).toBe(false);
  });

  test("개념형과 설계형은 점수가 높아도 평가를 통과해야 한다", () => {
    expect(QUALITATIVE_TYPES).toEqual(["concept", "design"]);
    for (const type of QUALITATIVE_TYPES) {
      expect(passesGate(type, 1, false)).toBe(false);
      expect(passesGate(type, 0, true)).toBe(true);
    }
  });

  test("관문의 종류와 문턱을 알려 준다", () => {
    expect(gateKind("memory")).toBe("quantitative");
    expect(gateKind("procedure")).toBe("quantitative");
    expect(gateKind("concept")).toBe("qualitative");
    expect(gateKind("design")).toBe("qualitative");
    expect(gateThreshold("memory")).toBe(0.9);
    expect(gateThreshold("design")).toBe(1);
    expect(displayMastery("concept", 0.3, true)).toBe(1);
    expect(displayMastery("concept", 0.3, false)).toBe(0.3);
    expect(displayMastery("memory", 0.3, true)).toBe(0.3);
  });
});

describe("gateWasCleared", () => {
  test("여섯 번째 시도에서 딴 통과는 뒤의 부분 답으로 사라지지 않는다", () => {
    const passed = REPORTED.map((_, index) => isAssessedMastered(point("procedure", REPORTED.slice(0, index + 1))));
    expect(passed).toEqual([...Array(5).fill(false), ...Array(8).fill(true)]);
    expect(passesGate("procedure", masteryScore(attempts(REPORTED)), false)).toBe(false);
    expect(gateWasCleared("procedure", attempts(REPORTED))).toBe(true);
  });

  test("부분 답만으로는 관문이 열리지 않는다", () => {
    const partials = point("procedure", [0.5, 0.5, 0.5, 0.5, 0.5, 0.5]);
    expect(masteryScore(partials.attempts)).toBeCloseTo(0.5, 10);
    expect(isAssessedMastered(partials)).toBe(false);
  });

  test("통과 전의 실수는 관문 아래에 머물게 한다", () => {
    const early = point("memory", [1, 1, 0, 1]);
    expect(masteryScore(early.attempts)).toBeLessThan(0.9);
    expect(isMastered(early)).toBe(false);
    expect(isMastered(point("memory", [1, 1]))).toBe(false);
    expect(isMastered(point("memory", [1, 1, 1]))).toBe(true);
  });

  test("개념형은 시도 기록으로 열리지 않는다", () => {
    expect(gateWasCleared("concept", attempts([1, 1, 1, 1, 1]))).toBe(false);
    expect(isAssessedMastered(point("concept", [1, 1, 1, 1, 1]))).toBe(false);
    expect(isAssessedMastered(point("concept", [], true))).toBe(true);
    expect(gateWasCleared("memory", [])).toBe(false);
  });
});

describe("pointStatus", () => {
  test("새것, 배우는 중, 익힘으로 넘어간다", () => {
    expect(pointStatus(point("memory", []), NOW)).toBe("new");
    expect(pointStatus(point("memory", [0]), NOW)).toBe("learning");
    expect(pointStatus(point("memory", [1, 1]), NOW)).toBe("learning");
    expect(pointStatus(point("memory", [1, 1, 1]), NOW)).toBe("mastered");
  });

  test("개념형은 평가를 통과해야 익힘이 된다", () => {
    expect(pointStatus(point("concept", []), NOW)).toBe("new");
    expect(pointStatus(point("design", [1, 1, 1]), NOW)).toBe("learning");
    expect(pointStatus(point("design", [0], true), NOW)).toBe("mastered");
  });

  test("기억형의 평가 표시는 관문을 열지 못하지만 본 것으로 친다", () => {
    expect(pointStatus(point("memory", [], true), NOW)).toBe("learning");
  });

  test("익힌 뒤 복습 예정이 지나면 복습 상태다", () => {
    const review = scheduleMasteryReview(newPointReview("concept", NOW), "concept", { correct: true }, NOW);
    const mastered: PointProgress = { ...point("concept", [1], true), review };
    const due = new Date(review.dueAt);
    expect(pointStatus(mastered, NOW)).toBe("mastered");
    expect(pointStatus(mastered, new Date(due.getTime() - 1000))).toBe("mastered");
    expect(pointStatus(mastered, due)).toBe("review");
  });

  test("익히지 않은 것은 복습 예정이 지나도 배우는 중이다", () => {
    const review = newPointReview("memory", NOW);
    expect(pointStatus({ ...point("memory", [0]), review }, NOW)).toBe("learning");
    expect(pointStatus({ ...point("memory", []), review }, NOW)).toBe("new");
  });

  test("학습자가 안다고 표시하면 넘어가되 출처는 학습자로 남는다", () => {
    const claimed: PointProgress = { ...point("memory", [0]), learnerOverride: true };
    expect(isAssessedMastered(claimed)).toBe(false);
    expect(isMastered(claimed)).toBe(true);
    expect(masterySource(claimed)).toBe("learner");
    expect(pointStatus(claimed, NOW)).toBe("mastered");
    expect(masterySource(point("memory", [1, 1, 1]))).toBe("system");
    expect(masterySource({ ...point("memory", [1, 1, 1]), learnerOverride: true })).toBe("system");
    expect(masterySource(point("memory", [0]))).toBeNull();
  });
});
