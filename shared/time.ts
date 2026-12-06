import { z } from "zod";

export type ISODate = string;

export const isoDate = z.string().regex(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);

export function toISO(date: Date): ISODate {
  return date.toISOString().replace(/\.\d{3}Z$/, "Z");
}

export function now(): ISODate {
  return toISO(new Date());
}

export function fromISO(value: ISODate): Date {
  return new Date(value);
}

export function parseISOSeconds(value: unknown): ISODate | null {
  if (typeof value !== "string") return null;
  const match = /^\s*(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})\s*(?:Z|([+-])(\d{2})(?::?(\d{2}))?)/.exec(value);
  if (match === null) return null;
  const [year, month, day, hour, minute, second] = match.slice(1, 7).map(Number) as [number, number, number, number, number, number];
  if (month < 1 || month > 12 || day < 1 || day > 31 || hour > 24 || minute > 59 || second > 59) return null;
  const offsetMinutes = match[7] === undefined ? 0 : (match[7] === "-" ? -1 : 1) * (Number(match[8]) * 60 + Number(match[9] ?? 0));
  const utc = new Date(Date.UTC(year, month - 1, day, hour, minute, second) - offsetMinutes * 60_000);
  const resolvedYear = utc.getUTCFullYear();
  return Number.isNaN(resolvedYear) || resolvedYear < 0 || resolvedYear > 9999 ? null : toISO(utc);
}

export function newID(): string {
  return crypto.randomUUID().toUpperCase();
}
