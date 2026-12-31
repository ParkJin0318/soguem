mod common;

use common::korean;
use shared_content::*;

const SEOUL: &str = "Asia/Seoul";
const LA: &str = "America/Los_Angeles";

fn wall(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> WallClockInput {
    WallClockInput { year, month, day, hour, minute, second: 0 }
}

fn date(year: i64, month: i64, day: i64) -> i64 {
    at(year, month, day, 0, 0)
}

fn at(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    date_from(wall(year, month, day, hour, minute), SEOUL)
}

fn feed(events: &[String]) -> String {
    format!("BEGIN:VCALENDAR\r\nX-WR-TIMEZONE:Asia/Seoul\r\n{}\r\nEND:VCALENDAR", events.join("\r\n"))
}

fn event(lines: &[&str]) -> String {
    format!("BEGIN:VEVENT\r\n{}\r\nEND:VEVENT", lines.join("\r\n"))
}

fn schedule(events: &[String]) -> CalendarSchedule {
    schedule_from_ics(&feed(events), SEOUL)
}

fn week_of(schedule: &CalendarSchedule, containing: i64, holidays: Option<&CalendarSchedule>) -> Vec<CalendarDay> {
    week(schedule, &WeekOptions { containing, time_zone: SEOUL, now: at(2026, 10, 2, 12, 0), holidays })
}

fn this_week(schedule: &CalendarSchedule) -> Vec<CalendarDay> {
    week_of(schedule, date(2026, 10, 2), None)
}

fn counts(days: &[CalendarDay]) -> Vec<usize> {
    days.iter().map(|day| day.occurrences.len()).collect()
}

fn titles(day: &CalendarDay) -> Vec<&str> {
    day.occurrences.iter().map(|each| each.title.as_str()).collect()
}

fn starts(found: &[CalendarOccurrence]) -> Vec<i64> {
    found.iter().map(|each| each.start).collect()
}

fn by_uid<'a>(found: &'a [CalendarOccurrence], uid: &str) -> Option<&'a CalendarOccurrence> {
    found.iter().find(|each| each.uid == uid)
}

#[test]
fn date_forms() {
    let events = parse_ics(
        &feed(&[
            event(&["UID:a", "SUMMARY:서울", "DTSTART;TZID=Asia/Seoul:20260915T130000", "DTEND;TZID=Asia/Seoul:20260915T140000"]),
            event(&["UID:b", "SUMMARY:UTC", "DTSTART:20260803T083000Z", "DTEND:20260803T090000Z"]),
            event(&["UID:c", "SUMMARY:종일", "DTSTART;VALUE=DATE:20260105", "DTEND;VALUE=DATE:20260106"]),
        ]),
        SEOUL,
    );
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].start.date, at(2026, 9, 15, 13, 0));
    assert_eq!(events[1].start.date, at(2026, 8, 3, 17, 30));
    assert!(events[2].start.is_date_only);
    assert_eq!(events[2].start.date, date(2026, 1, 5));
}

#[test]
fn unfold_and_unescape() {
    let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260101T000000Z\r\nSUMMARY:앞부분\r\n 뒷부분\\, 쉼표\r\nDESCRIPTION:첫 줄\\n둘째 줄\\;\\\\\r\nEND:VEVENT\r\nEND:VCALENDAR";
    let events = parse_ics(text, SEOUL);
    assert_eq!(events[0].summary, "앞부분뒷부분, 쉼표");
    assert_eq!(events[0].description, "첫 줄\n둘째 줄;\\");
}

#[test]
fn drops_broken_block() {
    let events = parse_ics(&feed(&[event(&["UID:broken", "SUMMARY:x"]), event(&["UID:ok", "SUMMARY:y", "DTSTART:20260101T000000Z"])]), SEOUL);
    assert_eq!(events.iter().map(|event| event.uid.as_str()).collect::<Vec<_>>(), ["ok"]);
}

#[test]
fn weekly_all_day_with_exdate() {
    let schedule = schedule(&[event(&[
        "UID:office",
        "SUMMARY:사무실",
        "DTSTART;VALUE=DATE:20260105",
        "DTEND;VALUE=DATE:20260106",
        "RRULE:FREQ=WEEKLY;UNTIL=20261229;INTERVAL=1;BYDAY=MO,TU",
        "EXDATE;VALUE=DATE:20260929",
    ])]);
    let days = this_week(&schedule);
    assert_eq!(counts(&days), [0, 1, 0, 0, 0, 0, 0]);
    let monday = &days[1].occurrences[0];
    assert!(monday.is_all_day && monday.is_recurring);
    assert_eq!(korean(|| time_label(monday, SEOUL)), "종일");
}

#[test]
fn timed_exdate() {
    let schedule = schedule(&[event(&[
        "UID:scrum",
        "SUMMARY:스크럼",
        "DTSTART;TZID=Asia/Seoul:20260901T104000",
        "DTEND;TZID=Asia/Seoul:20260901T110000",
        "RRULE:FREQ=WEEKLY;UNTIL=20261231T150000Z;INTERVAL=1;BYDAY=TU,WE,TH,FR",
        "EXDATE;TZID=Asia/Seoul:20260930T104000",
    ])]);
    let days = this_week(&schedule);
    assert_eq!(counts(&days), [0, 0, 1, 0, 1, 1, 0]);
    assert_eq!(time_label(&days[2].occurrences[0], SEOUL), "10:40~11:00");
}

#[test]
fn weekly_interval() {
    let schedule = schedule(&[event(&[
        "UID:tri",
        "SUMMARY:3주",
        "DTSTART;TZID=Asia/Seoul:20260902T100000",
        "DTEND;TZID=Asia/Seoul:20260902T110000",
        "RRULE:FREQ=WEEKLY;INTERVAL=3;BYDAY=WE",
    ])]);
    let found = occurrences(&schedule, date(2026, 9, 1), date(2026, 11, 1));
    assert_eq!(starts(&found), [at(2026, 9, 2, 10, 0), at(2026, 9, 23, 10, 0), at(2026, 10, 14, 10, 0)]);
}

#[test]
fn until_boundaries() {
    let until = |rule: &str| {
        let schedule = schedule(&[event(&["UID:d", "SUMMARY:d", "DTSTART;TZID=Asia/Seoul:20260907T090000", rule])]);
        occurrences(&schedule, date(2026, 9, 1), date(2026, 10, 1)).len()
    };
    assert_eq!(until("RRULE:FREQ=WEEKLY;UNTIL=20260914;BYDAY=MO"), 2);
    assert_eq!(until("RRULE:FREQ=WEEKLY;UNTIL=20260913T235959Z;BYDAY=MO"), 1);
}

#[test]
fn count() {
    let schedule = schedule(&[event(&["UID:c", "SUMMARY:c", "DTSTART;TZID=Asia/Seoul:20260901T090000", "RRULE:FREQ=WEEKLY;COUNT=3;BYDAY=TU,TH"])]);
    let found = occurrences(&schedule, date(2026, 1, 1), date(2027, 1, 1));
    assert_eq!(starts(&found), [at(2026, 9, 1, 9, 0), at(2026, 9, 3, 9, 0), at(2026, 9, 8, 9, 0)]);
}

#[test]
fn monthly_nth_weekday() {
    let schedule = schedule(&[
        event(&["UID:first", "SUMMARY:첫목", "DTSTART;TZID=Asia/Seoul:20260108T160000", "RRULE:FREQ=MONTHLY;INTERVAL=1;BYDAY=1TH"]),
        event(&["UID:last", "SUMMARY:끝목", "DTSTART;TZID=Asia/Seoul:20260129T160000", "RRULE:FREQ=MONTHLY;INTERVAL=1;BYDAY=-1TH"]),
    ]);
    let found = occurrences(&schedule, date(2026, 10, 1), date(2026, 11, 1));
    assert_eq!(starts(&found), [at(2026, 10, 1, 16, 0), at(2026, 10, 29, 16, 0)]);
}

#[test]
fn overrides() {
    let schedule = schedule(&[
        event(&[
            "UID:w",
            "SUMMARY:주간회의",
            "DTSTART;TZID=Asia/Seoul:20260727T133000",
            "DTEND;TZID=Asia/Seoul:20260727T153000",
            "RRULE:FREQ=WEEKLY;UNTIL=20270215T043000Z;INTERVAL=1;BYDAY=MO",
        ]),
        event(&[
            "UID:w",
            "SUMMARY:주간회의(변경)",
            "RECURRENCE-ID;X-VIRTUAL=TRUE;TZID=Asia/Seoul:20260928T133000",
            "DTSTART;TZID=Asia/Seoul:20260928T140000",
            "DTEND;TZID=Asia/Seoul:20260928T150000",
        ]),
        event(&[
            "UID:w",
            "SUMMARY:주간회의(이동)",
            "RECURRENCE-ID;TZID=Asia/Seoul:20260921T133000",
            "DTSTART;TZID=Asia/Seoul:20261001T100000",
            "DTEND;TZID=Asia/Seoul:20261001T110000",
        ]),
    ]);
    let days = this_week(&schedule);
    assert_eq!(titles(&days[1]), ["주간회의(변경)"]);
    assert_eq!(days[1].occurrences[0].start, at(2026, 9, 28, 14, 0));
    assert!(days[1].occurrences[0].is_recurring);
    assert_eq!(titles(&days[4]), ["주간회의(이동)"]);
    assert_eq!(week_of(&schedule, date(2026, 9, 21), None)[1].occurrences, []);
}

#[test]
fn orphan_and_cancelled() {
    let schedule = schedule(&[
        event(&[
            "UID:orphan",
            "SUMMARY:고아",
            "RECURRENCE-ID;TZID=Asia/Seoul:20260930T100000",
            "DTSTART;TZID=Asia/Seoul:20260930T100000",
            "DTEND;TZID=Asia/Seoul:20260930T103000",
        ]),
        event(&["UID:r", "SUMMARY:반복", "DTSTART;TZID=Asia/Seoul:20260901T090000", "DTEND;TZID=Asia/Seoul:20260901T093000", "RRULE:FREQ=WEEKLY;BYDAY=TU"]),
        event(&["UID:r", "SUMMARY:반복", "STATUS:CANCELLED", "RECURRENCE-ID;TZID=Asia/Seoul:20260929T090000", "DTSTART;TZID=Asia/Seoul:20260929T090000"]),
        event(&["UID:x", "SUMMARY:취소", "STATUS:CANCELLED", "DTSTART;TZID=Asia/Seoul:20261001T090000"]),
    ]);
    let days = this_week(&schedule);
    assert_eq!(days.iter().flat_map(titles).collect::<Vec<_>>(), ["고아"]);
}

#[test]
fn week_layout() {
    let schedule = schedule(&[
        event(&["UID:t", "SUMMARY:오후", "DTSTART;TZID=Asia/Seoul:20261002T130000", "DTEND;TZID=Asia/Seoul:20261002T143000"]),
        event(&["UID:a", "SUMMARY:재택", "DTSTART;VALUE=DATE:20261002", "DTEND;VALUE=DATE:20261003"]),
        event(&["UID:trip", "SUMMARY:출장", "DTSTART;VALUE=DATE:20260929", "DTEND;VALUE=DATE:20261001"]),
        event(&["UID:tentative", "SUMMARY:미정", "STATUS:TENTATIVE", "DTSTART;TZID=Asia/Seoul:20261002T090000"]),
    ]);
    let holidays = holiday_schedule(
        &feed(&[
            event(&["UID:h1", "SUMMARY:개천절", "DESCRIPTION:공휴일", "DTSTART;VALUE=DATE:20261003", "DTEND;VALUE=DATE:20261004"]),
            event(&["UID:h2", "SUMMARY:국군의날", "DESCRIPTION:기념일\\n기념일을 숨기려면", "DTSTART;VALUE=DATE:20261001", "DTEND;VALUE=DATE:20261002"]),
        ]),
        SEOUL,
    );
    let days = week_of(&schedule, date(2026, 10, 2), Some(&holidays));

    assert_eq!(days.len(), 7);
    assert_eq!(days[0].date, date(2026, 9, 27));
    assert!(is_sunday(&days[0]) && is_red_day(&days[0]));
    assert_eq!(day_number(&days[0], SEOUL), "27");
    assert_eq!(korean(|| weekday_symbol(&days[0])), "일");
    assert_eq!(range_label(&days, SEOUL), "2026.9.27 – 10.3");
    let year_end = week_of(&schedule, date(2026, 12, 31), None);
    assert_eq!(range_label(&year_end, SEOUL), "2026.12.27 – 2027.1.2");
    assert_eq!(days.iter().filter(|day| day.is_today).map(|day| day.date).collect::<Vec<_>>(), [date(2026, 10, 2)]);
    assert_eq!(days[6].holiday_name.as_deref(), Some("개천절"));
    assert!(is_red_day(&days[6]));
    assert_eq!(days[4].holiday_name, None);
    assert!(!is_red_day(&days[4]));
    assert_eq!(titles(&days[2]), ["출장"]);
    assert_eq!(titles(&days[3]), ["출장"]);
    assert_eq!(days[4].occurrences, []);
    assert_eq!(titles(&days[5]), ["재택", "미정", "오후"]);
    assert!(days[5].occurrences[1].is_tentative);
    assert!(!days[5].occurrences[2].is_recurring);
}

#[test]
fn all_day_ignores_feed_time_zone() {
    let holiday = event(&["UID:h", "SUMMARY:개천절", "DESCRIPTION:공휴일", "DTSTART;VALUE=DATE:20261003", "DTEND;VALUE=DATE:20261004"]);
    let holidays = holiday_schedule(&format!("BEGIN:VCALENDAR\r\nX-WR-TIMEZONE:UTC\r\n{holiday}\r\nEND:VCALENDAR"), SEOUL);
    let empty = schedule(&[]);
    let days = week_of(&empty, date(2026, 10, 4), Some(&holidays));
    assert!(days.iter().all(|day| day.holiday_name.is_none()));
    assert_eq!(week_of(&empty, date(2026, 10, 2), Some(&holidays))[6].holiday_name.as_deref(), Some("개천절"));
}

#[test]
fn detail_time_labels() {
    let schedule = schedule(&[
        event(&["UID:a", "SUMMARY:a", "DTSTART;TZID=Asia/Seoul:20261002T160000", "DTEND;TZID=Asia/Seoul:20261002T170000"]),
        event(&["UID:b", "SUMMARY:b", "DTSTART;TZID=Asia/Seoul:20261002T113000", "DTEND;TZID=Asia/Seoul:20261002T123000"]),
        event(&["UID:c", "SUMMARY:c", "DTSTART;TZID=Asia/Seoul:20261002T230000", "DTEND;TZID=Asia/Seoul:20261003T003000"]),
        event(&["UID:d", "SUMMARY:d", "DTSTART;VALUE=DATE:20261002", "DTEND;VALUE=DATE:20261003"]),
        event(&["UID:e", "SUMMARY:e", "DTSTART;VALUE=DATE:20260929", "DTEND;VALUE=DATE:20261001"]),
    ]);
    let all = occurrences(&schedule, date(2026, 9, 27), date(2026, 10, 4));
    let label = |uid: &str| korean(|| detail_time_label(by_uid(&all, uid).unwrap(), SEOUL));
    assert_eq!(label("a"), "2026. 10. 2. (금) 오후 04:00 - 오후 05:00 (1시간)");
    assert_eq!(label("b"), "2026. 10. 2. (금) 오전 11:30 - 오후 12:30 (1시간)");
    assert_eq!(label("c"), "2026. 10. 2. (금) 오후 11:00 - 2026. 10. 3. (토) 오전 12:30 (1시간 30분)");
    assert_eq!(label("d"), "2026. 10. 2. (금)");
    assert_eq!(label("e"), "2026. 9. 29. (화) - 2026. 9. 30. (수) (2일)");
}

#[test]
fn recurrence_summaries() {
    let schedule = schedule(&[
        event(&["UID:fri", "SUMMARY:금", "DTSTART;TZID=Asia/Seoul:20260904T160000", "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=FR"]),
        event(&["UID:fri", "SUMMARY:금(변경)", "RECURRENCE-ID;TZID=Asia/Seoul:20261002T160000", "DTSTART;TZID=Asia/Seoul:20261002T170000"]),
        event(&["UID:wk", "SUMMARY:평일", "DTSTART;TZID=Asia/Seoul:20260901T090000", "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TU,WE,TH"]),
        event(&["UID:bi", "SUMMARY:격주", "DTSTART;TZID=Asia/Seoul:20260928T090000", "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,MO"]),
        event(&["UID:last", "SUMMARY:끝목", "DTSTART;TZID=Asia/Seoul:20260924T090000", "RRULE:FREQ=MONTHLY;BYDAY=-1TH"]),
        event(&["UID:first", "SUMMARY:첫목", "DTSTART;TZID=Asia/Seoul:20261001T100000", "RRULE:FREQ=MONTHLY;BYDAY=1TH"]),
        event(&["UID:once", "SUMMARY:한번", "DTSTART;TZID=Asia/Seoul:20261001T110000"]),
    ]);
    let all = korean(|| occurrences(&schedule, date(2026, 9, 27), date(2026, 10, 4)));
    let summary = |title: &str| all.iter().find(|each| each.title == title).and_then(|each| each.recurrence_summary.as_deref());
    assert_eq!(summary("금(변경)"), Some("매주 금요일"));
    assert_eq!(summary("평일"), Some("매주 평일"));
    assert_eq!(summary("격주"), Some("격주 월, 화요일"));
    assert_eq!(summary("첫목"), Some("매월 첫째 목요일"));
    assert_eq!(by_uid(&all, "last"), None);
    assert_eq!(summary("한번"), None);
    let last = korean(|| occurrences(&schedule, date(2026, 10, 25), date(2026, 11, 1)));
    assert_eq!(by_uid(&last, "last").unwrap().recurrence_summary.as_deref(), Some("매월 마지막 목요일"));
}

#[test]
fn meeting_link() {
    let boilerplate = "DESCRIPTION:자리에서 진행합니다.\\nhttps://example.atlassian.net/wiki/x\\n\\nVideo meeting link is included. Please do not edit the following.\\nMeeting link: https://meet.google.com/abc-defg-hij\\nIf the link is invalid\\, please contact the event organizer.\\n";
    let schedule = schedule(&[
        event(&["UID:a", "SUMMARY:a", "DTSTART;TZID=Asia/Seoul:20261002T100000", boilerplate]),
        event(&["UID:b", "SUMMARY:b", "DTSTART;TZID=Asia/Seoul:20261002T110000", "DESCRIPTION:아래로 접속해 주세요.\\nhttps://team.zoom.us/j/123"]),
        event(&["UID:c", "SUMMARY:c", "DTSTART;TZID=Asia/Seoul:20261002T120000", "DESCRIPTION:문서 https://docs.google.com/x"]),
    ]);
    let all = occurrences(&schedule, date(2026, 10, 2), date(2026, 10, 3));
    let a = by_uid(&all, "a").unwrap();
    assert_eq!(a.meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
    assert_eq!(a.notes, "자리에서 진행합니다.\nhttps://example.atlassian.net/wiki/x");
    assert_eq!(linked_notes(a).into_iter().filter_map(|run| run.link).collect::<Vec<_>>(), ["https://example.atlassian.net/wiki/x"]);
    let b = by_uid(&all, "b").unwrap();
    assert_eq!(b.meeting_url.as_deref(), Some("https://team.zoom.us/j/123"));
    assert_eq!(b.notes, "아래로 접속해 주세요.\nhttps://team.zoom.us/j/123");
    let c = by_uid(&all, "c").unwrap();
    assert_eq!(c.meeting_url, None);
    assert_eq!(c.notes, "문서 https://docs.google.com/x");
}

#[test]
fn private_events() {
    let schedule = schedule(&[
        event(&[
            "UID:a",
            "SUMMARY:Busy",
            "DESCRIPTION:",
            "LOCATION:",
            "DTSTART;TZID=Asia/Seoul:20261002T183000",
            "DTEND;TZID=Asia/Seoul:20261002T203000",
            "RRULE:FREQ=WEEKLY;BYDAY=FR",
        ]),
        event(&["UID:b", "SUMMARY:면담", "CLASS:PRIVATE", "DTSTART;TZID=Asia/Seoul:20261002T100000"]),
        event(&["UID:c", "SUMMARY:Busy", "DESCRIPTION:바쁜 척 금지 회의", "DTSTART;TZID=Asia/Seoul:20261002T110000"]),
    ]);
    let all = korean(|| occurrences(&schedule, date(2026, 10, 2), date(2026, 10, 3)));
    let found = |uid: &str| by_uid(&all, uid).unwrap();
    assert!(found("a").is_private);
    assert_eq!(found("a").title, "일정있음");
    assert_eq!(time_label(found("a"), SEOUL), "18:30~20:30");
    assert!(found("b").is_private);
    assert_eq!(found("b").title, "일정있음");
    assert!(!found("c").is_private);
    assert_eq!(found("c").title, "Busy");
}

fn iso(date: i64) -> String {
    jskit::time::iso(date)
}

#[test]
fn 벽시계_변환은_머신_시간대와_무관하다() {
    assert_eq!(iso(at(2026, 10, 2, 14, 0)), "2026-10-02T05:00:00.000Z");
    assert_eq!(iso(date_from(wall(2026, 3, 8, 1, 30), LA)), "2026-03-08T09:30:00.000Z");
}

#[test]
fn 서머타임_경계에서_없는_시각은_뒤로_밀고_두_번_오는_시각은_앞의_것() {
    assert_eq!(iso(date_from(wall(2026, 3, 8, 2, 30), LA)), "2026-03-08T10:30:00.000Z");
    assert_eq!(iso(date_from(wall(2026, 11, 1, 1, 30), LA)), "2026-11-01T08:30:00.000Z");
}

#[test]
fn 서머타임을_넘는_매주_반복은_벽시계_시각을_지킨다() {
    let schedule = schedule(&[event(&["UID:la", "SUMMARY:la", "DTSTART;TZID=America/Los_Angeles:20260302T090000", "RRULE:FREQ=WEEKLY;BYDAY=MO"])]);
    let utc = |month, day| date_from(wall(2026, month, day, 0, 0), UTC);
    let found = occurrences(&schedule, utc(3, 1), utc(3, 17));
    assert_eq!(starts(&found).into_iter().map(iso).collect::<Vec<_>>(), ["2026-03-02T17:00:00.000Z", "2026-03-09T16:00:00.000Z", "2026-03-16T16:00:00.000Z"]);
}

#[test]
fn 오래전에_시작한_반복도_창_근처로_건너뛰어_같은_회차를_낸다() {
    let schedule = schedule(&[event(&["UID:old", "SUMMARY:old", "DTSTART;TZID=Asia/Seoul:20210104T133000", "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO"])]);
    assert_eq!(starts(&occurrences(&schedule, date(2026, 9, 27), date(2026, 10, 11))), [at(2026, 10, 5, 13, 30)]);
}
