import { isPrivate, recurrenceSummary, splitMeeting } from "./calendar-event-text.ts";
import { parseICS, type ICSDate, type ICSEvent } from "./ics-parser.ts";
import { ruleOccurrences } from "./recurrence-rule.ts";
import { addDays, currentTimeZone, isSameDay, startOfWeek, wallClock, type TimeZoneID } from "./zoned-calendar.ts";
import { compareScalars } from "../strings.ts";
import { hourMinute } from "../time-text.ts";
import { dateFormatter, t } from "../i18n.ts";

export interface CalendarOccurrence {
  readonly uid: string;
  readonly title: string;
  readonly location: string;
  readonly start: Date;
  readonly end: Date;
  readonly isAllDay: boolean;
  readonly isTentative: boolean;
  readonly isRecurring: boolean;
  readonly recurrenceSummary?: string;
  readonly meetingURL?: string;
  readonly notes: string;
  readonly isPrivate: boolean;
}

export function occurrenceID(occurrence: CalendarOccurrence): string {
  const seconds = occurrence.start.getTime() / 1000;
  return `${occurrence.uid}|${Number.isInteger(seconds) ? seconds.toFixed(1) : seconds}`;
}

export function timeLabel(occurrence: CalendarOccurrence, timeZone: TimeZoneID): string {
  if (occurrence.isAllDay) return t("All day");
  const hm = (date: Date) => {
    const p = wallClock(date, timeZone);
    return hourMinute(p.hour, p.minute);
  };
  return `${hm(occurrence.start)}~${hm(occurrence.end)}`;
}

const SUNDAY_UTC = Date.UTC(2023, 0, 1);

function weekdayDate(weekday: number): number {
  return SUNDAY_UTC + (weekday - 1) * 86_400_000;
}

export function weekdayShortName(weekday: number): string {
  return dateFormatter({ weekday: "short", timeZone: "UTC" }).format(weekdayDate(weekday));
}

export function weekdayName(weekday: number): string {
  return dateFormatter({ weekday: "long", timeZone: "UTC" }).format(weekdayDate(weekday));
}

export interface CalendarDay {
  readonly date: Date;
  readonly isToday: boolean;
  readonly weekday: number;
  readonly holidayName?: string;
  readonly occurrences: CalendarOccurrence[];
}

export function isSunday(day: CalendarDay): boolean {
  return day.weekday === 1;
}

export function isSaturday(day: CalendarDay): boolean {
  return day.weekday === 7;
}

export function isRedDay(day: CalendarDay): boolean {
  return isSunday(day) || day.holidayName !== undefined;
}

export function dayNumber(day: CalendarDay, timeZone: TimeZoneID): string {
  return String(wallClock(day.date, timeZone).day);
}

export function weekdaySymbol(day: CalendarDay): string {
  return weekdayShortName(day.weekday);
}

export function rangeLabel(days: readonly CalendarDay[], timeZone: TimeZoneID): string {
  const first = days[0];
  const last = days[days.length - 1];
  if (!first || !last) return "";
  const a = wallClock(first.date, timeZone);
  const b = wallClock(last.date, timeZone);
  const head = `${a.year}.${a.month}.${a.day}`;
  const tail = a.year === b.year ? `${b.month}.${b.day}` : `${b.year}.${b.month}.${b.day}`;
  return `${head} – ${tail}`;
}

export interface CalendarSchedule {
  readonly masters: readonly ICSEvent[];
  readonly overrides: ReadonlyMap<string, ReadonlyMap<number, ICSEvent>>;
  readonly seriesByUID: ReadonlyMap<string, ICSEvent>;
}

export function scheduleFromEvents(events: readonly ICSEvent[]): CalendarSchedule {
  const masters: ICSEvent[] = [];
  const overrides = new Map<string, Map<number, ICSEvent>>();
  for (const event of events) {
    if (event.recurrenceID) {
      let byStart = overrides.get(event.uid);
      if (!byStart) {
        byStart = new Map();
        overrides.set(event.uid, byStart);
      }
      byStart.set(event.recurrenceID.date.getTime(), event);
    } else {
      masters.push(event);
    }
  }
  const seriesByUID = new Map<string, ICSEvent>();
  for (const master of masters) {
    if (master.rrule && !seriesByUID.has(master.uid)) seriesByUID.set(master.uid, master);
  }
  return { masters, overrides, seriesByUID };
}

export function scheduleFromICS(ics: string, timeZone: TimeZoneID = currentTimeZone()): CalendarSchedule {
  return scheduleFromEvents(parseICS(ics, timeZone));
}

export function holidaySchedule(ics: string, timeZone: TimeZoneID = currentTimeZone()): CalendarSchedule {
  return scheduleFromEvents(parseICS(ics, timeZone).filter((event) => !event.description.startsWith("기념일")));
}

function byStartThenTitle(a: CalendarOccurrence, b: CalendarOccurrence): number {
  return a.start.getTime() - b.start.getTime() || compareScalars(a.title, b.title);
}

export function occurrences(schedule: CalendarSchedule, from: Date, to: Date): CalendarOccurrence[] {
  const out: CalendarOccurrence[] = [];
  for (const master of schedule.masters) {
    if (master.status === "cancelled") continue;
    const length = duration(master);
    if (!master.rrule) {
      const end = new Date(master.start.date.getTime() + length);
      if (overlaps(master.start.date, end, from, to)) {
        out.push(occurrence(schedule, master, master.start.date, false));
      }
      continue;
    }
    const starts = ruleOccurrences(master.rrule, master.start, new Date(from.getTime() - length), to);
    const replaced = schedule.overrides.get(master.uid);
    for (const start of starts) {
      if (replaced?.has(start.getTime())) continue;
      if (isExcluded(start, master.exdates)) continue;
      const end = new Date(start.getTime() + length);
      if (overlaps(start, end, from, to)) out.push(occurrence(schedule, master, start, true));
    }
  }
  for (const byStart of schedule.overrides.values()) {
    for (const event of byStart.values()) {
      if (event.status === "cancelled") continue;
      const end = new Date(event.start.date.getTime() + duration(event));
      if (overlaps(event.start.date, end, from, to)) {
        out.push(occurrence(schedule, event, event.start.date, true));
      }
    }
  }
  return out.sort(byStartThenTitle);
}

export interface WeekOptions {
  containing: Date;
  timeZone: TimeZoneID;
  now: Date;
  holidays?: CalendarSchedule;
}

export function week(schedule: CalendarSchedule, options: WeekOptions): CalendarDay[] {
  const zone = options.timeZone;
  const weekStart = startOfWeek(options.containing, zone, 1);
  const weekEnd = addDays(weekStart, 7, zone);

  const all = occurrences(schedule, weekStart, weekEnd);
  const holidayList = options.holidays
    ? occurrences(options.holidays, weekStart, weekEnd).filter((item) => item.isAllDay)
    : [];

  const days: CalendarDay[] = [];
  for (let offset = 0; offset < 7; offset += 1) {
    const dayStart = addDays(weekStart, offset, zone);
    const dayEnd = addDays(dayStart, 1, zone);
    const onDay = all
      .filter((item) => overlaps(item.start, item.end, dayStart, dayEnd))
      .sort((a, b) => (a.isAllDay !== b.isAllDay ? (a.isAllDay ? -1 : 1) : byStartThenTitle(a, b)));
    const holiday = holidayList
      .filter((item) => overlaps(item.start, item.end, dayStart, dayEnd))
      .map((item) => item.title);
    days.push({
      date: dayStart,
      isToday: isSameDay(dayStart, options.now, zone),
      weekday: wallClock(dayStart, zone).weekday,
      ...(holiday.length === 0 ? {} : { holidayName: holiday.join(", ") }),
      occurrences: onDay,
    });
  }
  return days;
}

function occurrence(schedule: CalendarSchedule, event: ICSEvent, start: Date, recurring: boolean): CalendarOccurrence {
  const series = schedule.seriesByUID.get(event.uid);
  const { meetingURL, notes } = splitMeeting(event.description);
  const hidden = isPrivate(event);
  const summary = series?.rrule ? recurrenceSummary(series.rrule, series.start) : undefined;
  return {
    uid: event.uid,
    title: hidden ? t("Busy") : event.summary,
    location: event.location,
    start,
    end: new Date(start.getTime() + duration(event)),
    isAllDay: event.start.isDateOnly,
    isTentative: event.status === "tentative",
    isRecurring: recurring || series !== undefined,
    ...(summary === undefined ? {} : { recurrenceSummary: summary }),
    ...(meetingURL === undefined ? {} : { meetingURL }),
    notes,
    isPrivate: hidden,
  };
}

function duration(event: ICSEvent): number {
  if (event.end && event.end.date.getTime() > event.start.date.getTime()) {
    return event.end.date.getTime() - event.start.date.getTime();
  }
  return event.start.isDateOnly ? 86_400_000 : 0;
}

function overlaps(start: Date, end: Date, from: Date, to: Date): boolean {
  const [s, e, f, t] = [start.getTime(), end.getTime(), from.getTime(), to.getTime()];
  return s === e ? s >= f && s < t : s < t && e > f;
}

function isExcluded(start: Date, exdates: readonly ICSDate[]): boolean {
  return exdates.some((ex) => {
    if (ex.date.getTime() === start.getTime()) return true;
    if (!ex.isDateOnly) return false;
    return isSameDay(ex.date, start, ex.timeZone);
  });
}
