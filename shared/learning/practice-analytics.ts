import { addDays, dayStamp, isValidTimeZone, startOfDay } from "../calendar/zoned-calendar.ts";
import type { ReviewRating } from "./practice-scheduler.ts";

export interface PracticeReviewEvent {
  at: string;
  rating: ReviewRating;
  correct: boolean;
}

export const ANALYTICS_WINDOWS = [7, 30, 90] as const;

export interface PracticeCounts {
  reviews: number;
  correct: number;
  mistakes: number;
}

export interface PracticeDay extends PracticeCounts {
  date: string;
}

export interface PracticeAnalytics {
  timeZone: string;
  days: number;
  startDate: string;
  endDate: string;
  daily: PracticeDay[];
  totals: PracticeCounts;
  accuracy: number | null;
  streak: number;
}

function requireZone(timeZone: string): void {
  if (!isValidTimeZone(timeZone)) throw new RangeError("unknown_timezone");
}

function isMistake(event: PracticeReviewEvent): boolean {
  return !event.correct || event.rating === "again";
}

function eventTime(event: PracticeReviewEvent): number {
  return new Date(event.at).getTime();
}

export function reviewAccuracy(events: readonly PracticeReviewEvent[]): number | null {
  if (events.length === 0) return null;
  return events.filter((event) => event.correct).length / events.length;
}

export function dailyReviewCounts(
  events: readonly PracticeReviewEvent[],
  now: Date,
  timeZone: string,
  days: number,
): PracticeDay[] {
  requireZone(timeZone);
  if (!Number.isInteger(days) || days < 1) throw new RangeError("invalid_days");
  const today = startOfDay(now, timeZone);
  const daily = new Map<string, PracticeDay>();
  for (let back = days - 1; back >= 0; back -= 1) {
    const date = dayStamp(addDays(today, -back, timeZone), timeZone);
    daily.set(date, { date, reviews: 0, correct: 0, mistakes: 0 });
  }
  const start = addDays(today, -(days - 1), timeZone).getTime();
  const end = now.getTime();
  for (const event of events) {
    const at = eventTime(event);
    if (Number.isNaN(at) || at < start || at > end) continue;
    const day = daily.get(dayStamp(new Date(at), timeZone));
    if (day === undefined) continue;
    day.reviews += 1;
    if (event.correct) day.correct += 1;
    if (isMistake(event)) day.mistakes += 1;
  }
  return [...daily.values()];
}

export function reviewStreak(events: readonly PracticeReviewEvent[], now: Date, timeZone: string): number {
  requireZone(timeZone);
  const end = now.getTime();
  const active = new Set<string>();
  for (const event of events) {
    const at = eventTime(event);
    if (!Number.isNaN(at) && at <= end) active.add(dayStamp(new Date(at), timeZone));
  }
  const today = startOfDay(now, timeZone);
  let back = active.has(dayStamp(today, timeZone)) ? 0 : 1;
  let streak = 0;
  while (active.has(dayStamp(addDays(today, -back, timeZone), timeZone))) {
    streak += 1;
    back += 1;
  }
  return streak;
}

export function practiceAnalytics(
  events: readonly PracticeReviewEvent[],
  now: Date,
  timeZone: string,
  days: number = ANALYTICS_WINDOWS[0],
): PracticeAnalytics {
  const daily = dailyReviewCounts(events, now, timeZone, days);
  const totals: PracticeCounts = { reviews: 0, correct: 0, mistakes: 0 };
  for (const day of daily) {
    totals.reviews += day.reviews;
    totals.correct += day.correct;
    totals.mistakes += day.mistakes;
  }
  return {
    timeZone,
    days,
    startDate: daily[0]!.date,
    endDate: daily[daily.length - 1]!.date,
    daily,
    totals,
    accuracy: totals.reviews === 0 ? null : totals.correct / totals.reviews,
    streak: reviewStreak(events, now, timeZone),
  };
}
