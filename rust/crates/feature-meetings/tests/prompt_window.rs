mod support;

use feature_meetings::app::meeting_prompt_window::{due, next_boundary};
use shared_content::calendar::zoned_calendar::{WallClockInput, date_from};
use shared_content::{CalendarSchedule, occurrence_id, schedule_from_ics};
use support::korean;

const SEOUL: &str = "Asia/Seoul";

fn date(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    date_from(WallClockInput { year, month, day, hour, minute, second: 0 }, SEOUL)
}

fn event(lines: &[&str]) -> String {
    [&["BEGIN:VEVENT"], lines, &["END:VEVENT"]].concat().join("\r\n")
}

fn schedule(events: &[String]) -> CalendarSchedule {
    korean();
    let lines = ["BEGIN:VCALENDAR", "X-WR-TIMEZONE:Asia/Seoul"].into_iter().chain(events.iter().map(String::as_str)).chain(["END:VCALENDAR"]);
    schedule_from_ics(&lines.collect::<Vec<_>>().join("\r\n"), SEOUL)
}

fn at(base: i64, seconds: i64) -> i64 {
    base + seconds * 1000
}

fn due_uid(schedule: &CalendarSchedule, now: i64) -> Option<String> {
    due(schedule, now, None).map(|occurrence| occurrence.uid)
}

#[test]
fn prompt_window_edges() {
    let s = schedule(&[event(&["UID:a", "SUMMARY:주간 회의", "DTSTART;TZID=Asia/Seoul:20261002T140000", "DTEND;TZID=Asia/Seoul:20261002T150000"])]);
    let start = date(2026, 10, 2, 14, 0);
    assert_eq!(due_uid(&s, at(start, -61)), None);
    assert_eq!(due_uid(&s, at(start, -60)).as_deref(), Some("a"));
    assert_eq!(due_uid(&s, at(start, 179)).as_deref(), Some("a"));
    assert_eq!(due_uid(&s, at(start, 180)), None);
    assert_eq!(due_uid(&s, at(start, 1_800)), None);
}

#[test]
fn prompt_window_filters() {
    let s = schedule(&[
        event(&["UID:allday", "SUMMARY:워크숍", "DTSTART;VALUE=DATE:20261002", "DTEND;VALUE=DATE:20261003"]),
        event(&["UID:private", "SUMMARY:면담", "CLASS:PRIVATE", "DTSTART;TZID=Asia/Seoul:20261002T100000"]),
        event(&["UID:tentative", "SUMMARY:미정 회의", "STATUS:TENTATIVE", "DTSTART;TZID=Asia/Seoul:20261002T110000"]),
    ]);
    assert_eq!(due_uid(&s, date(2026, 10, 2, 0, 0)), None);
    assert_eq!(due_uid(&s, date(2026, 10, 2, 10, 0)), None);
    assert_eq!(due_uid(&s, date(2026, 10, 2, 11, 0)).as_deref(), Some("tentative"));
}

#[test]
fn prompt_window_overlap_and_recurrence() {
    let s = schedule(&[
        event(&["UID:early", "SUMMARY:앞", "DTSTART;TZID=Asia/Seoul:20261002T140000"]),
        event(&["UID:late", "SUMMARY:뒤", "DTSTART;TZID=Asia/Seoul:20261002T140100"]),
        event(&[
            "UID:weekly",
            "SUMMARY:주간",
            "DTSTART;TZID=Asia/Seoul:20260925T160000",
            "DTEND;TZID=Asia/Seoul:20260925T163000",
            "RRULE:FREQ=WEEKLY;BYDAY=FR",
        ]),
    ]);
    assert_eq!(due_uid(&s, date(2026, 10, 2, 14, 1)).as_deref(), Some("early"));
    assert_eq!(due_uid(&s, date(2026, 10, 2, 14, 3)).as_deref(), Some("late"));
    let this_week = due(&s, date(2026, 10, 2, 16, 0), None).unwrap();
    let next_week = due(&s, date(2026, 10, 9, 16, 0), None).unwrap();
    assert_eq!(this_week.uid, "weekly");
    assert_eq!(next_week.uid, "weekly");
    assert_ne!(occurrence_id(&this_week), occurrence_id(&next_week));
}

#[test]
fn prompt_window_next_boundary() {
    let s = schedule(&[
        event(&["UID:a", "SUMMARY:회의", "DTSTART;TZID=Asia/Seoul:20261002T140000"]),
        event(&["UID:b", "SUMMARY:종일", "DTSTART;VALUE=DATE:20261002"]),
    ]);
    let start = date(2026, 10, 2, 14, 0);
    assert_eq!(next_boundary(&s, date(2026, 10, 2, 9, 0), None), Some(at(start, -60)));
    assert_eq!(next_boundary(&s, start, None), Some(at(start, 180)));
    assert_eq!(next_boundary(&s, at(start, 180), None), None);
}
