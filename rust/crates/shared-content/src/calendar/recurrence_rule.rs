use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};
use jskit::text::{slice, slice_from};
use shared_base::{strict_int, swift_split};

use super::ics_parser::{ICSDate, ICSProperty, ics_date};
use super::zoned_calendar::{
    CalendarUnit, UTC, WallClock, WallClockInput, add_days, add_units, date_from, days_in_month, start_of_day, start_of_month, start_of_week, start_of_year,
    units_between, wall_clock,
};

jskit::string_enum! {
    pub enum RecurrenceFrequency { Daily = "DAILY", Weekly = "WEEKLY", Monthly = "MONTHLY", Yearly = "YEARLY" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeekdayRule {
    pub ordinal: Option<i64>,
    pub weekday: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurrenceRule {
    pub frequency: RecurrenceFrequency,
    pub interval: i64,
    pub until: Option<ICSDate>,
    pub count: Option<i64>,
    pub by_day: Vec<WeekdayRule>,
    pub by_month_day: Vec<i64>,
    pub week_start: i64,
}

const MAX_PERIODS: usize = 10_000;

fn weekday_of(token: &str) -> Option<i64> {
    Some(match token.to_uppercase().as_str() {
        "SU" => 1,
        "MO" => 2,
        "TU" => 3,
        "WE" => 4,
        "TH" => 5,
        "FR" => 6,
        "SA" => 7,
        _ => return None,
    })
}

pub fn parse_recurrence_rule(value: &str) -> Option<RecurrenceRule> {
    let mut parts = HashMap::new();
    for pair in swift_split(value, ';', None) {
        if let [key, raw] = swift_split(pair, '=', Some(1))[..] {
            parts.insert(key.to_uppercase(), raw);
        }
    }
    let part = |name: &str| parts.get(name).copied();
    let frequency = RecurrenceFrequency::parse(&part("FREQ")?.to_uppercase())?;
    Some(RecurrenceRule {
        frequency,
        interval: part("INTERVAL").and_then(strict_int).unwrap_or(1).max(1),
        until: part("UNTIL").and_then(|until| ics_date(&ICSProperty { name: "UNTIL".to_owned(), params: IndexMap::new(), value: until.to_owned() }, UTC, UTC)),
        count: part("COUNT").and_then(strict_int),
        by_day: swift_split(part("BYDAY").unwrap_or_default(), ',', None)
            .into_iter()
            .filter_map(|token| Some(WeekdayRule { weekday: weekday_of(slice_from(token, -2))?, ordinal: strict_int(slice(token, 0, -2)) }))
            .collect(),
        by_month_day: swift_split(part("BYMONTHDAY").unwrap_or_default(), ',', None).into_iter().filter_map(strict_int).collect(),
        week_start: part("WKST").and_then(weekday_of).unwrap_or(2),
    })
}

pub fn rule_occurrences(rule: &RecurrenceRule, start: &ICSDate, from: i64, to: i64) -> Vec<i64> {
    let zone = start.time_zone.as_str();
    let time = wall_clock(start.date, zone);
    let limit = until_limit(rule, zone);

    let (anchor, component) = match rule.frequency {
        RecurrenceFrequency::Daily => (start_of_day(start.date, zone), CalendarUnit::Day),
        RecurrenceFrequency::Weekly => (start_of_week(start.date, zone, rule.week_start), CalendarUnit::WeekOfYear),
        RecurrenceFrequency::Monthly => (start_of_month(start.date, zone), CalendarUnit::Month),
        RecurrenceFrequency::Yearly => (start_of_year(start.date, zone), CalendarUnit::Year),
    };

    let mut period = match rule.count {
        None => (units_between(component, anchor, from, zone) / rule.interval - 1).max(0),
        Some(_) => 0,
    };

    let mut out = Vec::new();
    let mut emitted = 0;
    for _ in 0..MAX_PERIODS {
        let period_start = add_units(component, anchor, period.saturating_mul(rule.interval), zone);
        if period_start >= to || limit.is_some_and(|limit| period_start > limit) {
            break;
        }
        for day in days_in(rule, period_start, start.date, zone) {
            let at = wall_clock(day, zone);
            let occurrence = date_from(WallClock { hour: time.hour, minute: time.minute, second: time.second, ..at }, zone);
            if occurrence < start.date {
                continue;
            }
            if limit.is_some_and(|limit| occurrence > limit) {
                return out;
            }
            emitted += 1;
            if rule.count.is_some_and(|count| emitted > count) {
                return out;
            }
            if occurrence >= from && occurrence < to {
                out.push(occurrence);
            }
        }
        period += 1;
    }
    out
}

fn sorted(mut offsets: Vec<i64>) -> Vec<i64> {
    offsets.sort_unstable();
    offsets
}

fn days_in(rule: &RecurrenceRule, period_start: i64, start: i64, zone: &str) -> Vec<i64> {
    let days = |offsets: Vec<i64>| offsets.into_iter().map(|offset| add_days(period_start, offset, zone)).collect();
    match rule.frequency {
        RecurrenceFrequency::Daily => {
            let weekday = wall_clock(period_start, zone).weekday;
            if !rule.by_day.is_empty() && !rule.by_day.iter().any(|entry| entry.weekday == weekday) {
                return Vec::new();
            }
            vec![period_start]
        }
        RecurrenceFrequency::Weekly => {
            let weekdays: Vec<i64> =
                if rule.by_day.is_empty() { vec![wall_clock(start, zone).weekday] } else { rule.by_day.iter().map(|entry| entry.weekday).collect() };
            days(sorted(weekdays.into_iter().map(|weekday| (weekday - rule.week_start + 7) % 7).collect()))
        }
        RecurrenceFrequency::Monthly => {
            let length = days_in_month(period_start, zone);
            let mut picked = IndexSet::new();
            if rule.by_day.is_empty() {
                let month_days = if rule.by_month_day.is_empty() { vec![wall_clock(start, zone).day] } else { rule.by_month_day.clone() };
                picked.extend(
                    month_days.into_iter().map(|day| if day > 0 { day - 1 } else { length.saturating_add(day) }).filter(|offset| (0..length).contains(offset)),
                );
            } else {
                let first_weekday = wall_clock(period_start, zone).weekday;
                for entry in &rule.by_day {
                    let all: Vec<i64> = ((entry.weekday - first_weekday + 7) % 7..length).step_by(7).collect();
                    match entry.ordinal {
                        Some(ordinal) => {
                            let index = if ordinal > 0 { ordinal - 1 } else { (all.len() as i64).saturating_add(ordinal) };
                            picked.extend(usize::try_from(index).ok().and_then(|index| all.get(index)));
                        }
                        None => picked.extend(all),
                    }
                }
            }
            days(sorted(picked.into_iter().collect()))
        }
        RecurrenceFrequency::Yearly => {
            let source = wall_clock(start, zone);
            let year = wall_clock(period_start, zone).year;
            let date = date_from(WallClockInput { year, month: source.month, day: source.day, ..WallClockInput::default() }, zone);
            if wall_clock(date, zone).day == source.day { vec![date] } else { Vec::new() }
        }
    }
}

fn until_limit(rule: &RecurrenceRule, zone: &str) -> Option<i64> {
    let until = rule.until.as_ref()?;
    if !until.is_date_only {
        return Some(until.date);
    }
    let at = wall_clock(until.date, &until.time_zone);
    Some(date_from(WallClock { hour: 23, minute: 59, second: 59, ..at }, zone))
}
