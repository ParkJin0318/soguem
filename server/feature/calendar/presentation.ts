import { detailTimeLabel, linkedNotes } from "../../../shared/calendar/calendar-event-text.ts";
import {
  dayNumber, isRedDay, isSaturday, occurrenceID, occurrences, rangeLabel, scheduleFromEvents, timeLabel, week, weekdaySymbol,
  type CalendarOccurrence, type CalendarSchedule,
} from "../../../shared/calendar/calendar-schedule.ts";
import { addDays, wallClock, type TimeZoneID } from "../../../shared/calendar/zoned-calendar.ts";
import type { AppCalendarEvent, AppCalendarEvents } from "../../../tools/src/app/protocol.ts";
import { toISO } from "../../../shared/time.ts";
import type { CalendarDayValue, CalendarOccurrenceValue, CalendarValue, CalendarWeekValue } from "../../../shared/protocol/overview.ts";
import type { CalendarState } from "./calendar-store.ts";
import { pad2 } from "../../../shared/time-text.ts";

export function calendarValue(state: CalendarState, hasSchedule: boolean, revision: number): CalendarValue {
  return {
    state: state.kind,
    ...(state.kind === "failed" ? { message: state.message } : {}),
    hasSchedule, revision,
  };
}

function occurrenceValue(occurrence: CalendarOccurrence, dayStart: Date, timeZone: TimeZoneID): CalendarOccurrenceValue {
  return {
    key: `${dayStart.getTime() / 1000}|${occurrenceID(occurrence)}`,
    title: occurrence.title,
    timeLabel: timeLabel(occurrence, timeZone),
    isPrivate: occurrence.isPrivate, isRecurring: occurrence.isRecurring, isTentative: occurrence.isTentative,
    detailTimeLabel: detailTimeLabel(occurrence, timeZone),
    ...(occurrence.recurrenceSummary === undefined ? {} : { recurrenceSummary: occurrence.recurrenceSummary }),
    ...(occurrence.meetingURL === undefined ? {} : { meetingURL: occurrence.meetingURL }),
    location: occurrence.location,
    notes: linkedNotes(occurrence),
  };
}

export function calendarWeekValue(input: {
  schedule: CalendarSchedule | undefined;
  holidays: CalendarSchedule | undefined;
  anchor: Date;
  timeZone: TimeZoneID;
  now: Date;
}): CalendarWeekValue {
  const { anchor, timeZone, now } = input;
  const days = week(input.schedule ?? scheduleFromEvents([]), {
    containing: anchor, timeZone, now,
    ...(input.holidays === undefined ? {} : { holidays: input.holidays }),
  });
  return {
    rangeLabel: rangeLabel(days, timeZone),
    previousAnchor: addDays(anchor, -7, timeZone).toISOString(),
    nextAnchor: addDays(anchor, 7, timeZone).toISOString(),
    hasSchedule: input.schedule !== undefined,
    days: days.map((day): CalendarDayValue => {
      return {
        date: day.date.toISOString(),
        isToday: day.isToday,
        dayNumber: dayNumber(day, timeZone),
        weekdaySymbol: weekdaySymbol(day),
        tone: isRedDay(day) ? "red" : isSaturday(day) ? "blue" : "default",
        ...(day.holidayName === undefined ? {} : { holidayName: day.holidayName }),
        occurrences: day.occurrences.map((occurrence) => occurrenceValue(occurrence, day.date, timeZone)),
      };
    }),
  };
}

export function appCalendarEvents(input: {
  schedule: CalendarSchedule | undefined;
  state: CalendarState;
  from: Date;
  to: Date;
  timeZone: TimeZoneID;
}): AppCalendarEvents {
  const { schedule, state, from, to, timeZone } = input;
  const range = { timeZone, from: toISO(from), to: toISO(to) };
  if (schedule === undefined) {
    switch (state.kind) {
      case "unconfigured": return { state: "unconfigured", ...range, events: [] };
      case "failed": return { state: "failed", message: state.message, ...range, events: [] };
      case "idle":
      case "loading":
      case "loaded":
        return { state: "loading", ...range, events: [] };
    }
  }
  return {
    state: "ready",
    ...(state.kind === "failed" ? { message: state.message } : {}),
    ...range,
    events: occurrences(schedule, from, to).map((occurrence) => appCalendarEvent(occurrence, timeZone)),
  };
}

function appCalendarEvent(occurrence: CalendarOccurrence, timeZone: TimeZoneID): AppCalendarEvent {
  const day = wallClock(occurrence.start, timeZone);
  const event: AppCalendarEvent = {
    id: occurrenceID(occurrence),
    title: occurrence.title,
    date: `${day.year}-${pad2(day.month)}-${pad2(day.day)}`,
    timeLabel: timeLabel(occurrence, timeZone),
    start: toISO(occurrence.start),
    end: toISO(occurrence.end),
    allDay: occurrence.isAllDay,
    isPrivate: occurrence.isPrivate,
    isTentative: occurrence.isTentative,
    isRecurring: occurrence.isRecurring,
  };
  if (occurrence.location !== "") event.location = occurrence.location;
  if (occurrence.meetingURL !== undefined) event.meetingURL = occurrence.meetingURL;
  if (occurrence.notes.trim() !== "") event.notes = occurrence.notes;
  if (occurrence.recurrenceSummary !== undefined) event.recurrence = occurrence.recurrenceSummary;
  return event;
}
