use jiff::civil::Date;
use jskit::re;
use jskit::time::{iso, now_ms, parse, zoned};
use serde_json::Value;
use zodlite::Schema;

const YEAR_ZERO: i64 = -62_167_219_200_000;
const YEAR_TEN_THOUSAND: i64 = 253_402_300_800_000;

pub type ISODate = String;

pub fn iso_date() -> Schema {
    zodlite::string().js_regex(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")
}

pub fn to_iso(ms: i64) -> ISODate {
    let text = iso(ms);
    format!("{}Z", &text[..text.len() - ".000Z".len()])
}

pub fn now() -> ISODate {
    to_iso(now_ms())
}

pub fn from_iso(value: &str) -> Option<i64> {
    let pattern = re!(r"^([0-9]{4}-[0-9]{2}-)([0-9]{2})(T[0-9:.]+(?:[Zz]|[+-]([0-9]{2}):?([0-9]{2})))?$");
    let Some(found) = pattern.captures(value).ok()? else { return parse(value) };
    let part = |index: usize| found.get(index).map_or("", |part| part.as_str());
    let number = |index: usize| part(index).parse::<i64>().unwrap_or(0);
    let day = number(2);
    if !(1..=31).contains(&day) || number(4) > 23 || number(5) > 59 {
        return None;
    }
    parse(&format!("{}01{}", part(1), part(3))).map(|first| first + (day - 1) * 86_400_000)
}

pub fn parse_iso_seconds(value: &Value) -> Option<ISODate> {
    let pattern = re!(
        r"^[\t-\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}]*([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})[\t-\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}]*(?:Z|([+-])([0-9]{2})(?::?([0-9]{2}))?)"
    );
    let found = pattern.captures(value.as_str()?).ok()??;
    let number = |index: usize| found.get(index).and_then(|digits| digits.as_str().parse::<i64>().ok()).unwrap_or(0);
    let [year, month, day, hour, minute, second] = [1, 2, 3, 4, 5, 6].map(number);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let sign = if found.get(7).is_some_and(|sign| sign.as_str() == "-") { -1 } else { 1 };
    let offset_minutes = sign * (number(8) * 60 + number(9));
    let year = if year < 100 { year + 1900 } else { year };
    let first = Date::new(year as i16, month as i8, 1).ok()?;
    let seconds = (day - 1) * 86_400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    let utc = zoned(first.to_datetime(jiff::civil::Time::midnight()), &jiff::tz::TimeZone::UTC)? + seconds * 1000;
    (YEAR_ZERO..YEAR_TEN_THOUSAND).contains(&utc).then(|| to_iso(utc))
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}
