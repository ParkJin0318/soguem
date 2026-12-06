import { pad2 } from "../time-text.ts";

export type TimeZoneID = string;

export const UTC: TimeZoneID = "UTC";

const DAY_MS = 86_400_000;

const formatters = new Map<TimeZoneID, Intl.DateTimeFormat>();

function formatter(zone: TimeZoneID): Intl.DateTimeFormat {
  let found = formatters.get(zone);
  if (!found) {
    found = new Intl.DateTimeFormat("en-US", {
      timeZone: zone, hourCycle: "h23",
      year: "numeric", month: "numeric", day: "numeric",
      hour: "numeric", minute: "numeric", second: "numeric",
    });
    formatters.set(zone, found);
  }
  return found;
}

export function isValidTimeZone(zone: string): boolean {
  if (zone === "") return false;
  try {
    formatter(zone);
    return true;
  } catch {
    return false;
  }
}

export function currentTimeZone(): TimeZoneID {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

export interface WallClock {
  year: number;
  month: number;
  day: number;
  hour: number;
  minute: number;
  second: number;
  weekday: number;
}

function asUTC(year: number, month: number, day: number, hour = 0, minute = 0, second = 0): number {
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  date.setUTCHours(hour, minute, second, 0);
  return date.getTime();
}

function wallClockUTC(ms: number, zone: TimeZoneID): number {
  const fields: Record<string, number> = {};
  for (const part of formatter(zone).formatToParts(new Date(ms))) {
    if (part.type !== "literal") fields[part.type] = Number(part.value);
  }
  return asUTC(
    fields.year ?? 1970, fields.month ?? 1, fields.day ?? 1,
    (fields.hour ?? 0) % 24, fields.minute ?? 0, fields.second ?? 0,
  );
}

function offsetAt(ms: number, zone: TimeZoneID): number {
  const whole = Math.floor(ms / 1000) * 1000;
  return wallClockUTC(whole, zone) - whole;
}

export function wallClock(date: Date, zone: TimeZoneID): WallClock {
  const local = new Date(wallClockUTC(Math.floor(date.getTime() / 1000) * 1000, zone));
  return {
    year: local.getUTCFullYear(), month: local.getUTCMonth() + 1, day: local.getUTCDate(),
    hour: local.getUTCHours(), minute: local.getUTCMinutes(), second: local.getUTCSeconds(),
    weekday: local.getUTCDay() + 1,
  };
}

export interface WallClockInput {
  year: number;
  month: number;
  day: number;
  hour?: number;
  minute?: number;
  second?: number;
}

export function dateFrom(input: WallClockInput, zone: TimeZoneID): Date {
  const local = asUTC(input.year, input.month, input.day, input.hour ?? 0, input.minute ?? 0, input.second ?? 0);
  const before = offsetAt(local - DAY_MS, zone);
  const after = offsetAt(local + DAY_MS, zone);
  if (before === after) return new Date(local - before);
  const early = local - Math.max(before, after);
  const late = local - Math.min(before, after);
  const earlyValid = wallClockUTC(early, zone) === local;
  const lateValid = wallClockUTC(late, zone) === local;
  if (earlyValid) return new Date(early);
  if (lateValid) return new Date(late);
  return new Date(local - before);
}

export function dayStamp(date: Date, zone: TimeZoneID): string {
  const { year, month, day } = wallClock(date, zone);
  return `${String(year).padStart(4, "0")}-${pad2(month)}-${pad2(day)}`;
}

export function startOfDay(date: Date, zone: TimeZoneID): Date {
  const { year, month, day } = wallClock(date, zone);
  return dateFrom({ year, month, day }, zone);
}

export function addDays(date: Date, days: number, zone: TimeZoneID): Date {
  const p = wallClock(date, zone);
  return dateFrom({ ...p, day: p.day + days }, zone);
}

function daysIn(year: number, month: number): number {
  return new Date(asUTC(year, month + 1, 0)).getUTCDate();
}

function addMonths(date: Date, months: number, zone: TimeZoneID): Date {
  const p = wallClock(date, zone);
  const first = new Date(asUTC(p.year, p.month + months, 1));
  const year = first.getUTCFullYear();
  const month = first.getUTCMonth() + 1;
  return dateFrom({ ...p, year, month, day: Math.min(p.day, daysIn(year, month)) }, zone);
}

export function daysInMonth(date: Date, zone: TimeZoneID): number {
  const { year, month } = wallClock(date, zone);
  return daysIn(year, month);
}

export function isSameDay(a: Date, b: Date, zone: TimeZoneID): boolean {
  const x = wallClock(a, zone);
  const y = wallClock(b, zone);
  return x.year === y.year && x.month === y.month && x.day === y.day;
}

export function startOfWeek(date: Date, zone: TimeZoneID, firstWeekday: number): Date {
  const day = startOfDay(date, zone);
  const back = (wallClock(day, zone).weekday - firstWeekday + 7) % 7;
  return addDays(day, -back, zone);
}

export function startOfMonth(date: Date, zone: TimeZoneID): Date {
  const { year, month } = wallClock(date, zone);
  return dateFrom({ year, month, day: 1 }, zone);
}

export function startOfYear(date: Date, zone: TimeZoneID): Date {
  return dateFrom({ year: wallClock(date, zone).year, month: 1, day: 1 }, zone);
}

export type CalendarUnit = "day" | "weekOfYear" | "month" | "year";

export function addUnits(unit: CalendarUnit, date: Date, value: number, zone: TimeZoneID): Date {
  switch (unit) {
    case "day": return addDays(date, value, zone);
    case "weekOfYear": return addDays(date, value * 7, zone);
    case "month": return addMonths(date, value, zone);
    case "year": return addMonths(date, value * 12, zone);
  }
}

export function unitsBetween(unit: CalendarUnit, from: Date, to: Date, zone: TimeZoneID): number {
  if (to.getTime() < from.getTime()) return -unitsBetween(unit, to, from, zone);
  const span = { day: DAY_MS, weekOfYear: 7 * DAY_MS, month: 31 * DAY_MS, year: 366 * DAY_MS }[unit];
  let n = Math.max(0, Math.floor((to.getTime() - from.getTime()) / span) - 1);
  while (addUnits(unit, from, n + 1, zone).getTime() <= to.getTime()) n += 1;
  return n;
}
