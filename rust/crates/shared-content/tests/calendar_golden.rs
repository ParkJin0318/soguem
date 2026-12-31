mod common;

use common::*;
use serde_json::{Value, json};
use shared_content::*;

fn wall(value: &Value) -> WallClockInput {
    let at = |index: usize| int(&value[index]);
    WallClockInput { year: at(0), month: at(1), day: at(2), hour: at(3), minute: at(4), second: at(5) }
}

fn date_out(date: &ICSDate) -> Value {
    json!([date.date, date.is_date_only, date.time_zone])
}

fn rule_out(rule: &RecurrenceRule) -> Value {
    let days: Vec<Value> = rule.by_day.iter().map(|day| json!([day.ordinal, day.weekday])).collect();
    json!([rule.frequency.as_str(), rule.interval, rule.until.as_ref().map(date_out), rule.count, days, rule.by_month_day, rule.week_start])
}

fn event_out(event: &ICSEvent, known: bool) -> Value {
    json!([
        if known { &event.uid } else { "(new)" },
        event.summary,
        event.location,
        event.description,
        date_out(&event.start),
        event.end.as_ref().map(date_out),
        event.rrule.as_ref().map(rule_out),
        event.exdates.iter().map(date_out).collect::<Vec<_>>(),
        event.recurrence_id.as_ref().map(date_out),
        event.status.as_str(),
        event.is_private_class,
    ])
}

fn occurrence_out(found: &CalendarOccurrence) -> Value {
    json!([
        found.uid,
        found.title,
        found.location,
        found.start,
        found.end,
        found.is_all_day,
        found.is_tentative,
        found.is_recurring,
        found.recurrence_summary,
        found.meeting_url,
        found.notes,
        found.is_private,
    ])
}

fn day_out(day: &CalendarDay, zone: &str) -> Value {
    json!([
        day.date,
        day.is_today,
        day.weekday,
        day.holiday_name,
        day.occurrences.iter().map(occurrence_id).collect::<Vec<_>>(),
        is_red_day(day),
        is_saturday(day),
        day_number(day, zone),
        weekday_symbol(day),
    ])
}

fn start_at(ms: &Value, zone: &Value) -> ICSDate {
    ICSDate { date: int(ms), is_date_only: false, time_zone: text(zone).to_owned() }
}

fn unit(value: &Value) -> CalendarUnit {
    CalendarUnit::parse(text(value)).unwrap()
}

#[test]
fn zoned_calendar_matches_the_original() {
    let cases = golden("zoned-calendar");
    compare(&cases, "wallClock", |a| {
        let at = wall_clock(int(&a[0]), text(&a[1]));
        json!([at.year, at.month, at.day, at.hour, at.minute, at.second, at.weekday])
    });
    compare(&cases, "dateFrom", |a| json!(date_from(wall(&a[0]), text(&a[1]))));
    compare(&cases, "dayStamp", |a| json!(day_stamp(int(&a[0]), text(&a[1]))));
    compare(&cases, "startOfDay", |a| json!(start_of_day(int(&a[0]), text(&a[1]))));
    compare(&cases, "startOfMonth", |a| json!(start_of_month(int(&a[0]), text(&a[1]))));
    compare(&cases, "startOfYear", |a| json!(start_of_year(int(&a[0]), text(&a[1]))));
    compare(&cases, "daysInMonth", |a| json!(days_in_month(int(&a[0]), text(&a[1]))));
    compare(&cases, "startOfWeek", |a| json!(start_of_week(int(&a[0]), text(&a[1]), int(&a[2]))));
    compare(&cases, "addUnits", |a| json!(add_units(unit(&a[0]), int(&a[1]), int(&a[2]), text(&a[3]))));
    compare(&cases, "unitsBetween", |a| json!(units_between(unit(&a[0]), int(&a[1]), int(&a[2]), text(&a[3]))));
    compare(&cases, "isSameDay", |a| json!(is_same_day(int(&a[0]), int(&a[1]), text(&a[2]))));
    compare(&cases, "isValidTimeZone", |a| json!(is_valid_time_zone(text(&a[0]))));
}

#[test]
fn recurrence_matches_the_original() {
    let cases = golden("recurrence");
    compare(&cases, "parseRecurrenceRule", |a| json!(parse_recurrence_rule(text(&a[0])).as_ref().map(rule_out)));
    compare(&cases, "ruleOccurrences", |a| {
        let rule = parse_recurrence_rule(text(&a[0])).unwrap();
        json!(rule_occurrences(&rule, &start_at(&a[1], &a[2]), int(&a[3]), int(&a[4])))
    });
    compare(&cases, "recurrenceSummary", |a| {
        let rule = parse_recurrence_rule(text(&a[1])).unwrap();
        json!(in_locale(&a[0], || recurrence_summary(&rule, &start_at(&a[2], &a[3]))))
    });
}

#[test]
fn calendar_matches_the_original() {
    let cases = golden("calendar");
    let documents = &cases["documents"];
    let document = |index: &Value| text(&documents[int(index) as usize][0]);
    compare(&cases, "parseICS", |a| {
        let known = !document(&a[0]).contains("uid 없음");
        parse_ics(document(&a[0]), text(&a[1])).iter().map(|event| event_out(event, known)).collect()
    });
    compare(&cases, "holidays", |a| json!(holiday_schedule(document(&a[0]), text(&a[1])).masters.iter().map(|event| &event.summary).collect::<Vec<_>>()));
    compare(&cases, "splitMeeting", |a| {
        let split = split_meeting(text(&a[0]));
        json!([split.meeting_url, split.notes])
    });
    let blank = schedule_from_ics("BEGIN:VEVENT\nUID:a\nDTSTART:20261002T010203Z\nEND:VEVENT", "UTC");
    let blank = occurrences(&blank, 0, i64::MAX / 4).remove(0);
    compare(&cases, "linkedNotes", |a| json!(linked_notes(&CalendarOccurrence { notes: text(&a[0]).to_owned(), ..blank.clone() })));

    let cases = golden("occurrences");
    let schedule = |index: &Value, zone: &Value| schedule_from_ics(document(index), text(zone));
    let holidays = document(&json!(10));
    compare(&cases, "occurrences", |a| {
        in_locale(&a[1], || occurrences(&schedule(&a[0], &a[2]), int(&a[3]), int(&a[4])).iter().take(60).map(occurrence_out).collect())
    });
    compare(&cases, "labels", |a| {
        let zone = text(&a[2]);
        let found = occurrences(&schedule(&a[0], &a[2]), int(&a[3]), int(&a[4]));
        in_locale(&a[1], || found.iter().take(12).map(|each| json!([occurrence_id(each), time_label(each, zone), detail_time_label(each, zone)])).collect())
    });
    compare(&cases, "week", |a| {
        let zone = text(&a[2]);
        let holidays = holiday_schedule(holidays, zone);
        in_locale(&a[1], || {
            let days = week(&schedule(&a[0], &a[2]), &WeekOptions { containing: int(&a[3]), time_zone: zone, now: int(&a[4]), holidays: Some(&holidays) });
            json!([range_label(&days, zone), days.iter().map(|day| day_out(day, zone)).collect::<Vec<_>>()])
        })
    });
    compare(&cases, "weekdays", |a| in_locale(&a[0], || json!([weekday_short_name(int(&a[1])), weekday_name(int(&a[1]))])));
}
