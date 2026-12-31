use indexmap::IndexMap;
use shared_base::{new_id, swift_split, trim_whitespaces};

use super::recurrence_rule::{RecurrenceRule, parse_recurrence_rule};
use super::zoned_calendar::{TimeZoneID, UTC, WallClockInput, date_from, is_valid_time_zone};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ICSDate {
    pub date: i64,
    pub is_date_only: bool,
    pub time_zone: TimeZoneID,
}

jskit::string_enum! {
    pub enum ICSEventStatus { Confirmed = "confirmed", Tentative = "tentative", Cancelled = "cancelled" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ICSEvent {
    pub uid: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub start: ICSDate,
    pub end: Option<ICSDate>,
    pub rrule: Option<RecurrenceRule>,
    pub exdates: Vec<ICSDate>,
    pub recurrence_id: Option<ICSDate>,
    pub status: ICSEventStatus,
    pub is_private_class: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ICSProperty {
    pub name: String,
    pub params: IndexMap<String, String>,
    pub value: String,
}

pub fn parse_ics(text: &str, viewer_time_zone: &str) -> Vec<ICSEvent> {
    let props: Vec<ICSProperty> = unfold(text).iter().filter_map(|line| property(line)).collect();
    let feed_zone = props.iter().find(|prop| prop.name == "X-WR-TIMEZONE" && is_valid_time_zone(&prop.value)).map_or(viewer_time_zone, |prop| &prop.value);

    let mut events = Vec::new();
    let mut block: Option<usize> = None;
    for (index, prop) in props.iter().enumerate() {
        match (prop.name.as_str(), prop.value.as_str()) {
            ("BEGIN", "VEVENT") => block = Some(index + 1),
            ("END", "VEVENT") => {
                if let Some(first) = block.take() {
                    events.extend(event(&props[first..index], feed_zone, viewer_time_zone));
                }
            }
            _ => {}
        }
    }
    events
}

fn is_newline(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(is_newline).filter(|raw| !raw.is_empty()) {
        match (raw.strip_prefix([' ', '\t']), out.last_mut()) {
            (Some(rest), Some(line)) => line.push_str(rest),
            _ => out.push(raw.to_owned()),
        }
    }
    out
}

fn property(line: &str) -> Option<ICSProperty> {
    let mut in_quotes = false;
    let colon = line.bytes().position(|byte| {
        if byte == b'"' {
            in_quotes = !in_quotes;
        }
        byte == b':' && !in_quotes
    })?;
    let mut head = line[..colon].split(';');
    let name = head.next().filter(|name| !name.is_empty())?;
    let mut params = IndexMap::new();
    for part in head {
        if let [key, value] = swift_split(part, '=', Some(1))[..] {
            params.insert(key.to_uppercase(), value.trim_matches('"').to_owned());
        }
    }
    Some(ICSProperty { name: name.to_uppercase(), params, value: line[colon + 1..].to_owned() })
}

fn event(props: &[ICSProperty], zone: &str, viewer: &str) -> Option<ICSEvent> {
    let first = |name: &str| props.iter().find(|prop| prop.name == name);
    let text = |name: &str| first(name).map(|prop| unescape(&prop.value)).unwrap_or_default();
    let upper = |name: &str| first(name).map(|prop| prop.value.to_uppercase()).unwrap_or_default();
    let dated = |name: &str| first(name).and_then(|prop| ics_date(prop, zone, viewer));
    let start = dated("DTSTART")?;
    Some(ICSEvent {
        uid: first("UID").map_or_else(new_id, |prop| prop.value.clone()),
        summary: text("SUMMARY"),
        location: text("LOCATION"),
        description: text("DESCRIPTION"),
        start,
        end: dated("DTEND"),
        rrule: first("RRULE").and_then(|prop| parse_recurrence_rule(&prop.value)),
        exdates: props
            .iter()
            .filter(|prop| prop.name == "EXDATE")
            .flat_map(|prop| swift_split(&prop.value, ',', None).into_iter().map(move |value| ICSProperty { value: value.to_owned(), ..prop.clone() }))
            .filter_map(|prop| ics_date(&prop, zone, viewer))
            .collect(),
        recurrence_id: dated("RECURRENCE-ID"),
        status: match upper("STATUS").as_str() {
            "TENTATIVE" => ICSEventStatus::Tentative,
            "CANCELLED" => ICSEventStatus::Cancelled,
            _ => ICSEventStatus::Confirmed,
        },
        is_private_class: matches!(upper("CLASS").as_str(), "PRIVATE" | "CONFIDENTIAL"),
    })
}

pub fn ics_date(prop: &ICSProperty, default_zone: &str, date_only_zone: &str) -> Option<ICSDate> {
    let value = trim_whitespaces(&prop.value);
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    let is_date_only = prop.params.get("VALUE").is_some_and(|kind| kind.to_uppercase() == "DATE") || !value.contains('T');
    let zone = if is_date_only {
        date_only_zone
    } else if value.ends_with('Z') {
        UTC
    } else {
        prop.params.get("TZID").map(String::as_str).filter(|zone| is_valid_time_zone(zone)).unwrap_or(default_zone)
    };
    if digits.len() < if is_date_only { 8 } else { 14 } {
        return None;
    }
    let int = |from: usize, length: usize| digits[from..from + length].parse::<i64>().unwrap_or(0);
    let day = WallClockInput { year: int(0, 4), month: int(4, 2), day: int(6, 2), ..WallClockInput::default() };
    let at = if is_date_only { day } else { WallClockInput { hour: int(8, 2), minute: int(10, 2), second: int(12, 2), ..day } };
    Some(ICSDate { date: date_from(at, zone), is_date_only, time_zone: zone.to_owned() })
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match if ch == '\\' { chars.next() } else { Some(ch) } {
            Some('n' | 'N') if ch == '\\' => out.push('\n'),
            Some(ch) => out.push(ch),
            None => {}
        }
    }
    out
}
