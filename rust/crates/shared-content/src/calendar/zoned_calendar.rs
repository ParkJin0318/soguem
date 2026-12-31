use std::cell::RefCell;
use std::collections::HashMap;

use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use jskit::re;
use jskit::regex::RegexExt;
use shared_base::pad2;

pub type TimeZoneID = String;

pub const UTC: &str = "UTC";

pub const DAY_MS: i64 = 86_400_000;
const LAST_MS: i64 = 8_640_000_000_000_000;
const UNKNOWN_ZONES: &[&str] = &["Etc/Unknown", "Factory", "posixrules", "localtime"];

thread_local! {
    static ZONES: RefCell<HashMap<String, TimeZone>> = RefCell::default();
}

fn find_zone(name: &str) -> Option<TimeZone> {
    if let Some(known) = ZONES.with_borrow(|zones| zones.get(name).cloned()) {
        return Some(known);
    }
    let zone =
        fixed_zone(name).or_else(|| if UNKNOWN_ZONES.iter().any(|unknown| unknown.eq_ignore_ascii_case(name)) { None } else { TimeZone::get(name).ok() })?;
    ZONES.with_borrow_mut(|zones| zones.insert(name.to_owned(), zone.clone()));
    Some(zone)
}

fn fixed_zone(name: &str) -> Option<TimeZone> {
    let groups = re!(r"^([+-])([01][0-9]|2[0-3])(?::?([0-5][0-9]))?$").groups(name)?;
    let number = |index: usize| groups[index].as_deref().map_or(0, |digits| digits.parse::<i32>().unwrap_or(0));
    let seconds = number(2) * 3600 + number(3) * 60;
    let seconds = if groups[1].as_deref() == Some("-") { -seconds } else { seconds };
    Offset::from_seconds(seconds).ok().map(TimeZone::fixed)
}

fn zone_or_utc(name: &str) -> TimeZone {
    find_zone(name).unwrap_or(TimeZone::UTC)
}

pub fn is_valid_time_zone(zone: &str) -> bool {
    find_zone(zone).is_some()
}

pub fn current_time_zone() -> TimeZoneID {
    TimeZone::system().iana_name().unwrap_or(UTC).to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WallClock {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub weekday: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WallClockInput {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl From<WallClock> for WallClockInput {
    fn from(at: WallClock) -> Self {
        WallClockInput { year: at.year, month: at.month, day: at.day, hour: at.hour, minute: at.minute, second: at.second }
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day_of_year - (153 * shifted + 2) / 5 + 1)
}

fn as_utc(at: WallClockInput) -> i64 {
    let bounded = |value: i64| value.clamp(-100_000_000, 100_000_000);
    let months = bounded(at.year) * 12 + bounded(at.month) - 1;
    let days = days_from_civil(months.div_euclid(12), months.rem_euclid(12) + 1, 1) + bounded(at.day) - 1;
    let seconds = bounded(at.hour) * 3600 + bounded(at.minute) * 60 + bounded(at.second);
    (days * DAY_MS + seconds * 1000).clamp(-LAST_MS, LAST_MS)
}

fn clock_at(local: i64) -> WallClock {
    let days = local.div_euclid(DAY_MS);
    let seconds = local.rem_euclid(DAY_MS) / 1000;
    let (year, month, day) = civil_from_days(days);
    WallClock { year, month, day, hour: seconds / 3600, minute: seconds / 60 % 60, second: seconds % 60, weekday: (days + 4).rem_euclid(7) + 1 }
}

fn offset_at(ms: i64, zone: &TimeZone) -> i64 {
    let seconds = ms.div_euclid(1000).clamp(Timestamp::MIN.as_second(), Timestamp::MAX.as_second());
    Timestamp::from_second(seconds).map_or(0, |at| i64::from(zone.to_offset(at).seconds()) * 1000)
}

pub fn wall_clock(date: i64, zone: &str) -> WallClock {
    clock_at(date + offset_at(date, &zone_or_utc(zone)))
}

pub fn date_from(input: impl Into<WallClockInput>, zone: &str) -> i64 {
    let zone = zone_or_utc(zone);
    let local = as_utc(input.into());
    let before = offset_at(local - DAY_MS, &zone);
    let after = offset_at(local + DAY_MS, &zone);
    if before == after {
        return local - before;
    }
    let candidates = [local - before.max(after), local - before.min(after)];
    candidates.into_iter().find(|ms| ms + offset_at(*ms, &zone) == local).unwrap_or(local - before)
}

pub fn day_stamp(date: i64, zone: &str) -> String {
    let at = wall_clock(date, zone);
    format!("{:04}-{}-{}", at.year, pad2(at.month), pad2(at.day))
}

fn day_of(at: WallClock) -> WallClockInput {
    WallClockInput { year: at.year, month: at.month, day: at.day, ..WallClockInput::default() }
}

pub fn start_of_day(date: i64, zone: &str) -> i64 {
    date_from(day_of(wall_clock(date, zone)), zone)
}

pub fn add_days(date: i64, days: i64, zone: &str) -> i64 {
    let at = wall_clock(date, zone);
    date_from(WallClock { day: at.day.saturating_add(days), ..at }, zone)
}

fn days_in(year: i64, month: i64) -> i64 {
    clock_at(as_utc(WallClockInput { year, month: month + 1, ..WallClockInput::default() })).day
}

fn add_months(date: i64, months: i64, zone: &str) -> i64 {
    let at = wall_clock(date, zone);
    let first = clock_at(as_utc(WallClockInput { year: at.year, month: at.month.saturating_add(months), day: 1, ..WallClockInput::default() }));
    date_from(WallClock { year: first.year, month: first.month, day: at.day.min(days_in(first.year, first.month)), ..at }, zone)
}

pub fn days_in_month(date: i64, zone: &str) -> i64 {
    let at = wall_clock(date, zone);
    days_in(at.year, at.month)
}

pub fn is_same_day(a: i64, b: i64, zone: &str) -> bool {
    day_of(wall_clock(a, zone)) == day_of(wall_clock(b, zone))
}

pub fn start_of_week(date: i64, zone: &str, first_weekday: i64) -> i64 {
    let day = start_of_day(date, zone);
    let back = (wall_clock(day, zone).weekday - first_weekday + 7) % 7;
    add_days(day, -back, zone)
}

pub fn start_of_month(date: i64, zone: &str) -> i64 {
    date_from(WallClockInput { day: 1, ..day_of(wall_clock(date, zone)) }, zone)
}

pub fn start_of_year(date: i64, zone: &str) -> i64 {
    date_from(WallClockInput { year: wall_clock(date, zone).year, month: 1, day: 1, ..WallClockInput::default() }, zone)
}

jskit::string_enum! {
    pub enum CalendarUnit { Day = "day", WeekOfYear = "weekOfYear", Month = "month", Year = "year" }
}

pub fn add_units(unit: CalendarUnit, date: i64, value: i64, zone: &str) -> i64 {
    match unit {
        CalendarUnit::Day => add_days(date, value, zone),
        CalendarUnit::WeekOfYear => add_days(date, value.saturating_mul(7), zone),
        CalendarUnit::Month => add_months(date, value, zone),
        CalendarUnit::Year => add_months(date, value.saturating_mul(12), zone),
    }
}

pub fn units_between(unit: CalendarUnit, from: i64, to: i64, zone: &str) -> i64 {
    if to < from {
        return -units_between(unit, to, from, zone);
    }
    let days = match unit {
        CalendarUnit::Day => 1,
        CalendarUnit::WeekOfYear => 7,
        CalendarUnit::Month => 31,
        CalendarUnit::Year => 366,
    };
    let mut n = ((to - from) / (days * DAY_MS) - 1).max(0);
    while add_units(unit, from, n + 1, zone) <= to {
        n += 1;
    }
    n
}
