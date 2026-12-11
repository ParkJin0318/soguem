import { z } from "zod";
import { addDays, isValidTimeZone, startOfDay } from "../calendar/zoned-calendar.ts";
import { toISO } from "../time.ts";

const DAY_MS = 86_400_000;

export const INITIAL_INTERVAL_DAYS = 1;
export const INITIAL_EASE = 2.5;
export const MIN_EASE = 1.3;
export const MAX_EASE = 3;
export const AGAIN_INTERVAL_DAYS = 10 / 1440;
export const FIRST_PASS_INTERVAL_DAYS = 3;
export const MAX_INTERVAL_DAYS = 365;

export const reviewRatingSchema = z.enum(["again", "hard", "good", "easy"]);
export type ReviewRating = z.infer<typeof reviewRatingSchema>;

export const reviewStateSchema = z.object({
  intervalDays: z.number(),
  ease: z.number(),
  streak: z.number().int(),
  lapses: z.number().int(),
  dueAt: z.string(),
  lastReviewAt: z.string().nullable(),
  reviewCount: z.number().int(),
  version: z.number().int(),
});
export type ReviewState = z.infer<typeof reviewStateSchema>;

export function newReviewState(now: Date): ReviewState {
  return {
    intervalDays: INITIAL_INTERVAL_DAYS,
    ease: INITIAL_EASE,
    streak: 0,
    lapses: 0,
    dueAt: toISO(now),
    lastReviewAt: null,
    reviewCount: 0,
    version: 0,
  };
}

function roundThousandths(value: number): number {
  const sixteenths = value * 16;
  if (Number.isInteger(sixteenths) && Math.abs(sixteenths % 2) === 1) {
    const below = Math.floor(value * 1000);
    return (below % 2 === 0 ? below : below + 1) / 1000;
  }
  return Number(value.toFixed(3));
}

export function scheduleReview(state: ReviewState, rating: ReviewRating, now: Date): ReviewState {
  let interval = state.intervalDays;
  let ease = state.ease;
  let streak = state.streak;
  let lapses = state.lapses;
  if (rating === "again") {
    interval = AGAIN_INTERVAL_DAYS;
    streak = 0;
    lapses += 1;
    ease = Math.max(MIN_EASE, ease - 0.2);
  } else if (rating === "hard") {
    interval = Math.max(1, interval * 1.2);
    ease = Math.max(MIN_EASE, ease - 0.15);
    streak = 0;
  } else {
    interval = interval <= 1 || state.reviewCount === 0 ? FIRST_PASS_INTERVAL_DAYS : interval * ease;
    if (rating === "easy") {
      interval *= 1.3;
      ease = Math.min(MAX_EASE, ease + 0.15);
    }
    streak += 1;
  }
  interval = Math.min(MAX_INTERVAL_DAYS, roundThousandths(interval));
  return {
    intervalDays: interval,
    ease,
    streak,
    lapses,
    dueAt: toISO(new Date(now.getTime() + interval * DAY_MS)),
    lastReviewAt: toISO(now),
    reviewCount: state.reviewCount + 1,
    version: state.version + 1,
  };
}

export function isDue(state: ReviewState, now: Date): boolean {
  return new Date(state.dueAt).getTime() <= now.getTime();
}

export interface DayBounds {
  start: Date;
  end: Date;
}

export function dayBounds(timeZone: string, now: Date): DayBounds {
  if (!isValidTimeZone(timeZone)) throw new RangeError("unknown_timezone");
  const start = startOfDay(now, timeZone);
  return { start, end: addDays(start, 1, timeZone) };
}
