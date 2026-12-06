import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import {
  OVERVIEW_INTENTS, OVERVIEW_TOPICS, type CalendarDayValue, type CalendarOccurrenceValue, type CalendarValue, type CalendarWeekValue,
} from "../../../shared/protocol/overview.ts";
import type { CoreClient } from "../../core/data/client.ts";

const installed = new WeakSet<CoreClient>();

function occurrence(day: number, title: string, timeLabel: string, extra: Partial<CalendarOccurrenceValue> = {}): CalendarOccurrenceValue {
  return {
    key: `${day}|${title}`, title, timeLabel, isPrivate: false, isRecurring: false, isTentative: false,
    detailTimeLabel: `2026. 10. ${day}. ${timeLabel}`, location: "", notes: [], ...extra,
  };
}

const SCRUM = (day: number) => occurrence(day, "팀 데일리 스크럼", "09:30~09:45", { isRecurring: true, recurrenceSummary: "매주 월~금" });

function week(): CalendarWeekValue {
  const plan: [number, string, CalendarOccurrenceValue[]][] = [
    [18, "일", []],
    [19, "월", [SCRUM(19), occurrence(19, "주간 제품 싱크", "14:00~15:00")]],
    [20, "화", [SCRUM(20), occurrence(20, "알림 설정 정리 미팅", "16:00~17:00", { location: "3번 회의실" })]],
    [21, "수", [SCRUM(21), occurrence(21, "디자인 리뷰", "13:00~14:00"), occurrence(21, "1:1", "17:30~18:00", { isPrivate: true })]],
    [22, "목", [SCRUM(22), occurrence(22, "QA 킥오프", "11:00~11:30", { isTentative: true })]],
    [23, "금", [SCRUM(23)]],
    [24, "토", []],
  ];
  return {
    rangeLabel: "2026.10.18 – 10.24", previousAnchor: "2026-10-14T03:00:00.000Z", nextAnchor: "2026-10-28T03:00:00.000Z", hasSchedule: true,
    days: plan.map(([day, weekdaySymbol, occurrences]): CalendarDayValue => ({
      date: new Date(Date.UTC(2026, 9, day - 1, 15)).toISOString(), isToday: day === 21, dayNumber: String(day), weekdaySymbol,
      tone: day === 18 ? "red" : day === 24 ? "blue" : "default", occurrences,
    })),
  };
}

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  fixtureScene("week");

  const { state } = claimTopics(client, (topic) => topic === OVERVIEW_TOPICS.calendar);
  const calendar: CalendarValue = { state: "loaded", hasSchedule: true, revision: 1 };
  state(OVERVIEW_TOPICS.calendar, calendar);

  const handled: string[] = [OVERVIEW_INTENTS.calendarLoad, OVERVIEW_INTENTS.calendarWeek];
  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (!handled.includes(name)) return intent<T>(name, args, options);
    if (name === OVERVIEW_INTENTS.calendarWeek) return Promise.resolve(week() as T);
    return Promise.resolve(null as T);
  }) as CoreClient["intent"];
}
