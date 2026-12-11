import { z } from "zod";
import { toISO } from "../time.ts";

const DAY_MS = 86_400_000;
const MIN_STABILITY_DAYS = 0.5;
const FAIL_QUALITY = 0.5;
const EPS = 1e-6;
const SAME_SESSION_DAYS = 0.25;

export const knowledgeTypeSchema = z.enum(["memory", "procedure", "concept", "design"]);
export type KnowledgeType = z.infer<typeof knowledgeTypeSchema>;

export const pointReviewSchema = z.object({
  intervalIndex: z.number().int(),
  consecutiveCorrect: z.number().int(),
  consecutiveWrong: z.number().int(),
  dueAt: z.string(),
  difficulty: z.number(),
  stability: z.number(),
  retrievability: z.number(),
  desiredRetention: z.number(),
  reviewCount: z.number().int(),
  scheduledRound: z.number().int(),
  lapseCount: z.number().int(),
  lastReviewAt: z.string().nullable(),
  lastScheduledAt: z.string().nullable(),
  scheduledAfterFailure: z.boolean(),
});
export type PointReview = z.infer<typeof pointReviewSchema>;

export type IntervalSequences = Readonly<Record<KnowledgeType, readonly number[]>>;

export const INTERVAL_SEQUENCES: IntervalSequences = {
  memory: [0, 1, 3, 7, 14, 30, 60],
  concept: [3, 7, 14, 30],
  procedure: [3, 7, 14],
  design: [14, 28],
};

export const TYPE_PRIORITY: Readonly<Record<KnowledgeType, number>> = { memory: 2, concept: 3, procedure: 4, design: 5 };
export const ERROR_PRIORITY = 1;
export const TYPE_DIFFICULTY: Readonly<Record<KnowledgeType, number>> = { memory: 0.3, concept: 0.4, procedure: 0.5, design: 0.6 };

export const DEFAULT_DESIRED_RETENTION = 0.9;
export const MIN_DESIRED_RETENTION = 0.7;
export const MAX_DESIRED_RETENTION = 0.99;
export const REVIEW_INTERVAL_MAX_DAYS = 365;
export const REVIEW_INTERVAL_MAX_ROUNDS = 16;

export const intervalSequencesSchema = z.record(
  knowledgeTypeSchema,
  z.array(z.number().int().min(0).max(REVIEW_INTERVAL_MAX_DAYS)).min(1).max(REVIEW_INTERVAL_MAX_ROUNDS).refine(
    (rounds) => rounds.every((days, index) => index === 0 || (days > 0 && days >= rounds[index - 1]!)),
  ),
);

export interface ReviewOutcome {
  correct: boolean;
  quality?: number | undefined;
  partial?: boolean | undefined;
  qualitative?: boolean | undefined;
  hintsUsed?: number | undefined;
  attemptCount?: number | undefined;
}

export interface ReviewRecord {
  at: string;
  outcome: ReviewOutcome;
}

export interface ReviewQueueEntry {
  dueAt: string;
  forgettingRisk: number;
  priority: number;
}

function timeOf(iso: string): number {
  return new Date(iso).getTime();
}

function stamp(ms: number): string {
  return toISO(new Date(ms));
}

function wholeSecond(date: Date): number {
  return Math.floor(date.getTime() / 1000) * 1000;
}

function clamp(value: number, low: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

function rounds(type: KnowledgeType, intervals: IntervalSequences): readonly number[] {
  const custom = intervals[type];
  return custom.length > 0 ? custom : INTERVAL_SEQUENCES[type];
}

function usesCustomIntervals(type: KnowledgeType, intervals: IntervalSequences): boolean {
  const custom = rounds(type, intervals);
  const defaults = INTERVAL_SEQUENCES[type];
  return custom.length !== defaults.length || custom.some((days, index) => days !== defaults[index]);
}

export function validateDesiredRetention(value: number): number {
  if (!Number.isFinite(value) || value < MIN_DESIRED_RETENTION || value > MAX_DESIRED_RETENTION) {
    throw new RangeError("desired_retention_out_of_range");
  }
  return value;
}

export function stabilityFromInterval(intervalDays: number, desiredRetention: number): number {
  const retention = clamp(desiredRetention, EPS, 1 - EPS);
  if (intervalDays <= 0) return MIN_STABILITY_DAYS;
  return Math.max(MIN_STABILITY_DAYS, intervalDays / -Math.log(retention));
}

export function intervalFromStability(stability: number, desiredRetention: number): number {
  const retention = clamp(desiredRetention, EPS, 1 - EPS);
  return Math.max(EPS, Math.max(stability, EPS) * -Math.log(retention));
}

function customIntervalDays(configured: number, desiredRetention: number): number {
  return intervalFromStability(stabilityFromInterval(configured, DEFAULT_DESIRED_RETENTION), desiredRetention);
}

function scheduledIntervalDays(review: PointReview, type: KnowledgeType, intervals: IntervalSequences): number {
  const sequence = rounds(type, intervals);
  if (review.reviewCount === 0 && sequence[0] === 0) return 0;
  let intervalDays = intervalFromStability(review.stability, review.desiredRetention);
  if (usesCustomIntervals(type, intervals)) {
    const configured = sequence[Math.min(review.scheduledRound, sequence.length - 1)]!;
    const target = customIntervalDays(configured, review.desiredRetention);
    if (!review.scheduledAfterFailure) return target;
    intervalDays = Math.min(intervalDays, target);
  }
  if (review.scheduledAfterFailure) {
    intervalDays = Math.min(intervalDays, Math.max(intervalDays * 0.5, MIN_STABILITY_DAYS * 0.2));
  }
  return intervalDays;
}

function snapIntervalIndex(sequence: readonly number[], intervalDays: number): number {
  let nearest = 0;
  let distance = Number.POSITIVE_INFINITY;
  sequence.forEach((days, index) => {
    const gap = Math.abs(days - intervalDays);
    if (gap < distance) {
      nearest = index;
      distance = gap;
    }
  });
  return nearest;
}

export function resolvedQuality(outcome: ReviewOutcome): number {
  if (outcome.quality !== undefined) return clamp(outcome.quality, 0, 1);
  let quality = outcome.partial === true ? 0.4 : outcome.correct ? 1 : 0;
  quality -= Math.min(0.25, (outcome.hintsUsed ?? 0) * 0.08);
  quality -= Math.min(0.2, Math.max(0, (outcome.attemptCount ?? 1) - 1) * 0.05);
  return clamp(quality, 0, 1);
}

export function newPointReview(
  type: KnowledgeType,
  now: Date,
  desiredRetention: number = DEFAULT_DESIRED_RETENTION,
  intervals: IntervalSequences = INTERVAL_SEQUENCES,
): PointReview {
  const firstInterval = rounds(type, intervals)[0]!;
  const moment = wholeSecond(now);
  const desired = validateDesiredRetention(desiredRetention);
  const stability = stabilityFromInterval(firstInterval, DEFAULT_DESIRED_RETENTION);
  const initialInterval = firstInterval === 0 ? 0 : intervalFromStability(stability, desired);
  return {
    intervalIndex: 0,
    consecutiveCorrect: 0,
    consecutiveWrong: 0,
    dueAt: stamp(moment + initialInterval * DAY_MS),
    difficulty: TYPE_DIFFICULTY[type],
    stability,
    retrievability: 1,
    desiredRetention: desired,
    reviewCount: 0,
    scheduledRound: 0,
    lapseCount: 0,
    lastReviewAt: null,
    lastScheduledAt: stamp(moment),
    scheduledAfterFailure: false,
  };
}

function retrievabilityAt(review: PointReview, moment: number): number {
  const stability = Math.max(review.stability, EPS);
  const anchor = timeOf(review.lastReviewAt ?? review.dueAt);
  const elapsedDays = Math.max(0, (moment - anchor) / DAY_MS);
  return clamp(Math.exp(-elapsedDays / stability), 0, 1);
}

export function retrievability(review: PointReview, now: Date): number {
  return retrievabilityAt(review, now.getTime());
}

export function isReviewDue(review: PointReview, now: Date): boolean {
  return timeOf(review.dueAt) <= now.getTime();
}

export function forgettingRisk(review: PointReview, now: Date, hasActiveError = false): number {
  const moment = now.getTime();
  const due = timeOf(review.dueAt);
  let risk = 1 - retrievabilityAt(review, moment);
  if (moment > due) risk += Math.min((moment - due) / DAY_MS / 7, 0.25);
  if (hasActiveError) risk += 0.2;
  if (review.lapseCount > 0) risk += Math.min(0.1 * review.lapseCount, 0.2);
  return clamp(risk, 0, 1);
}

export function reviewPriority(type: KnowledgeType, hasActiveError = false): number {
  return hasActiveError ? ERROR_PRIORITY : TYPE_PRIORITY[type];
}

export function compareReviewQueue(left: ReviewQueueEntry, right: ReviewQueueEntry, now: Date): number {
  const moment = now.getTime();
  const overdueLeft = Math.max(0, moment - timeOf(left.dueAt));
  const overdueRight = Math.max(0, moment - timeOf(right.dueAt));
  return right.forgettingRisk - left.forgettingRisk || overdueRight - overdueLeft || left.priority - right.priority;
}

export function rescaleDesiredRetention(
  review: PointReview,
  type: KnowledgeType,
  desiredRetention: number,
  now: Date,
  intervals: IntervalSequences = INTERVAL_SEQUENCES,
): PointReview {
  const desired = validateDesiredRetention(desiredRetention);
  const previous = validateDesiredRetention(review.desiredRetention);
  const next: PointReview = { ...review, desiredRetention: desired };
  const ratio = Math.log(desired) / Math.log(previous);
  const moment = now.getTime();
  if (review.lastScheduledAt !== null) {
    const intervalDays = scheduledIntervalDays(next, type, intervals);
    next.dueAt = stamp(timeOf(review.lastScheduledAt) + intervalDays * DAY_MS);
    next.intervalIndex = snapIntervalIndex(rounds(type, intervals), intervalDays);
  } else if (review.lastReviewAt !== null) {
    const anchor = timeOf(review.lastReviewAt);
    next.dueAt = stamp(anchor + (timeOf(review.dueAt) - anchor) * ratio);
  } else if (timeOf(review.dueAt) > moment) {
    next.dueAt = stamp(moment + (timeOf(review.dueAt) - moment) * ratio);
  }
  return next;
}

export function scheduleMasteryReview(
  review: PointReview,
  type: KnowledgeType,
  outcome: ReviewOutcome,
  now: Date,
  desiredRetention?: number,
  intervals: IntervalSequences = INTERVAL_SEQUENCES,
): PointReview {
  const state: PointReview = desiredRetention !== undefined && desiredRetention !== review.desiredRetention
    ? rescaleDesiredRetention(review, type, desiredRetention, now, intervals)
    : { ...review };
  const eventMoment = wholeSecond(now);
  const lastReview = state.lastReviewAt === null ? null : timeOf(state.lastReviewAt);
  const moment = lastReview === null ? eventMoment : Math.max(eventMoment, lastReview);
  const quality = resolvedQuality(outcome);
  const sequence = rounds(type, intervals);

  const previousStability = Math.max(state.stability, EPS);
  const previousRetrievability = retrievabilityAt(state, moment);
  const elapsedDays = lastReview === null ? 0 : Math.max(0, moment - lastReview) / DAY_MS;
  const sameSessionDays = Math.min(
    SAME_SESSION_DAYS,
    intervalFromStability(previousStability, DEFAULT_DESIRED_RETENTION) * 0.5,
  );
  if (lastReview !== null && elapsedDays < sameSessionDays) {
    if (quality >= FAIL_QUALITY) {
      state.reviewCount += 1;
      state.lastReviewAt = stamp(moment);
      state.retrievability = 1;
      state.consecutiveWrong = 0;
      return state;
    }
    if (state.scheduledAfterFailure && (outcome.partial === true || outcome.qualitative === true)) {
      state.reviewCount += 1;
      state.lastReviewAt = stamp(moment);
      state.retrievability = Math.max(quality, 0.2);
      return state;
    }
  }
  const spacingRatio = Math.min(elapsedDays / previousStability, 4);

  const outcomeError = 1 - quality - state.difficulty;
  const surprise = previousRetrievability - quality;
  state.difficulty = clamp(state.difficulty + 0.12 * outcomeError + 0.08 * surprise, 0.05, 0.95);

  if (quality < FAIL_QUALITY) {
    state.consecutiveWrong += 1;
    state.consecutiveCorrect = 0;
    state.lapseCount += 1;
    const retentionFactor = 0.55 - 0.25 * previousRetrievability;
    const difficultyFactor = 1 - 0.25 * state.difficulty;
    state.stability = Math.max(MIN_STABILITY_DAYS * 0.1, previousStability * retentionFactor * difficultyFactor);
    state.retrievability = Math.max(quality, 0.2);
    if (state.consecutiveWrong >= 2) state.consecutiveWrong = 0;
  } else {
    state.consecutiveWrong = 0;
    state.consecutiveCorrect += 1;
    const retrievalEffort = 1 + (1 - previousRetrievability) * 1.5;
    const spacingBonus = 1 + spacingRatio * 0.15;
    const learnability = 1.35 - 0.6 * state.difficulty;
    const qualityStrength = Math.max(0, (quality - FAIL_QUALITY) / (1 - FAIL_QUALITY));
    let growth = 1 + qualityStrength * learnability * retrievalEffort * spacingBonus;
    if (quality >= 0.8 && state.consecutiveCorrect >= 2) growth *= 1.15;
    state.stability = Math.max(MIN_STABILITY_DAYS, previousStability * growth);
    state.retrievability = 1;
    if (state.consecutiveCorrect >= 2) state.consecutiveCorrect = 0;
  }

  state.reviewCount += 1;
  state.scheduledRound += 1;
  state.lastReviewAt = stamp(moment);
  state.lastScheduledAt = stamp(moment);
  state.scheduledAfterFailure = quality < FAIL_QUALITY;
  const intervalDays = scheduledIntervalDays(state, type, intervals);
  state.dueAt = stamp(moment + intervalDays * DAY_MS);
  state.intervalIndex = snapIntervalIndex(sequence, intervalDays);
  return state;
}

export function replayMasteryReviews(
  type: KnowledgeType,
  records: readonly ReviewRecord[],
  now: Date,
  desiredRetention: number = DEFAULT_DESIRED_RETENTION,
  intervals: IntervalSequences = INTERVAL_SEQUENCES,
): PointReview {
  const first = records[0];
  if (first === undefined) return newPointReview(type, now, desiredRetention, intervals);
  let review = newPointReview(type, new Date(first.at), desiredRetention, intervals);
  for (const record of records) {
    review = scheduleMasteryReview(review, type, record.outcome, new Date(record.at), undefined, intervals);
  }
  return review;
}
