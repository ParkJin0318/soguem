use jskit::{num, text, time};
use shared_base::{pad2, to_iso};
use shared_content::{
    CalendarDay, CalendarOccurrence, CalendarSchedule, WeekOptions, add_days, day_number, detail_time_label, is_red_day, is_saturday, linked_notes,
    occurrence_id, occurrences, range_label, time_label, wall_clock, week, weekday_symbol,
};
use shared_protocol::{CalendarDayTone, CalendarDayValue, CalendarOccurrenceValue, CalendarState as StateName, CalendarValue, CalendarWeekValue};
use soguem_tools::{AppCalendarEvent, AppCalendarEvents, AppCalendarState};

use crate::calendar_store::CalendarState;

pub fn calendar_value(state: &CalendarState, has_schedule: bool, revision: i64) -> CalendarValue {
    let (name, message) = match state {
        CalendarState::Idle => (StateName::Idle, None),
        CalendarState::Loading => (StateName::Loading, None),
        CalendarState::Loaded => (StateName::Loaded, None),
        CalendarState::Failed { message } => (StateName::Failed, Some(message.clone())),
        CalendarState::Unconfigured => (StateName::Unconfigured, None),
    };
    CalendarValue { state: name, message, has_schedule, revision }
}

fn occurrence_value(occurrence: &CalendarOccurrence, day_start: i64, time_zone: &str) -> CalendarOccurrenceValue {
    CalendarOccurrenceValue {
        key: format!("{}|{}", num::to_string(day_start as f64 / 1000.0), occurrence_id(occurrence)),
        title: occurrence.title.clone(),
        time_label: time_label(occurrence, time_zone),
        is_private: occurrence.is_private,
        is_recurring: occurrence.is_recurring,
        is_tentative: occurrence.is_tentative,
        detail_time_label: detail_time_label(occurrence, time_zone),
        recurrence_summary: occurrence.recurrence_summary.clone(),
        meeting_url: occurrence.meeting_url.clone(),
        location: occurrence.location.clone(),
        notes: linked_notes(occurrence),
    }
}

fn tone(day: &CalendarDay) -> CalendarDayTone {
    if is_red_day(day) {
        CalendarDayTone::Red
    } else if is_saturday(day) {
        CalendarDayTone::Blue
    } else {
        CalendarDayTone::Default
    }
}

pub struct CalendarWeekInput<'a> {
    pub schedule: Option<&'a CalendarSchedule>,
    pub holidays: Option<&'a CalendarSchedule>,
    pub anchor: i64,
    pub time_zone: &'a str,
    pub now: i64,
}

pub fn calendar_week_value(input: &CalendarWeekInput<'_>) -> CalendarWeekValue {
    let CalendarWeekInput { schedule, holidays, anchor, time_zone, now } = *input;
    let none = CalendarSchedule::default();
    let days = week(schedule.unwrap_or(&none), &WeekOptions { containing: anchor, time_zone, now, holidays });
    CalendarWeekValue {
        range_label: range_label(&days, time_zone),
        previous_anchor: time::iso(add_days(anchor, -7, time_zone)),
        next_anchor: time::iso(add_days(anchor, 7, time_zone)),
        has_schedule: schedule.is_some(),
        days: days
            .iter()
            .map(|day| CalendarDayValue {
                date: time::iso(day.date),
                is_today: day.is_today,
                day_number: day_number(day, time_zone),
                weekday_symbol: weekday_symbol(day),
                tone: tone(day),
                holiday_name: day.holiday_name.clone(),
                occurrences: day.occurrences.iter().map(|occurrence| occurrence_value(occurrence, day.date, time_zone)).collect(),
            })
            .collect(),
    }
}

pub struct AppCalendarInput<'a> {
    pub schedule: Option<&'a CalendarSchedule>,
    pub state: &'a CalendarState,
    pub from: i64,
    pub to: i64,
    pub time_zone: &'a str,
}

pub fn app_calendar_events(input: &AppCalendarInput<'_>) -> AppCalendarEvents {
    let AppCalendarInput { schedule, state, from, to, time_zone } = *input;
    let name = match (schedule, state) {
        (Some(_), _) => AppCalendarState::Ready,
        (None, CalendarState::Unconfigured) => AppCalendarState::Unconfigured,
        (None, CalendarState::Failed { .. }) => AppCalendarState::Failed,
        (None, CalendarState::Idle | CalendarState::Loading | CalendarState::Loaded) => AppCalendarState::Loading,
    };
    let message = match state {
        CalendarState::Failed { message } => Some(message.clone()),
        _ => None,
    };
    let found = schedule.map(|schedule| occurrences(schedule, from, to)).unwrap_or_default();
    AppCalendarEvents {
        state: name,
        message,
        time_zone: time_zone.to_owned(),
        from: to_iso(from),
        to: to_iso(to),
        events: found.into_iter().map(|occurrence| app_calendar_event(occurrence, time_zone)).collect(),
    }
}

fn app_calendar_event(occurrence: CalendarOccurrence, time_zone: &str) -> AppCalendarEvent {
    let day = wall_clock(occurrence.start, time_zone);
    AppCalendarEvent {
        id: occurrence_id(&occurrence),
        date: format!("{}-{}-{}", day.year, pad2(day.month), pad2(day.day)),
        time_label: time_label(&occurrence, time_zone),
        start: to_iso(occurrence.start),
        end: to_iso(occurrence.end),
        all_day: occurrence.is_all_day,
        location: Some(occurrence.location).filter(|location| !location.is_empty()),
        meeting_url: occurrence.meeting_url,
        notes: Some(occurrence.notes).filter(|notes| !text::trim(notes).is_empty()),
        is_private: occurrence.is_private,
        is_tentative: occurrence.is_tentative,
        is_recurring: occurrence.is_recurring,
        recurrence: occurrence.recurrence_summary,
        title: occurrence.title,
    }
}
