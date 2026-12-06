import { dateFormatter, t } from "./i18n.ts";

export function pad2(value: number): string {
  return String(value).padStart(2, "0");
}

export function hourMinute(hour: number, minute: number): string {
  return `${pad2(hour)}:${pad2(minute)}`;
}

export function localDayStamp(date: Date): string {
  return `${String(date.getFullYear()).padStart(4, "0")}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

export function localMinuteStamp(date: Date): string {
  return `${localDayStamp(date)} ${hourMinute(date.getHours(), date.getMinutes())}`;
}

export function monthName(month: number): string {
  return dateFormatter({ month: "short", timeZone: "UTC" }).format(Date.UTC(2000, month - 1, 1));
}

export function monthDay(date: Date): string {
  return dateFormatter({ month: "short", day: "numeric" }).format(date);
}

export function localDayTime(date: Date): string {
  const time = hourMinute(date.getHours(), date.getMinutes());
  return t("{date}, {time}", { date: monthDay(date), time });
}

function wholeSeconds(seconds: number): number {
  return Math.max(0, Math.trunc(Number.isFinite(seconds) ? seconds : 0));
}

export function timerText(seconds: number): string {
  const total = wholeSeconds(seconds);
  if (total >= 3600) return `${Math.trunc(total / 3600)}:${pad2(Math.trunc((total % 3600) / 60))}:${pad2(total % 60)}`;
  return `${pad2(Math.trunc(total / 60))}:${pad2(total % 60)}`;
}

export function clockText(seconds: number): string {
  const total = wholeSeconds(seconds);
  const minutes = Math.trunc((total % 3600) / 60);
  if (total >= 3600) return `${Math.trunc(total / 3600)}:${pad2(minutes)}:${pad2(total % 60)}`;
  return `${minutes}:${pad2(total % 60)}`;
}

export function minuteSecond(seconds: number): string {
  const total = wholeSeconds(seconds);
  return `${pad2(Math.trunc(total / 60))}:${pad2(total % 60)}`;
}
