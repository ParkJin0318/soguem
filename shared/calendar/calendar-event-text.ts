import { weekdayName, weekdayShortName, type CalendarOccurrence } from "./calendar-schedule.ts";
import { type ICSDate, type ICSEvent } from "./ics-parser.ts";
import type { RecurrenceRule } from "./recurrence-rule.ts";
import { addDays, isSameDay, startOfDay, unitsBetween, wallClock, type TimeZoneID } from "./zoned-calendar.ts";
import { trimWhitespaces } from "../strings.ts";
import { monthName, pad2 } from "../time-text.ts";
import { t } from "../i18n.ts";

const BOILERPLATE_PREFIXES = ["Video meeting link is included", "Meeting link:", "If the link is invalid"];
const MEETING_HOSTS = ["meet.google.com", "zoom.us", "teams.microsoft.com", "teams.live.com", "webex.com"];

interface LinkMatch {
  readonly start: number;
  readonly end: number;
  readonly url: string;
}

function httpLinks(text: string): LinkMatch[] {
  const out: LinkMatch[] = [];
  for (const match of text.matchAll(/https?:\/\/[^\s<>"]+/gi)) {
    let url = match[0];
    for (;;) {
      const trimmed = url.replace(/[.,;:!?'"」』》〉]+$/u, "");
      const last = trimmed[trimmed.length - 1];
      const opener = last === ")" ? "(" : last === "]" ? "[" : last === "}" ? "{" : null;
      const next = opener !== null && last !== undefined && count(trimmed, opener) < count(trimmed, last)
        ? trimmed.slice(0, -1)
        : trimmed;
      if (next === url) break;
      url = next;
    }
    const encoded = url.replace(/[^\x00-\x7F]+/g, (text) => encodeURIComponent(text));
    out.push({ start: match.index, end: match.index + url.length, url: encoded });
  }
  return out;
}

function count(text: string, ch: string): number {
  return text.split(ch).length - 1;
}

function host(url: string): string | null {
  try {
    return new URL(url).hostname.toLowerCase() || null;
  } catch {
    return null;
  }
}

export function splitMeeting(description: string): { meetingURL?: string; notes: string } {
  let meeting: string | undefined;
  const kept: string[] = [];
  for (const line of description.split("\n")) {
    const trimmed = trimWhitespaces(line);
    const prefix = BOILERPLATE_PREFIXES.find((candidate) => trimmed.startsWith(candidate));
    if (prefix === undefined) {
      kept.push(line);
      continue;
    }
    if (prefix === "Meeting link:" && meeting === undefined) {
      meeting = httpLinks(trimmed.slice(prefix.length))[0]?.url;
    }
  }
  const notes = kept.join("\n").trim();
  if (meeting === undefined) {
    meeting = httpLinks(notes).find(({ url }) => {
      const name = host(url);
      return name !== null && MEETING_HOSTS.some((known) => name === known || name.endsWith(`.${known}`));
    })?.url;
  }
  return meeting === undefined ? { notes } : { meetingURL: meeting, notes };
}

export function isPrivate(event: ICSEvent): boolean {
  return event.isPrivateClass || (event.summary === "Busy" && event.location === "" && event.description === "");
}

export function recurrenceSummary(rule: RecurrenceRule, start: ICSDate): string {
  const local = wallClock(start.date, start.timeZone);
  const n = rule.interval;
  switch (rule.frequency) {
    case "DAILY":
      return n === 1 ? t("Daily") : t("Every {n} days", { n });
    case "WEEKLY": {
      const every = n === 1 ? t("Weekly") : n === 2 ? t("Every other week") : t("Every {n} weeks", { n });
      const days = rule.byDay.length === 0 ? [local.weekday] : rule.byDay.map((day) => day.weekday);
      const ordered = [...new Set(days)].sort((a, b) => ((a + 5) % 7) - ((b + 5) % 7));
      if (ordered.join(",") === "2,3,4,5,6") return t("{every} on weekdays", { every });
      return t("{every} on {days}", { every, days: ordered.map(weekdayName).join(", "), shortDays: ordered.map(weekdayShortName).join(", ") });
    }
    case "MONTHLY": {
      const every = n === 1 ? t("Monthly") : t("Every {n} months", { n });
      if (rule.byDay.length > 0) {
        const parts = rule.byDay.map((day) => {
          const weekday = weekdayName(day.weekday);
          if (day.ordinal === undefined) return t("every {weekday}", { weekday });
          if (day.ordinal === -1) return t("the last {weekday}", { weekday });
          if (day.ordinal < 0) return t("the {n, selectordinal, one {#st} two {#nd} few {#rd} other {#th}} to last {weekday}", { n: -day.ordinal, weekday });
          return t("the {n, selectordinal, =1 {first} =2 {second} =3 {third} =4 {fourth} =5 {fifth} one {#st} two {#nd} few {#rd} other {#th}} {weekday}", { n: day.ordinal, weekday });
        });
        return t("{every} on {parts}", { every, parts: parts.join(", ") });
      }
      const days = rule.byMonthDay.length === 0 ? [local.day] : rule.byMonthDay;
      const named = days.map((day) => (day === -1 ? t("the last day")
        : day < 0 ? t("the {n, selectordinal, one {#st} two {#nd} few {#rd} other {#th}} to last day", { n: -day })
        : t("the {day, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}", { day }))).join(", ");
      return t("{every} on {named}", { every, named });
    }
    case "YEARLY": {
      const every = n === 1 ? t("Yearly") : t("Every {n} years", { n });
      return t("{every} on {monthName} {day}", { every, monthName: monthName(local.month), month: local.month, day: local.day });
    }
  }
}

export function detailTimeLabel(occurrence: CalendarOccurrence, timeZone: TimeZoneID): string {
  const { start, end } = occurrence;
  const day = (date: Date) => {
    const p = wallClock(date, timeZone);
    return t("{weekday}, {monthName} {day}, {year}", { weekday: weekdayShortName(p.weekday), monthName: monthName(p.month), month: p.month, day: p.day, year: p.year });
  };
  const clock = (date: Date) => {
    const p = wallClock(date, timeZone);
    const h12 = p.hour % 12 === 0 ? 12 : p.hour % 12;
    const parts = { hour: h12, paddedHour: pad2(h12), minute: pad2(p.minute) };
    return p.hour < 12 ? t("{hour}:{minute} AM", parts) : t("{hour}:{minute} PM", parts);
  };
  if (occurrence.isAllDay) {
    const lastDay = addDays(end, -1, timeZone);
    const days = unitsBetween("day", start, end, timeZone);
    return days <= 1 ? day(start) : t("{start} - {lastDay} ({days, plural, one {# day} other {# days}})", { start: day(start), lastDay: day(lastDay), days });
  }
  if (end.getTime() <= start.getTime()) return `${day(start)} ${clock(start)}`;
  const sameDay = isSameDay(start, end, timeZone)
    || (end.getTime() === startOfDay(end, timeZone).getTime() && isSameDay(start, new Date(end.getTime() - 1000), timeZone));
  const tail = sameDay ? clock(end) : `${day(end)} ${clock(end)}`;
  const minutes = Math.trunc((end.getTime() - start.getTime()) / 60_000);
  const h = Math.trunc(minutes / 60);
  const m = minutes % 60;
  const length = h === 0 ? t("{m} min", { m }) : m === 0 ? t("{h} hr", { h }) : t("{h} hr {m} min", { h, m });
  return `${day(start)} ${clock(start)} - ${tail} (${length})`;
}

export function linkedNotes(occurrence: CalendarOccurrence): NoteRun[] {
  const notes = occurrence.notes;
  const runs: NoteRun[] = [];
  let cursor = 0;
  for (const match of httpLinks(notes)) {
    if (match.start > cursor) runs.push({ text: notes.slice(cursor, match.start) });
    runs.push({ text: notes.slice(match.start, match.end), link: match.url });
    cursor = match.end;
  }
  if (cursor < notes.length) runs.push({ text: notes.slice(cursor) });
  return runs;
}

export interface NoteRun {
  readonly text: string;
  readonly link?: string;
}
