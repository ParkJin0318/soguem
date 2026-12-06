import { newID } from "../time.ts";
import { parseRecurrenceRule, type RecurrenceRule } from "./recurrence-rule.ts";
import { UTC, currentTimeZone, dateFrom, isValidTimeZone, type TimeZoneID } from "./zoned-calendar.ts";
import { swiftSplit, trimWhitespaces } from "../strings.ts";

export interface ICSDate {
  readonly date: Date;
  readonly isDateOnly: boolean;
  readonly timeZone: TimeZoneID;
}

export type ICSEventStatus = "confirmed" | "tentative" | "cancelled";

export interface ICSEvent {
  uid: string;
  summary: string;
  location: string;
  description: string;
  start: ICSDate;
  end?: ICSDate;
  rrule?: RecurrenceRule;
  exdates: ICSDate[];
  recurrenceID?: ICSDate;
  status: ICSEventStatus;
  isPrivateClass: boolean;
}

export interface ICSProperty {
  readonly name: string;
  readonly params: Record<string, string>;
  readonly value: string;
}

export function parseICS(text: string, viewerTimeZone: TimeZoneID = currentTimeZone()): ICSEvent[] {
  const lines = unfold(text);
  let feedZone = viewerTimeZone;
  for (const line of lines) {
    const p = property(line);
    if (p?.name === "X-WR-TIMEZONE" && isValidTimeZone(p.value)) {
      feedZone = p.value;
      break;
    }
  }

  const events: ICSEvent[] = [];
  let block: ICSProperty[] | null = null;
  for (const line of lines) {
    const prop = property(line);
    if (!prop) continue;
    if (prop.name === "BEGIN" && prop.value === "VEVENT") {
      block = [];
    } else if (prop.name === "END" && prop.value === "VEVENT") {
      if (block) {
        const parsed = event(block, feedZone, viewerTimeZone);
        if (parsed) events.push(parsed);
      }
      block = null;
    } else {
      block?.push(prop);
    }
  }
  return events;
}

const NEWLINE = new RegExp(`\r\n|[\n\r\v\f${String.fromCharCode(0x85, 0x2028, 0x2029)}]`);

function unfold(text: string): string[] {
  const out: string[] = [];
  for (const raw of text.split(NEWLINE)) {
    const first = raw[0];
    if ((first === " " || first === "\t") && out.length > 0) {
      out[out.length - 1] += raw.slice(1);
    } else if (raw !== "") {
      out.push(raw);
    }
  }
  return out;
}

function property(line: string): ICSProperty | null {
  let inQuotes = false;
  let colon = -1;
  for (let index = 0; index < line.length; index += 1) {
    const ch = line[index];
    if (ch === '"') inQuotes = !inQuotes;
    if (ch === ":" && !inQuotes) {
      colon = index;
      break;
    }
  }
  if (colon < 0) return null;
  const head = line.slice(0, colon).split(";");
  const name = head[0];
  if (!name) return null;
  const params: Record<string, string> = {};
  for (const part of head.slice(1)) {
    const kv = swiftSplit(part, "=", 1);
    const [key, value] = kv;
    if (kv.length !== 2 || key === undefined || value === undefined) continue;
    params[key.toUpperCase()] = value.replace(/^"+|"+$/g, "");
  }
  return { name: name.toUpperCase(), params, value: line.slice(colon + 1) };
}

function event(props: ICSProperty[], zone: TimeZoneID, viewer: TimeZoneID): ICSEvent | null {
  const first = (name: string) => props.find((prop) => prop.name === name);
  const startProp = first("DTSTART");
  const start = startProp && icsDate(startProp, zone, viewer);
  if (!start) return null;
  let status: ICSEventStatus;
  switch (first("STATUS")?.value.toUpperCase()) {
    case "TENTATIVE": status = "tentative"; break;
    case "CANCELLED": status = "cancelled"; break;
    default: status = "confirmed";
  }
  const dated = (name: string) => {
    const prop = first(name);
    return (prop && icsDate(prop, zone, viewer)) ?? undefined;
  };
  const rruleProp = first("RRULE");
  const result: ICSEvent = {
    uid: first("UID")?.value ?? newID(),
    summary: unescape(first("SUMMARY")?.value ?? ""),
    location: unescape(first("LOCATION")?.value ?? ""),
    description: unescape(first("DESCRIPTION")?.value ?? ""),
    start,
    exdates: props.filter((prop) => prop.name === "EXDATE").flatMap((prop) =>
      swiftSplit(prop.value, ",").flatMap((value) => {
        const date = icsDate({ name: prop.name, params: prop.params, value }, zone, viewer);
        return date ? [date] : [];
      })),
    status,
    isPrivateClass: ["PRIVATE", "CONFIDENTIAL"].includes(first("CLASS")?.value.toUpperCase() ?? ""),
  };
  const end = dated("DTEND");
  if (end) result.end = end;
  const rrule = rruleProp && parseRecurrenceRule(rruleProp.value);
  if (rrule) result.rrule = rrule;
  const recurrenceID = dated("RECURRENCE-ID");
  if (recurrenceID) result.recurrenceID = recurrenceID;
  return result;
}

export function icsDate(prop: ICSProperty, defaultZone: TimeZoneID, dateOnlyZone: TimeZoneID): ICSDate | null {
  const value = trimWhitespaces(prop.value);
  const digits = value.replace(/[^0-9]/g, "");
  const isDateOnly = prop.params.VALUE?.toUpperCase() === "DATE" || !value.includes("T");
  const tzid = prop.params.TZID;
  let zone: TimeZoneID;
  if (isDateOnly) {
    zone = dateOnlyZone;
  } else if (value.endsWith("Z")) {
    zone = UTC;
  } else if (tzid !== undefined && isValidTimeZone(tzid)) {
    zone = tzid;
  } else {
    zone = defaultZone;
  }
  if (digits.length < 8) return null;
  const int = (from: number, length: number) => Number(digits.slice(from, from + length));
  const parts = { year: int(0, 4), month: int(4, 2), day: int(6, 2), hour: 0, minute: 0, second: 0 };
  if (!isDateOnly) {
    if (digits.length < 14) return null;
    parts.hour = int(8, 2);
    parts.minute = int(10, 2);
    parts.second = int(12, 2);
  }
  return { date: dateFrom(parts, zone), isDateOnly, timeZone: zone };
}

function unescape(value: string): string {
  let out = "";
  let escaping = false;
  for (const ch of value) {
    if (escaping) {
      out += ch === "n" || ch === "N" ? "\n" : ch;
      escaping = false;
    } else if (ch === "\\") {
      escaping = true;
    } else {
      out += ch;
    }
  }
  return out;
}
