import { intlLocale, t } from "../../../shared/i18n.ts";

export type When = string | number | Date;

const dateOf = (when: When): Date => (when instanceof Date ? when : new Date(when));

const TIME = new Intl.DateTimeFormat(intlLocale(), { hour: "numeric", minute: "2-digit" });
const DAY_TIME = new Intl.DateTimeFormat(intlLocale(), { month: "numeric", day: "numeric", hour: "numeric", minute: "2-digit" });
const LONG_DAY_TIME = new Intl.DateTimeFormat(intlLocale(), { month: "long", day: "numeric", hour: "numeric", minute: "2-digit" });
const SECONDS_TIME = new Intl.DateTimeFormat(intlLocale(), { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });
const FULL_DAY = new Intl.DateTimeFormat(intlLocale(), { month: "long", day: "numeric", weekday: "long" });
const YEAR_DAY = new Intl.DateTimeFormat(intlLocale(), { year: "numeric", month: "short", day: "numeric" });
const RELATIVE = new Intl.RelativeTimeFormat(intlLocale(), { numeric: "auto" });

export function timeText(when: When): string {
  return TIME.format(dateOf(when));
}

export function bareTimeText(when: When): string {
  return TIME.formatToParts(dateOf(when)).filter((part) => part.type !== "dayPeriod").map((part) => part.value).join("").trim();
}

export function dayTimeText(when: When): string {
  return DAY_TIME.format(dateOf(when));
}

export function longDayTimeText(when: When): string {
  return LONG_DAY_TIME.format(dateOf(when));
}

export function secondsTimeText(when: When): string {
  return SECONDS_TIME.format(dateOf(when));
}

export function fullDayText(when: When): string {
  return FULL_DAY.format(dateOf(when));
}

export function elapsedText(from: When, to: When): string {
  const seconds = Math.max(0, Math.floor((dateOf(to).getTime() - dateOf(from).getTime()) / 1000));
  if (seconds < 60) return t("{seconds}s", { seconds });
  return t("{seconds}m {seconds2}s", { seconds: Math.floor(seconds / 60), seconds2: seconds % 60 });
}

export function relativeTime(when: When, now: number = Date.now()): string {
  const seconds = Math.round((dateOf(when).getTime() - now) / 1000);
  const abs = Math.abs(seconds);
  if (abs < 60) return t("Just now");
  if (abs < 3600) return RELATIVE.format(Math.round(seconds / 60), "minute");
  if (abs < 86400) return RELATIVE.format(Math.round(seconds / 3600), "hour");
  if (abs < 86400 * 30) return RELATIVE.format(Math.round(seconds / 86400), "day");
  return YEAR_DAY.format(dateOf(when));
}
