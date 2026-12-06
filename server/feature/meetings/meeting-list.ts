import { fromISO } from "../../../shared/time.ts";
import type { Meeting } from "./meeting.ts";
import { characters, trimWhitespaces } from "../../../shared/strings.ts";
import { snippet } from "../../core/data/retrieval/search.ts";
import { t } from "../../../shared/i18n.ts";

export interface MeetingSection {
  title: string;
  meetings: Meeting[];
}

export type MeetingRow =
  | { kind: "header"; title: string }
  | { kind: "meeting"; meeting: Meeting };

function rowID(row: MeetingRow): string {
  return row.kind === "header" ? `header-${row.title}` : row.meeting.id;
}

function filter(meetings: readonly Meeting[], query: string): Meeting[] {
  const trimmed = trimWhitespaces(query);
  if (trimmed === "") return [...meetings];
  const needle = folded(trimmed);
  return meetings.filter((meeting) =>
    folded(meeting.title).includes(needle) || folded(meeting.summary).includes(needle) || folded(meeting.transcript).includes(needle));
}

function matchSnippet(meeting: Meeting, query: string): string | undefined {
  const needle = folded(trimWhitespaces(query));
  if (needle === "") return undefined;
  const text = [meeting.summary, meeting.transcript].find((field) => folded(field).includes(needle));
  return text === undefined ? undefined : snippet(text, trimWhitespaces(query), 120);
}

function folded(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

function sections(meetings: readonly Meeting[], now: Date = new Date()): MeetingSection[] {
  const buckets: MeetingSection[] = [];
  for (const meeting of meetings) {
    const title = bucketTitle(fromISO(meeting.scheduledAt), now);
    const last = buckets.at(-1);
    if (last?.title === title) {
      last.meetings.push(meeting);
    } else {
      buckets.push({ title, meetings: [meeting] });
    }
  }
  return buckets;
}

function rows(meetings: readonly Meeting[], now: Date = new Date()): MeetingRow[] {
  return sections(meetings, now).flatMap((section): MeetingRow[] => [
    { kind: "header", title: section.title },
    ...section.meetings.map((meeting): MeetingRow => ({ kind: "meeting", meeting })),
  ]);
}

function bucketTitle(date: Date, now: Date): string {
  if (sameDay(date, now)) return t("Today");
  if (sameDay(date, addingDays(now, -1))) return t("Yesterday");
  if (wholeDays(date, now) < 7) return t("This week");
  return t("Earlier");
}

function sameDay(left: Date, right: Date): boolean {
  return left.getFullYear() === right.getFullYear() && left.getMonth() === right.getMonth() && left.getDate() === right.getDate();
}

function addingDays(date: Date, days: number): Date {
  const moved = new Date(date);
  moved.setDate(moved.getDate() + days);
  return moved;
}

function wholeDays(from: Date, to: Date): number {
  if (to.getTime() < from.getTime()) return -wholeDays(to, from);
  let days = Math.max(0, Math.floor((to.getTime() - from.getTime()) / 86_400_000) - 1);
  while (addingDays(from, days + 1).getTime() <= to.getTime()) days += 1;
  return days;
}

export function summaryPreview(meeting: Meeting): string | undefined {
  for (const line of meeting.summary.split("\n")) {
    let trimmed = trimWhitespaces(line);
    if (trimmed.startsWith("#")) continue;
    for (let chars = characters(trimmed); chars.length > 0 && "-*>".includes(chars[0]!); chars = characters(trimmed)) {
      trimmed = trimWhitespaces(chars.slice(1).join(""));
    }
    if (trimmed !== "") return trimmed;
  }
  return undefined;
}

export const MeetingList = { filter, matchSnippet, sections, rows, rowID } as const;
