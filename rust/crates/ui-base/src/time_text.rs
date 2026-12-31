use jskit::intl::{self, DateOptions, RelativeUnit, Style};
use shared_base::{intl_locale, t};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct When(Option<i64>);

impl From<i64> for When {
    fn from(ms: i64) -> Self {
        When(Some(ms))
    }
}

impl From<f64> for When {
    fn from(ms: f64) -> Self {
        When(ms.is_finite().then_some(ms as i64))
    }
}

impl From<&str> for When {
    fn from(text: &str) -> Self {
        When(jskit::time::parse(text))
    }
}

impl From<&String> for When {
    fn from(text: &String) -> Self {
        When::from(text.as_str())
    }
}

impl From<String> for When {
    fn from(text: String) -> Self {
        When::from(text.as_str())
    }
}

const INVALID: &str = "Invalid Date";
const NUMERIC: Option<Style> = Some(Style::Numeric);
const TWO_DIGIT: Option<Style> = Some(Style::TwoDigit);
const LONG: Option<Style> = Some(Style::Long);

fn write(when: impl Into<When>, options: &DateOptions) -> String {
    when.into().0.map_or_else(|| INVALID.to_owned(), |ms| intl::date(&intl_locale(), options, ms))
}

fn time_options() -> DateOptions {
    DateOptions { hour: NUMERIC, minute: TWO_DIGIT, ..DateOptions::default() }
}

pub fn time_text(when: impl Into<When>) -> String {
    write(when, &time_options())
}

pub fn bare_time_text(when: impl Into<When>) -> String {
    let Some(ms) = when.into().0 else { return INVALID.to_owned() };
    let parts = intl::date_parts(&intl_locale(), &time_options(), ms);
    let text: String = parts.into_iter().filter(|(kind, _)| *kind != "dayPeriod").map(|(_, text)| text).collect();
    jskit::text::trim(&text).to_owned()
}

pub fn day_time_text(when: impl Into<When>) -> String {
    write(when, &DateOptions { month: NUMERIC, day: NUMERIC, ..time_options() })
}

pub fn long_day_time_text(when: impl Into<When>) -> String {
    write(when, &DateOptions { month: LONG, day: NUMERIC, ..time_options() })
}

pub fn seconds_time_text(when: impl Into<When>) -> String {
    write(when, &DateOptions { hour: TWO_DIGIT, minute: TWO_DIGIT, second: TWO_DIGIT, hour12: Some(false), ..DateOptions::default() })
}

pub fn full_day_text(when: impl Into<When>) -> String {
    write(when, &DateOptions { month: LONG, day: NUMERIC, weekday: LONG, ..DateOptions::default() })
}

pub fn elapsed_text(from: impl Into<When>, to: impl Into<When>) -> String {
    let (Some(from), Some(to)) = (from.into().0, to.into().0) else { return INVALID.to_owned() };
    let seconds = (to - from).div_euclid(1000).max(0);
    if seconds < 60 {
        return t!("{seconds}s", seconds = seconds);
    }
    t!("{seconds}m {seconds2}s", seconds = seconds / 60, seconds2 = seconds % 60)
}

pub fn relative_time(when: impl Into<When>) -> String {
    relative_time_at(when, jskit::time::now_ms())
}

pub fn relative_time_at(when: impl Into<When>, now: i64) -> String {
    let when = when.into();
    let Some(ms) = when.0 else { return INVALID.to_owned() };
    let rounded = |value: f64| jskit::num::round(value);
    let seconds = rounded((ms - now) as f64 / 1000.0);
    let relative = |divisor: f64, unit: RelativeUnit| intl::relative(&intl_locale(), rounded(seconds / divisor), unit, true, false);
    match seconds.abs() {
        abs if abs < 60.0 => t!("Just now"),
        abs if abs < 3600.0 => relative(60.0, RelativeUnit::Minute),
        abs if abs < 86400.0 => relative(3600.0, RelativeUnit::Hour),
        abs if abs < 86400.0 * 30.0 => relative(86400.0, RelativeUnit::Day),
        _ => write(when, &DateOptions { year: NUMERIC, month: Some(Style::Short), day: NUMERIC, ..DateOptions::default() }),
    }
}
