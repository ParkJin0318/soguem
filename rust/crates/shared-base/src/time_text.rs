use agent_protocol::{date_formatter, t};
use jskit::intl::{DateOptions, Style};
use jskit::time::here;

pub fn pad2(value: impl Into<i64>) -> String {
    format!("{:0>2}", value.into().to_string())
}

pub fn hour_minute(hour: impl Into<i64>, minute: impl Into<i64>) -> String {
    format!("{}:{}", pad2(hour), pad2(minute))
}

pub fn local_day_stamp(ms: i64) -> String {
    let at = here(ms);
    format!("{:0>4}-{}-{}", at.year().to_string(), pad2(at.month()), pad2(at.day()))
}

pub fn local_minute_stamp(ms: i64) -> String {
    let at = here(ms);
    format!("{} {}", local_day_stamp(ms), hour_minute(at.hour(), at.minute()))
}

pub fn month_name(month: impl Into<i64>) -> String {
    const JANUARY: i64 = 946_684_800_000;
    const DAYS_BEFORE: [i64; 12] = [0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335];
    let index = (month.into() - 1).rem_euclid(12) as usize;
    let options = DateOptions { month: Some(Style::Short), time_zone: Some(jiff::tz::TimeZone::UTC), ..DateOptions::default() };
    date_formatter(&options, JANUARY + DAYS_BEFORE[index] * 86_400_000)
}

pub fn month_day(ms: i64) -> String {
    date_formatter(&DateOptions { month: Some(Style::Short), day: Some(Style::Numeric), ..DateOptions::default() }, ms)
}

pub fn local_day_time(ms: i64) -> String {
    let at = here(ms);
    t!("{date}, {time}", date = month_day(ms), time = hour_minute(at.hour(), at.minute()))
}

fn whole_seconds(seconds: f64) -> i64 {
    if seconds.is_finite() { (seconds as i64).max(0) } else { 0 }
}

pub fn timer_text(seconds: f64) -> String {
    let total = whole_seconds(seconds);
    if total >= 3600 {
        return format!("{}:{}:{}", total / 3600, pad2(total % 3600 / 60), pad2(total % 60));
    }
    minute_second(seconds)
}

pub fn clock_text(seconds: f64) -> String {
    let total = whole_seconds(seconds);
    let minutes = total % 3600 / 60;
    if total >= 3600 {
        return format!("{}:{}:{}", total / 3600, pad2(minutes), pad2(total % 60));
    }
    format!("{minutes}:{}", pad2(total % 60))
}

pub fn minute_second(seconds: f64) -> String {
    let total = whole_seconds(seconds);
    format!("{}:{}", pad2(total / 60), pad2(total % 60))
}
