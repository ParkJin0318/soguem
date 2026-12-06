import { describe, expect, test } from "bun:test";
import { detailTimeLabel, linkedNotes } from "../../../../shared/calendar/calendar-event-text.ts";
import { CalendarFeedService } from "../calendar-feed-service.ts";
import {
  dayNumber, holidaySchedule, isRedDay, isSunday, occurrenceID, occurrences, rangeLabel,
  scheduleFromICS, timeLabel, week as weekOf, weekdaySymbol,
  type CalendarDay, type CalendarSchedule,
} from "../../../../shared/calendar/calendar-schedule.ts";
import { parseICS } from "../../../../shared/calendar/ics-parser.ts";
import { due, nextBoundary } from "../../meetings/app/meeting-prompt-window.ts";
import { dateFrom } from "../../../../shared/calendar/zoned-calendar.ts";

const seoul = "Asia/Seoul";

const date = (y: number, m: number, d: number, h = 0, mi = 0) =>
  dateFrom({ year: y, month: m, day: d, hour: h, minute: mi }, seoul);

const feed = (...events: string[]) =>
  ["BEGIN:VCALENDAR", "X-WR-TIMEZONE:Asia/Seoul", ...events, "END:VCALENDAR"].join("\r\n");

const parse = (ics: string) => parseICS(ics, seoul);
const holidays = (ics: string) => holidaySchedule(ics, seoul);
const schedule = (ics: string) => scheduleFromICS(ics, seoul);
const event = (...lines: string[]) => ["BEGIN:VEVENT", ...lines, "END:VEVENT"].join("\r\n");

const week = (s: CalendarSchedule, options: { holidays?: CalendarSchedule; of?: Date } = {}): CalendarDay[] =>
  weekOf(s, {
    containing: options.of ?? date(2026, 10, 2), timeZone: seoul, now: date(2026, 10, 2, 12),
    ...(options.holidays ? { holidays: options.holidays } : {}),
  });

describe("CalendarTests", () => {
  test("dateForms", () => {
    const events = parse(feed(
      event("UID:a", "SUMMARY:서울", "DTSTART;TZID=Asia/Seoul:20260915T130000",
        "DTEND;TZID=Asia/Seoul:20260915T140000"),
      event("UID:b", "SUMMARY:UTC", "DTSTART:20260803T083000Z", "DTEND:20260803T090000Z"),
      event("UID:c", "SUMMARY:종일", "DTSTART;VALUE=DATE:20260105", "DTEND;VALUE=DATE:20260106")));
    expect(events.length).toBe(3);
    expect(events[0]!.start.date).toEqual(date(2026, 9, 15, 13));
    expect(events[1]!.start.date).toEqual(date(2026, 8, 3, 17, 30));
    expect(events[2]!.start.isDateOnly).toBe(true);
    expect(events[2]!.start.date).toEqual(date(2026, 1, 5));
  });

  test("unfoldAndUnescape", () => {
    const text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260101T000000Z\r\n"
      + "SUMMARY:앞부분\r\n 뒷부분\\, 쉼표\r\nDESCRIPTION:첫 줄\\n둘째 줄\\;\\\\\r\n"
      + "END:VEVENT\r\nEND:VCALENDAR";
    const e = parseICS(text, seoul)[0]!;
    expect(e.summary).toBe("앞부분뒷부분, 쉼표");
    expect(e.description).toBe("첫 줄\n둘째 줄;\\");
  });

  test("dropsBrokenBlock", () => {
    const events = parse(feed(
      event("UID:broken", "SUMMARY:x"),
      event("UID:ok", "SUMMARY:y", "DTSTART:20260101T000000Z")));
    expect(events.map((e) => e.uid)).toEqual(["ok"]);
  });

  test("weeklyAllDayWithExdate", () => {
    const s = schedule(feed(event(
      "UID:office", "SUMMARY:사무실", "DTSTART;VALUE=DATE:20260105", "DTEND;VALUE=DATE:20260106",
      "RRULE:FREQ=WEEKLY;UNTIL=20261229;INTERVAL=1;BYDAY=MO,TU",
      "EXDATE;VALUE=DATE:20260929")));
    const days = week(s);
    expect(days.map((day) => day.occurrences.length)).toEqual([0, 1, 0, 0, 0, 0, 0]);
    const monday = days[1]!.occurrences[0]!;
    expect(monday.isAllDay && monday.isRecurring).toBe(true);
    expect(timeLabel(monday, seoul)).toBe("종일");
  });

  test("timedExdate", () => {
    const s = schedule(feed(event(
      "UID:scrum", "SUMMARY:스크럼", "DTSTART;TZID=Asia/Seoul:20260901T104000",
      "DTEND;TZID=Asia/Seoul:20260901T110000",
      "RRULE:FREQ=WEEKLY;UNTIL=20261231T150000Z;INTERVAL=1;BYDAY=TU,WE,TH,FR",
      "EXDATE;TZID=Asia/Seoul:20260930T104000")));
    const counts = week(s).map((day) => day.occurrences.length);
    expect(counts).toEqual([0, 0, 1, 0, 1, 1, 0]);
    expect(timeLabel(week(s)[2]!.occurrences[0]!, seoul)).toBe("10:40~11:00");
  });

  test("weeklyInterval", () => {
    const s = schedule(feed(event(
      "UID:tri", "SUMMARY:3주", "DTSTART;TZID=Asia/Seoul:20260902T100000",
      "DTEND;TZID=Asia/Seoul:20260902T110000",
      "RRULE:FREQ=WEEKLY;INTERVAL=3;BYDAY=WE")));
    const starts = occurrences(s, date(2026, 9, 1), date(2026, 11, 1)).map((o) => o.start);
    expect(starts).toEqual([date(2026, 9, 2, 10), date(2026, 9, 23, 10), date(2026, 10, 14, 10)]);
  });

  test("untilBoundaries", () => {
    const dateUntil = schedule(feed(event(
      "UID:d", "SUMMARY:d", "DTSTART;TZID=Asia/Seoul:20260907T090000",
      "RRULE:FREQ=WEEKLY;UNTIL=20260914;BYDAY=MO")));
    expect(occurrences(dateUntil, date(2026, 9, 1), date(2026, 10, 1)).length).toBe(2);
    const utcUntil = schedule(feed(event(
      "UID:u", "SUMMARY:u", "DTSTART;TZID=Asia/Seoul:20260907T090000",
      "RRULE:FREQ=WEEKLY;UNTIL=20260913T235959Z;BYDAY=MO")));
    expect(occurrences(utcUntil, date(2026, 9, 1), date(2026, 10, 1)).length).toBe(1);
  });

  test("count", () => {
    const s = schedule(feed(event(
      "UID:c", "SUMMARY:c", "DTSTART;TZID=Asia/Seoul:20260901T090000",
      "RRULE:FREQ=WEEKLY;COUNT=3;BYDAY=TU,TH")));
    expect(occurrences(s, date(2026, 1, 1), date(2027, 1, 1)).map((o) => o.start))
      .toEqual([date(2026, 9, 1, 9), date(2026, 9, 3, 9), date(2026, 9, 8, 9)]);
  });

  test("monthlyNthWeekday", () => {
    const s = schedule(feed(
      event("UID:first", "SUMMARY:첫목", "DTSTART;TZID=Asia/Seoul:20260108T160000",
        "RRULE:FREQ=MONTHLY;INTERVAL=1;BYDAY=1TH"),
      event("UID:last", "SUMMARY:끝목", "DTSTART;TZID=Asia/Seoul:20260129T160000",
        "RRULE:FREQ=MONTHLY;INTERVAL=1;BYDAY=-1TH")));
    const oct = occurrences(s, date(2026, 10, 1), date(2026, 11, 1));
    expect(oct.map((o) => o.start)).toEqual([date(2026, 10, 1, 16), date(2026, 10, 29, 16)]);
  });

  test("overrides", () => {
    const s = schedule(feed(
      event("UID:w", "SUMMARY:주간회의", "DTSTART;TZID=Asia/Seoul:20260727T133000",
        "DTEND;TZID=Asia/Seoul:20260727T153000",
        "RRULE:FREQ=WEEKLY;UNTIL=20270215T043000Z;INTERVAL=1;BYDAY=MO"),
      event("UID:w", "SUMMARY:주간회의(변경)", "RECURRENCE-ID;X-VIRTUAL=TRUE;TZID=Asia/Seoul:20260928T133000",
        "DTSTART;TZID=Asia/Seoul:20260928T140000", "DTEND;TZID=Asia/Seoul:20260928T150000"),
      event("UID:w", "SUMMARY:주간회의(이동)", "RECURRENCE-ID;TZID=Asia/Seoul:20260921T133000",
        "DTSTART;TZID=Asia/Seoul:20261001T100000", "DTEND;TZID=Asia/Seoul:20261001T110000")));
    const days = week(s);
    expect(days[1]!.occurrences.map((o) => o.title)).toEqual(["주간회의(변경)"]);
    expect(days[1]!.occurrences[0]!.start).toEqual(date(2026, 9, 28, 14));
    expect(days[1]!.occurrences[0]!.isRecurring).toBe(true);
    expect(days[4]!.occurrences.map((o) => o.title)).toEqual(["주간회의(이동)"]);
    expect(week(s, { of: date(2026, 9, 21) })[1]!.occurrences).toEqual([]);
  });

  test("orphanAndCancelled", () => {
    const s = schedule(feed(
      event("UID:orphan", "SUMMARY:고아", "RECURRENCE-ID;TZID=Asia/Seoul:20260930T100000",
        "DTSTART;TZID=Asia/Seoul:20260930T100000", "DTEND;TZID=Asia/Seoul:20260930T103000"),
      event("UID:r", "SUMMARY:반복", "DTSTART;TZID=Asia/Seoul:20260901T090000",
        "DTEND;TZID=Asia/Seoul:20260901T093000", "RRULE:FREQ=WEEKLY;BYDAY=TU"),
      event("UID:r", "SUMMARY:반복", "STATUS:CANCELLED",
        "RECURRENCE-ID;TZID=Asia/Seoul:20260929T090000",
        "DTSTART;TZID=Asia/Seoul:20260929T090000"),
      event("UID:x", "SUMMARY:취소", "STATUS:CANCELLED", "DTSTART;TZID=Asia/Seoul:20261001T090000")));
    const titles = week(s).flatMap((day) => day.occurrences.map((o) => o.title));
    expect(titles).toEqual(["고아"]);
  });

  test("weekLayout", () => {
    const s = schedule(feed(
      event("UID:t", "SUMMARY:오후", "DTSTART;TZID=Asia/Seoul:20261002T130000",
        "DTEND;TZID=Asia/Seoul:20261002T143000"),
      event("UID:a", "SUMMARY:재택", "DTSTART;VALUE=DATE:20261002", "DTEND;VALUE=DATE:20261003"),
      event("UID:trip", "SUMMARY:출장", "DTSTART;VALUE=DATE:20260929", "DTEND;VALUE=DATE:20261001"),
      event("UID:tentative", "SUMMARY:미정", "STATUS:TENTATIVE",
        "DTSTART;TZID=Asia/Seoul:20261002T090000")));
    const holidayFeed = holidays(feed(
      event("UID:h1", "SUMMARY:개천절", "DESCRIPTION:공휴일",
        "DTSTART;VALUE=DATE:20261003", "DTEND;VALUE=DATE:20261004"),
      event("UID:h2", "SUMMARY:국군의날", "DESCRIPTION:기념일\\n기념일을 숨기려면",
        "DTSTART;VALUE=DATE:20261001", "DTEND;VALUE=DATE:20261002")));
    const days = week(s, { holidays: holidayFeed });

    expect(days.length).toBe(7);
    expect(days[0]!.date).toEqual(date(2026, 9, 27));
    expect(isSunday(days[0]!) && isRedDay(days[0]!)).toBe(true);
    expect(dayNumber(days[0]!, seoul)).toBe("27");
    expect(weekdaySymbol(days[0]!)).toBe("일");
    expect(rangeLabel(days, seoul)).toBe("2026.9.27 – 10.3");
    const yearEnd = week(s, { of: date(2026, 12, 31) });
    expect(rangeLabel(yearEnd, seoul)).toBe("2026.12.27 – 2027.1.2");
    expect(days.filter((day) => day.isToday).map((day) => day.date)).toEqual([date(2026, 10, 2)]);
    expect(days[6]!.holidayName).toBe("개천절");
    expect(isRedDay(days[6]!)).toBe(true);
    expect(days[4]!.holidayName).toBeUndefined();
    expect(isRedDay(days[4]!)).toBe(false);
    expect(days[2]!.occurrences.map((o) => o.title)).toEqual(["출장"]);
    expect(days[3]!.occurrences.map((o) => o.title)).toEqual(["출장"]);
    expect(days[4]!.occurrences).toEqual([]);
    expect(days[5]!.occurrences.map((o) => o.title)).toEqual(["재택", "미정", "오후"]);
    expect(days[5]!.occurrences[1]!.isTentative).toBe(true);
    expect(days[5]!.occurrences[2]!.isRecurring).toBe(false);
  });

  test("allDayIgnoresFeedTimeZone", () => {
    const ics = ["BEGIN:VCALENDAR", "X-WR-TIMEZONE:UTC",
      event("UID:h", "SUMMARY:개천절", "DESCRIPTION:공휴일",
        "DTSTART;VALUE=DATE:20261003", "DTEND;VALUE=DATE:20261004"),
      "END:VCALENDAR"].join("\r\n");
    const days = week(schedule(feed()), { holidays: holidays(ics), of: date(2026, 10, 4) });
    expect(days.flatMap((day) => (day.holidayName === undefined ? [] : [day.holidayName]))).toEqual([]);
    expect(week(schedule(feed()), { holidays: holidays(ics) })[6]!.holidayName).toBe("개천절");
  });

  test("detailTimeLabel", () => {
    const s = schedule(feed(
      event("UID:a", "SUMMARY:a", "DTSTART;TZID=Asia/Seoul:20261002T160000",
        "DTEND;TZID=Asia/Seoul:20261002T170000"),
      event("UID:b", "SUMMARY:b", "DTSTART;TZID=Asia/Seoul:20261002T113000",
        "DTEND;TZID=Asia/Seoul:20261002T123000"),
      event("UID:c", "SUMMARY:c", "DTSTART;TZID=Asia/Seoul:20261002T230000",
        "DTEND;TZID=Asia/Seoul:20261003T003000"),
      event("UID:d", "SUMMARY:d", "DTSTART;VALUE=DATE:20261002", "DTEND;VALUE=DATE:20261003"),
      event("UID:e", "SUMMARY:e", "DTSTART;VALUE=DATE:20260929", "DTEND;VALUE=DATE:20261001")));
    const all = occurrences(s, date(2026, 9, 27), date(2026, 10, 4));
    const label = (uid: string) => {
      const found = all.find((o) => o.uid === uid);
      return found ? detailTimeLabel(found, seoul) : undefined;
    };
    expect(label("a")).toBe("2026. 10. 2. (금) 오후 04:00 - 오후 05:00 (1시간)");
    expect(label("b")).toBe("2026. 10. 2. (금) 오전 11:30 - 오후 12:30 (1시간)");
    expect(label("c")).toBe("2026. 10. 2. (금) 오후 11:00 - 2026. 10. 3. (토) 오전 12:30 (1시간 30분)");
    expect(label("d")).toBe("2026. 10. 2. (금)");
    expect(label("e")).toBe("2026. 9. 29. (화) - 2026. 9. 30. (수) (2일)");
  });

  test("recurrenceSummary", () => {
    const s = schedule(feed(
      event("UID:fri", "SUMMARY:금", "DTSTART;TZID=Asia/Seoul:20260904T160000",
        "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=FR"),
      event("UID:fri", "SUMMARY:금(변경)", "RECURRENCE-ID;TZID=Asia/Seoul:20261002T160000",
        "DTSTART;TZID=Asia/Seoul:20261002T170000"),
      event("UID:wk", "SUMMARY:평일", "DTSTART;TZID=Asia/Seoul:20260901T090000",
        "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TU,WE,TH"),
      event("UID:bi", "SUMMARY:격주", "DTSTART;TZID=Asia/Seoul:20260928T090000",
        "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,MO"),
      event("UID:last", "SUMMARY:끝목", "DTSTART;TZID=Asia/Seoul:20260924T090000",
        "RRULE:FREQ=MONTHLY;BYDAY=-1TH"),
      event("UID:first", "SUMMARY:첫목", "DTSTART;TZID=Asia/Seoul:20261001T100000",
        "RRULE:FREQ=MONTHLY;BYDAY=1TH"),
      event("UID:once", "SUMMARY:한번", "DTSTART;TZID=Asia/Seoul:20261001T110000")));
    const all = occurrences(s, date(2026, 9, 27), date(2026, 10, 4));
    const summary = (title: string) => all.find((o) => o.title === title)?.recurrenceSummary;
    expect(summary("금(변경)")).toBe("매주 금요일");
    expect(summary("평일")).toBe("매주 평일");
    expect(summary("격주")).toBe("격주 월, 화요일");
    expect(summary("첫목")).toBe("매월 첫째 목요일");
    expect(all.find((o) => o.uid === "last")).toBeUndefined();
    expect(summary("한번")).toBeUndefined();
    const lastThursday = occurrences(s, date(2026, 10, 25), date(2026, 11, 1));
    expect(lastThursday.find((o) => o.uid === "last")?.recurrenceSummary).toBe("매월 마지막 목요일");
  });

  test("meetingLink", () => {
    const boilerplate = "자리에서 진행합니다.\\nhttps://example.atlassian.net/wiki/x\\n\\n"
      + "Video meeting link is included. Please do not edit the following.\\n"
      + "Meeting link: https://meet.google.com/abc-defg-hij\\n"
      + "If the link is invalid\\, please contact the event organizer.\\n";
    const s = schedule(feed(
      event("UID:a", "SUMMARY:a", "DTSTART;TZID=Asia/Seoul:20261002T100000",
        `DESCRIPTION:${boilerplate}`),
      event("UID:b", "SUMMARY:b", "DTSTART;TZID=Asia/Seoul:20261002T110000",
        "DESCRIPTION:아래로 접속해 주세요.\\nhttps://team.zoom.us/j/123"),
      event("UID:c", "SUMMARY:c", "DTSTART;TZID=Asia/Seoul:20261002T120000",
        "DESCRIPTION:문서 https://docs.google.com/x")));
    const all = occurrences(s, date(2026, 10, 2), date(2026, 10, 3));
    const a = all.find((o) => o.uid === "a")!;
    expect(a.meetingURL).toBe("https://meet.google.com/abc-defg-hij");
    expect(a.notes).toBe("자리에서 진행합니다.\nhttps://example.atlassian.net/wiki/x");
    expect(linkedNotes(a).flatMap((run) => (run.link === undefined ? [] : [run.link])))
      .toEqual(["https://example.atlassian.net/wiki/x"]);
    const b = all.find((o) => o.uid === "b")!;
    expect(b.meetingURL).toBe("https://team.zoom.us/j/123");
    expect(b.notes).toBe("아래로 접속해 주세요.\nhttps://team.zoom.us/j/123");
    const c = all.find((o) => o.uid === "c")!;
    expect(c.meetingURL).toBeUndefined();
    expect(c.notes).toBe("문서 https://docs.google.com/x");
  });

  test("privateEvents", () => {
    const s = schedule(feed(
      event("UID:a", "SUMMARY:Busy", "DESCRIPTION:", "LOCATION:",
        "DTSTART;TZID=Asia/Seoul:20261002T183000", "DTEND;TZID=Asia/Seoul:20261002T203000",
        "RRULE:FREQ=WEEKLY;BYDAY=FR"),
      event("UID:b", "SUMMARY:면담", "CLASS:PRIVATE", "DTSTART;TZID=Asia/Seoul:20261002T100000"),
      event("UID:c", "SUMMARY:Busy", "DESCRIPTION:바쁜 척 금지 회의",
        "DTSTART;TZID=Asia/Seoul:20261002T110000")));
    const all = occurrences(s, date(2026, 10, 2), date(2026, 10, 3));
    const byUID = new Map(all.map((o) => [o.uid, o]));
    expect(byUID.get("a")?.isPrivate).toBe(true);
    expect(byUID.get("a")?.title).toBe("일정있음");
    expect(timeLabel(byUID.get("a")!, seoul)).toBe("18:30~20:30");
    expect(byUID.get("b")?.isPrivate).toBe(true);
    expect(byUID.get("b")?.title).toBe("일정있음");
    expect(byUID.get("c")?.isPrivate).toBe(false);
    expect(byUID.get("c")?.title).toBe("Busy");
  });

  const at = (base: Date, seconds: number) => new Date(base.getTime() + seconds * 1000);

  test("promptWindowEdges", () => {
    const s = schedule(feed(
      event("UID:a", "SUMMARY:주간 회의", "DTSTART;TZID=Asia/Seoul:20261002T140000",
        "DTEND;TZID=Asia/Seoul:20261002T150000")));
    const start = date(2026, 10, 2, 14);
    expect(due(s, at(start, -61))).toBeNull();
    expect(due(s, at(start, -60))?.uid).toBe("a");
    expect(due(s, at(start, 179))?.uid).toBe("a");
    expect(due(s, at(start, 180))).toBeNull();
    expect(due(s, at(start, 1_800))).toBeNull();
  });

  test("promptWindowFilters", () => {
    const s = schedule(feed(
      event("UID:allday", "SUMMARY:워크숍", "DTSTART;VALUE=DATE:20261002",
        "DTEND;VALUE=DATE:20261003"),
      event("UID:private", "SUMMARY:면담", "CLASS:PRIVATE",
        "DTSTART;TZID=Asia/Seoul:20261002T100000"),
      event("UID:tentative", "SUMMARY:미정 회의", "STATUS:TENTATIVE",
        "DTSTART;TZID=Asia/Seoul:20261002T110000")));
    expect(due(s, date(2026, 10, 2, 0))).toBeNull();
    expect(due(s, date(2026, 10, 2, 10))).toBeNull();
    expect(due(s, date(2026, 10, 2, 11))?.uid).toBe("tentative");
  });

  test("promptWindowOverlapAndRecurrence", () => {
    const s = schedule(feed(
      event("UID:early", "SUMMARY:앞", "DTSTART;TZID=Asia/Seoul:20261002T140000"),
      event("UID:late", "SUMMARY:뒤", "DTSTART;TZID=Asia/Seoul:20261002T140100"),
      event("UID:weekly", "SUMMARY:주간", "DTSTART;TZID=Asia/Seoul:20260925T160000",
        "DTEND;TZID=Asia/Seoul:20260925T163000", "RRULE:FREQ=WEEKLY;BYDAY=FR")));
    expect(due(s, date(2026, 10, 2, 14, 1))?.uid).toBe("early");
    expect(due(s, date(2026, 10, 2, 14, 3))?.uid).toBe("late");
    const thisWeek = due(s, date(2026, 10, 2, 16));
    const nextWeek = due(s, date(2026, 10, 9, 16));
    expect(thisWeek?.uid).toBe("weekly");
    expect(nextWeek?.uid).toBe("weekly");
    expect(occurrenceID(thisWeek!)).not.toBe(occurrenceID(nextWeek!));
  });

  test("promptWindowNextBoundary", () => {
    const s = schedule(feed(
      event("UID:a", "SUMMARY:회의", "DTSTART;TZID=Asia/Seoul:20261002T140000"),
      event("UID:b", "SUMMARY:종일", "DTSTART;VALUE=DATE:20261002")));
    const start = date(2026, 10, 2, 14);
    expect(nextBoundary(s, date(2026, 10, 2, 9))).toEqual(at(start, -60));
    expect(nextBoundary(s, start)).toEqual(at(start, 180));
    expect(nextBoundary(s, at(start, 180))).toBeNull();
  });

  test("feedService", async () => {
    const body = feed(event("UID:a", "SUMMARY:a", "DTSTART:20261002T000000Z"));
    const seen: string[] = [];
    const ok = CalendarFeedService.create(" webcal://example.com/a.ics ", "events", async (url) => {
      seen.push(url);
      return { data: new TextEncoder().encode(body), status: 200 };
    });
    expect(ok).not.toBeNull();
    expect((await ok!.schedule()).masters.length).toBe(1);
    expect(seen).toEqual(["https://example.com/a.ics"]);

    const forbidden = CalendarFeedService.create("https://x/a.ics", "events", async () => ({ data: new Uint8Array(), status: 403 }));
    expect(forbidden).not.toBeNull();
    await expect(forbidden!.schedule()).rejects.toMatchObject({ failure: { kind: "http", status: 403 } });

    const html = CalendarFeedService.create("https://x/a.ics", "events", async () => ({
      data: new TextEncoder().encode("<html>login</html>"), status: 200,
    }));
    expect(html).not.toBeNull();
    await expect(html!.schedule()).rejects.toMatchObject({ failure: { kind: "badFeed" } });

    expect(CalendarFeedService.create("  ")).toBeNull();
    expect(CalendarFeedService.create("file:///etc/hosts")).toBeNull();
  });
});

describe("Calendar", () => {
  test("벽시계 변환은 머신 시간대와 무관하다", () => {
    expect(date(2026, 10, 2, 14).toISOString()).toBe("2026-10-02T05:00:00.000Z");
    expect(dateFrom({ year: 2026, month: 3, day: 8, hour: 1, minute: 30 }, "America/Los_Angeles").toISOString())
      .toBe("2026-03-08T09:30:00.000Z");
  });

  test("서머타임 경계 — 없는 시각은 뒤로 밀고 두 번 오는 시각은 앞의 것", () => {
    const la = "America/Los_Angeles";
    expect(dateFrom({ year: 2026, month: 3, day: 8, hour: 2, minute: 30 }, la).toISOString()).toBe("2026-03-08T10:30:00.000Z");
    expect(dateFrom({ year: 2026, month: 11, day: 1, hour: 1, minute: 30 }, la).toISOString()).toBe("2026-11-01T08:30:00.000Z");
  });

  test("서머타임을 넘는 매주 반복은 벽시계 시각을 지킨다", () => {
    const s = scheduleFromICS(feed(event(
      "UID:la", "SUMMARY:la", "DTSTART;TZID=America/Los_Angeles:20260302T090000",
      "RRULE:FREQ=WEEKLY;BYDAY=MO")), seoul);
    const starts = occurrences(s, new Date("2026-03-01T00:00:00Z"), new Date("2026-03-17T00:00:00Z"));
    expect(starts.map((o) => o.start.toISOString())).toEqual([
      "2026-03-02T17:00:00.000Z", "2026-03-09T16:00:00.000Z", "2026-03-16T16:00:00.000Z",
    ]);
  });

  test("오래전에 시작한 반복도 창 근처로 건너뛰어 같은 회차를 낸다", () => {
    const s = schedule(feed(event(
      "UID:old", "SUMMARY:old", "DTSTART;TZID=Asia/Seoul:20210104T133000",
      "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO")));
    expect(occurrences(s, date(2026, 9, 27), date(2026, 10, 11)).map((o) => o.start)).toEqual([date(2026, 10, 5, 13, 30)]);
  });
});
