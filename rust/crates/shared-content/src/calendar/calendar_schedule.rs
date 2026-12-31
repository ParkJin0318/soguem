use std::cmp::Ordering;

use indexmap::IndexMap;
use jskit::intl::{DateOptions, Style};
use shared_base::{compare_scalars, date_formatter, hour_minute, t};

use super::calendar_event_text::{is_private, recurrence_summary, split_meeting};
use super::ics_parser::{ICSDate, ICSEvent, ICSEventStatus, parse_ics};
use super::recurrence_rule::rule_occurrences;
use super::zoned_calendar::{DAY_MS, add_days, is_same_day, start_of_week, wall_clock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarOccurrence {
    pub uid: String,
    pub title: String,
    pub location: String,
    pub start: i64,
    pub end: i64,
    pub is_all_day: bool,
    pub is_tentative: bool,
    pub is_recurring: bool,
    pub recurrence_summary: Option<String>,
    pub meeting_url: Option<String>,
    pub notes: String,
    pub is_private: bool,
}

pub fn occurrence_id(occurrence: &CalendarOccurrence) -> String {
    let start = occurrence.start;
    if start % 1000 == 0 {
        format!("{}|{}.0", occurrence.uid, start / 1000)
    } else {
        format!("{}|{}", occurrence.uid, jskit::num::to_string(start as f64 / 1000.0))
    }
}

pub fn time_label(occurrence: &CalendarOccurrence, time_zone: &str) -> String {
    if occurrence.is_all_day {
        return t!("All day");
    }
    let clock = |date: i64| {
        let at = wall_clock(date, time_zone);
        hour_minute(at.hour, at.minute)
    };
    format!("{}~{}", clock(occurrence.start), clock(occurrence.end))
}

fn weekday_text(weekday: i64, style: Style) -> String {
    const SUNDAY: i64 = 1_672_531_200_000;
    let options = DateOptions { weekday: Some(style), time_zone: Some(jiff::tz::TimeZone::UTC), ..DateOptions::default() };
    date_formatter(&options, SUNDAY + (weekday - 1) * DAY_MS)
}

pub fn weekday_short_name(weekday: i64) -> String {
    weekday_text(weekday, Style::Short)
}

pub fn weekday_name(weekday: i64) -> String {
    weekday_text(weekday, Style::Long)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarDay {
    pub date: i64,
    pub is_today: bool,
    pub weekday: i64,
    pub holiday_name: Option<String>,
    pub occurrences: Vec<CalendarOccurrence>,
}

pub fn is_sunday(day: &CalendarDay) -> bool {
    day.weekday == 1
}

pub fn is_saturday(day: &CalendarDay) -> bool {
    day.weekday == 7
}

pub fn is_red_day(day: &CalendarDay) -> bool {
    is_sunday(day) || day.holiday_name.is_some()
}

pub fn day_number(day: &CalendarDay, time_zone: &str) -> String {
    wall_clock(day.date, time_zone).day.to_string()
}

pub fn weekday_symbol(day: &CalendarDay) -> String {
    weekday_short_name(day.weekday)
}

pub fn range_label(days: &[CalendarDay], time_zone: &str) -> String {
    let (Some(first), Some(last)) = (days.first(), days.last()) else { return String::new() };
    let a = wall_clock(first.date, time_zone);
    let b = wall_clock(last.date, time_zone);
    let year = if a.year == b.year { String::new() } else { format!("{}.", b.year) };
    format!("{}.{}.{} – {year}{}.{}", a.year, a.month, a.day, b.month, b.day)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CalendarSchedule {
    pub masters: Vec<ICSEvent>,
    pub overrides: IndexMap<String, IndexMap<i64, ICSEvent>>,
    pub series_by_uid: IndexMap<String, ICSEvent>,
}

pub fn schedule_from_events(events: &[ICSEvent]) -> CalendarSchedule {
    let mut schedule = CalendarSchedule::default();
    for event in events {
        if let Some(replaced) = &event.recurrence_id {
            schedule.overrides.entry(event.uid.clone()).or_default().insert(replaced.date, event.clone());
            continue;
        }
        if event.rrule.is_some() {
            schedule.series_by_uid.entry(event.uid.clone()).or_insert_with(|| event.clone());
        }
        schedule.masters.push(event.clone());
    }
    schedule
}

pub fn schedule_from_ics(ics: &str, time_zone: &str) -> CalendarSchedule {
    schedule_from_events(&parse_ics(ics, time_zone))
}

pub fn holiday_schedule(ics: &str, time_zone: &str) -> CalendarSchedule {
    let mut events = parse_ics(ics, time_zone);
    events.retain(|event| !event.description.starts_with("기념일"));
    schedule_from_events(&events)
}

fn by_start_then_title(a: &CalendarOccurrence, b: &CalendarOccurrence) -> Ordering {
    a.start.cmp(&b.start).then_with(|| compare_scalars(&a.title, &b.title))
}

pub fn occurrences(schedule: &CalendarSchedule, from: i64, to: i64) -> Vec<CalendarOccurrence> {
    let mut out = Vec::new();
    for master in schedule.masters.iter().filter(|event| event.status != ICSEventStatus::Cancelled) {
        let length = duration(master);
        let Some(rule) = &master.rrule else {
            let start = master.start.date;
            if overlaps(start, start + length, from, to) {
                out.push(occurrence(schedule, master, start, false));
            }
            continue;
        };
        let replaced = schedule.overrides.get(&master.uid);
        for start in rule_occurrences(rule, &master.start, from - length, to) {
            if replaced.is_some_and(|events| events.contains_key(&start)) || is_excluded(start, &master.exdates) {
                continue;
            }
            if overlaps(start, start + length, from, to) {
                out.push(occurrence(schedule, master, start, true));
            }
        }
    }
    for event in schedule.overrides.values().flat_map(IndexMap::values).filter(|event| event.status != ICSEventStatus::Cancelled) {
        let start = event.start.date;
        if overlaps(start, start + duration(event), from, to) {
            out.push(occurrence(schedule, event, start, true));
        }
    }
    out.sort_by(by_start_then_title);
    out
}

#[derive(Clone, Copy, Debug)]
pub struct WeekOptions<'a> {
    pub containing: i64,
    pub time_zone: &'a str,
    pub now: i64,
    pub holidays: Option<&'a CalendarSchedule>,
}

pub fn week(schedule: &CalendarSchedule, options: &WeekOptions<'_>) -> Vec<CalendarDay> {
    let zone = options.time_zone;
    let week_start = start_of_week(options.containing, zone, 1);
    let week_end = add_days(week_start, 7, zone);

    let all = occurrences(schedule, week_start, week_end);
    let mut holidays = options.holidays.map(|holidays| occurrences(holidays, week_start, week_end)).unwrap_or_default();
    holidays.retain(|item| item.is_all_day);

    (0..7)
        .map(|offset| {
            let day_start = add_days(week_start, offset, zone);
            let day_end = add_days(day_start, 1, zone);
            let on_day = |item: &&CalendarOccurrence| overlaps(item.start, item.end, day_start, day_end);
            let mut occurrences: Vec<CalendarOccurrence> = all.iter().filter(on_day).cloned().collect();
            occurrences.sort_by(|a, b| b.is_all_day.cmp(&a.is_all_day).then_with(|| by_start_then_title(a, b)));
            let names: Vec<&str> = holidays.iter().filter(on_day).map(|item| item.title.as_str()).collect();
            CalendarDay {
                date: day_start,
                is_today: is_same_day(day_start, options.now, zone),
                weekday: wall_clock(day_start, zone).weekday,
                holiday_name: (!names.is_empty()).then(|| names.join(", ")),
                occurrences,
            }
        })
        .collect()
}

fn occurrence(schedule: &CalendarSchedule, event: &ICSEvent, start: i64, recurring: bool) -> CalendarOccurrence {
    let series = schedule.series_by_uid.get(&event.uid);
    let meeting = split_meeting(&event.description);
    let hidden = is_private(event);
    CalendarOccurrence {
        uid: event.uid.clone(),
        title: if hidden { t!("Busy") } else { event.summary.clone() },
        location: event.location.clone(),
        start,
        end: start + duration(event),
        is_all_day: event.start.is_date_only,
        is_tentative: event.status == ICSEventStatus::Tentative,
        is_recurring: recurring || series.is_some(),
        recurrence_summary: series.and_then(|series| Some(recurrence_summary(series.rrule.as_ref()?, &series.start))),
        meeting_url: meeting.meeting_url,
        notes: meeting.notes,
        is_private: hidden,
    }
}

fn duration(event: &ICSEvent) -> i64 {
    match &event.end {
        Some(end) if end.date > event.start.date => end.date - event.start.date,
        _ if event.start.is_date_only => DAY_MS,
        _ => 0,
    }
}

fn overlaps(start: i64, end: i64, from: i64, to: i64) -> bool {
    if start == end { start >= from && start < to } else { start < to && end > from }
}

fn is_excluded(start: i64, exdates: &[ICSDate]) -> bool {
    exdates.iter().any(|excluded| excluded.date == start || (excluded.is_date_only && is_same_day(excluded.date, start, &excluded.time_zone)))
}
