import { icsDate, type ICSDate } from "./ics-parser.ts";
import {
  UTC, addDays, addUnits, dateFrom, daysInMonth, startOfDay, startOfMonth, startOfWeek, startOfYear,
  unitsBetween, wallClock, type CalendarUnit, type TimeZoneID,
} from "./zoned-calendar.ts";
import { strictInt, swiftSplit } from "../strings.ts";

const RECURRENCE_FREQUENCIES = ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"] as const;
export type RecurrenceFrequency = (typeof RECURRENCE_FREQUENCIES)[number];

export interface WeekdayRule {
  readonly ordinal?: number;
  readonly weekday: number;
}

export interface RecurrenceRule {
  frequency: RecurrenceFrequency;
  interval: number;
  until?: ICSDate;
  count?: number;
  byDay: WeekdayRule[];
  byMonthDay: number[];
  weekStart: number;
}

const WEEKDAYS: Record<string, number> = { SU: 1, MO: 2, TU: 3, WE: 4, TH: 5, FR: 6, SA: 7 };

export function parseRecurrenceRule(value: string): RecurrenceRule | null {
  const parts: Record<string, string> = {};
  for (const pair of swiftSplit(value, ";")) {
    const kv = swiftSplit(pair, "=", 1);
    const [key, raw] = kv;
    if (kv.length === 2 && key !== undefined && raw !== undefined) parts[key.toUpperCase()] = raw;
  }
  const frequency = parts.FREQ?.toUpperCase() as RecurrenceFrequency | undefined;
  if (frequency === undefined || !RECURRENCE_FREQUENCIES.includes(frequency)) return null;

  const rule: RecurrenceRule = {
    frequency,
    interval: Math.max(1, (parts.INTERVAL === undefined ? null : strictInt(parts.INTERVAL)) ?? 1),
    byDay: swiftSplit(parts.BYDAY ?? "", ",").flatMap((token): WeekdayRule[] => {
      const weekday = WEEKDAYS[token.slice(-2).toUpperCase()];
      if (weekday === undefined) return [];
      const prefix = token.slice(0, -2);
      const ordinal = prefix === "" ? null : strictInt(prefix);
      return [ordinal === null ? { weekday } : { ordinal, weekday }];
    }),
    byMonthDay: swiftSplit(parts.BYMONTHDAY ?? "", ",").flatMap((token) => {
      const day = strictInt(token);
      return day === null ? [] : [day];
    }),
    weekStart: (parts.WKST === undefined ? undefined : WEEKDAYS[parts.WKST.toUpperCase()]) ?? 2,
  };
  const until = parts.UNTIL === undefined ? null : icsDate({ name: "UNTIL", params: {}, value: parts.UNTIL }, UTC, UTC);
  if (until) rule.until = until;
  const count = parts.COUNT === undefined ? null : strictInt(parts.COUNT);
  if (count !== null) rule.count = count;
  return rule;
}

export function ruleOccurrences(rule: RecurrenceRule, start: ICSDate, from: Date, to: Date): Date[] {
  const zone = start.timeZone;
  const time = wallClock(start.date, zone);
  const limit = untilLimit(rule, zone);
  const maxPeriods = 10_000;

  let anchor: Date;
  let component: CalendarUnit;
  switch (rule.frequency) {
    case "DAILY":
      anchor = startOfDay(start.date, zone);
      component = "day";
      break;
    case "WEEKLY":
      anchor = startOfWeek(start.date, zone, rule.weekStart);
      component = "weekOfYear";
      break;
    case "MONTHLY":
      anchor = startOfMonth(start.date, zone);
      component = "month";
      break;
    case "YEARLY":
      anchor = startOfYear(start.date, zone);
      component = "year";
      break;
  }

  let period = 0;
  if (rule.count === undefined) {
    const distance = unitsBetween(component, anchor, from, zone);
    period = Math.max(0, Math.trunc(distance / rule.interval) - 1);
  }

  const out: Date[] = [];
  let emitted = 0;
  for (let round = 0; round < maxPeriods; round += 1) {
    const periodStart = addUnits(component, anchor, period * rule.interval, zone);
    if (periodStart.getTime() >= to.getTime()) break;
    if (limit && periodStart.getTime() > limit.getTime()) break;
    for (const day of daysIn(rule, periodStart, start.date, zone)) {
      const { year, month, day: dayOfMonth } = wallClock(day, zone);
      const occurrence = dateFrom(
        { year, month, day: dayOfMonth, hour: time.hour, minute: time.minute, second: time.second }, zone,
      );
      if (occurrence.getTime() < start.date.getTime()) continue;
      if (limit && occurrence.getTime() > limit.getTime()) return out;
      emitted += 1;
      if (rule.count !== undefined && emitted > rule.count) return out;
      if (occurrence.getTime() >= from.getTime() && occurrence.getTime() < to.getTime()) out.push(occurrence);
    }
    period += 1;
  }
  return out;
}

function daysIn(rule: RecurrenceRule, periodStart: Date, start: Date, zone: TimeZoneID): Date[] {
  const day = (offset: number, base: Date) => addDays(base, offset, zone);
  switch (rule.frequency) {
    case "DAILY": {
      const weekday = wallClock(periodStart, zone).weekday;
      if (rule.byDay.length > 0 && !rule.byDay.some((entry) => entry.weekday === weekday)) return [];
      return [periodStart];
    }
    case "WEEKLY": {
      const weekdays = rule.byDay.length === 0 ? [wallClock(start, zone).weekday] : rule.byDay.map((entry) => entry.weekday);
      return weekdays
        .map((weekday) => (weekday - rule.weekStart + 7) % 7)
        .sort((a, b) => a - b)
        .map((offset) => day(offset, periodStart));
    }
    case "MONTHLY": {
      const length = daysInMonth(periodStart, zone);
      const picked: number[] = [];
      if (rule.byDay.length > 0) {
        const firstWeekday = wallClock(periodStart, zone).weekday;
        for (const entry of rule.byDay) {
          const firstOffset = (entry.weekday - firstWeekday + 7) % 7;
          const all: number[] = [];
          for (let offset = firstOffset; offset < length; offset += 7) all.push(offset);
          if (entry.ordinal !== undefined) {
            const index = entry.ordinal > 0 ? entry.ordinal - 1 : all.length + entry.ordinal;
            const found = all[index];
            if (index >= 0 && found !== undefined) picked.push(found);
          } else {
            picked.push(...all);
          }
        }
      } else {
        const days = rule.byMonthDay.length === 0 ? [wallClock(start, zone).day] : rule.byMonthDay;
        for (const d of days) {
          const offset = d > 0 ? d - 1 : length + d;
          if (offset >= 0 && offset < length) picked.push(offset);
        }
      }
      return [...new Set(picked)].sort((a, b) => a - b).map((offset) => day(offset, periodStart));
    }
    case "YEARLY": {
      const source = wallClock(start, zone);
      const date = dateFrom({ year: wallClock(periodStart, zone).year, month: source.month, day: source.day }, zone);
      if (wallClock(date, zone).day !== source.day) return [];
      return [date];
    }
  }
}

function untilLimit(rule: RecurrenceRule, zone: TimeZoneID): Date | null {
  const until = rule.until;
  if (!until) return null;
  if (!until.isDateOnly) return until.date;
  const { year, month, day } = wallClock(until.date, until.timeZone);
  return dateFrom({ year, month, day, hour: 23, minute: 59, second: 59 }, zone);
}
