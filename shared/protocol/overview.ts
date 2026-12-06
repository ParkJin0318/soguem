import type { NoteRun } from "../calendar/calendar-event-text.ts";

export type { NoteRun };

export const OVERVIEW_TOPICS = {
  calendar: "overview.calendar",
} as const;

export const OVERVIEW_INTENTS = {
  calendarLoad: "overview.calendar.load",
  calendarWeek: "overview.calendar.week",
} as const;

export interface LoadArgs {
  force?: boolean;
}

export interface CalendarValue {
  state: "idle" | "loading" | "loaded" | "failed" | "unconfigured";
  message?: string;
  hasSchedule: boolean;
  revision: number;
}

export interface CalendarWeekArgs {
  anchor: string;
}

export interface CalendarOccurrenceValue {
  key: string;
  title: string;
  timeLabel: string;
  isPrivate: boolean;
  isRecurring: boolean;
  isTentative: boolean;
  detailTimeLabel: string;
  recurrenceSummary?: string;
  meetingURL?: string;
  location: string;
  notes: NoteRun[];
}

export interface CalendarDayValue {
  date: string;
  isToday: boolean;
  dayNumber: string;
  weekdaySymbol: string;
  tone: "red" | "blue" | "default";
  holidayName?: string;
  occurrences: CalendarOccurrenceValue[];
}

export interface CalendarWeekValue {
  rangeLabel: string;
  previousAnchor: string;
  nextAnchor: string;
  hasSchedule: boolean;
  days: CalendarDayValue[];
}
