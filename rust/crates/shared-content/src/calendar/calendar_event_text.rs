use std::fmt::Write;

use indexmap::IndexSet;
use jskit::re;
use serde::{Deserialize, Serialize};
use shared_base::{month_name, pad2, t, trim_whitespaces};
use url::Url;

use super::calendar_schedule::{CalendarOccurrence, weekday_name, weekday_short_name};
use super::ics_parser::{ICSDate, ICSEvent};
use super::recurrence_rule::{RecurrenceFrequency, RecurrenceRule};
use super::zoned_calendar::{CalendarUnit, add_days, is_same_day, start_of_day, units_between, wall_clock};

const MEETING_LINK_PREFIX: &str = "Meeting link:";
const BOILERPLATE_PREFIXES: &[&str] = &["Video meeting link is included", MEETING_LINK_PREFIX, "If the link is invalid"];
const MEETING_HOSTS: &[&str] = &["meet.google.com", "zoom.us", "teams.microsoft.com", "teams.live.com", "webex.com"];

struct LinkMatch {
    start: usize,
    end: usize,
    url: String,
}

fn http_links(text: &str) -> Vec<LinkMatch> {
    re!(r#"[hH][tT][tT][pP][sS]?://[^\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}<>"]+"#)
        .find_iter(text)
        .map_while(Result::ok)
        .map(|found| {
            let link = trimmed_link(found.as_str());
            LinkMatch { start: found.start(), end: found.start() + link.len(), url: ascii_link(link) }
        })
        .collect()
}

fn trimmed_link(mut link: &str) -> &str {
    loop {
        let trimmed = link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"', '」', '』', '》', '〉']);
        let count = |bracket: char| trimmed.matches(bracket).count();
        let unopened = [('(', ')'), ('[', ']'), ('{', '}')].into_iter().find(|(opener, closer)| trimmed.ends_with(*closer) && count(*opener) < count(*closer));
        let next = if unopened.is_some() { &trimmed[..trimmed.len() - 1] } else { trimmed };
        if next == link {
            return link;
        }
        link = next;
    }
}

fn ascii_link(link: &str) -> String {
    let mut out = String::with_capacity(link.len());
    for byte in link.bytes() {
        if byte.is_ascii() {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn is_meeting_link(link: &str) -> bool {
    let Ok(url) = Url::parse(link) else { return false };
    let host = url.host_str().unwrap_or_default().to_lowercase();
    MEETING_HOSTS.iter().any(|known| host.strip_suffix(known).is_some_and(|before| before.is_empty() || before.ends_with('.')))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingSplit {
    pub meeting_url: Option<String>,
    pub notes: String,
}

pub fn split_meeting(description: &str) -> MeetingSplit {
    let mut meeting = None;
    let mut kept = Vec::new();
    for line in description.split('\n') {
        let trimmed = trim_whitespaces(line);
        if !BOILERPLATE_PREFIXES.iter().any(|prefix| trimmed.starts_with(prefix)) {
            kept.push(line);
        } else if let (Some(rest), None) = (trimmed.strip_prefix(MEETING_LINK_PREFIX), &meeting) {
            meeting = http_links(rest).into_iter().next().map(|link| link.url);
        }
    }
    let kept = kept.join("\n");
    let notes = jskit::text::trim(&kept);
    let meeting_url = meeting.or_else(|| http_links(notes).into_iter().map(|link| link.url).find(|url| is_meeting_link(url)));
    MeetingSplit { meeting_url, notes: notes.to_owned() }
}

pub fn is_private(event: &ICSEvent) -> bool {
    event.is_private_class || (event.summary == "Busy" && event.location.is_empty() && event.description.is_empty())
}

pub fn recurrence_summary(rule: &RecurrenceRule, start: &ICSDate) -> String {
    let local = wall_clock(start.date, &start.time_zone);
    let n = rule.interval;
    match rule.frequency {
        RecurrenceFrequency::Daily => {
            if n == 1 {
                t!("Daily")
            } else {
                t!("Every {n} days", n = n)
            }
        }
        RecurrenceFrequency::Weekly => {
            let every = match n {
                1 => t!("Weekly"),
                2 => t!("Every other week"),
                _ => t!("Every {n} weeks", n = n),
            };
            let days: IndexSet<i64> = if rule.by_day.is_empty() { [local.weekday].into() } else { rule.by_day.iter().map(|day| day.weekday).collect() };
            let mut ordered: Vec<i64> = days.into_iter().collect();
            ordered.sort_by_key(|day| (day + 5) % 7);
            if ordered == [2, 3, 4, 5, 6] {
                return t!("{every} on weekdays", every = every);
            }
            let names = |name: fn(i64) -> String| ordered.iter().map(|day| name(*day)).collect::<Vec<_>>().join(", ");
            t!("{every} on {days}", every = every, days = names(weekday_name), shortDays = names(weekday_short_name))
        }
        RecurrenceFrequency::Monthly => {
            let every = if n == 1 { t!("Monthly") } else { t!("Every {n} months", n = n) };
            if !rule.by_day.is_empty() {
                let parts: Vec<String> = rule.by_day.iter().map(|day| ordinal_weekday(day.ordinal, weekday_name(day.weekday))).collect();
                return t!("{every} on {parts}", every = every, parts = parts.join(", "));
            }
            let days: &[i64] = if rule.by_month_day.is_empty() { &[local.day] } else { &rule.by_month_day };
            let named: Vec<String> = days.iter().map(|day| ordinal_day(*day)).collect();
            t!("{every} on {named}", every = every, named = named.join(", "))
        }
        RecurrenceFrequency::Yearly => {
            let every = if n == 1 { t!("Yearly") } else { t!("Every {n} years", n = n) };
            t!("{every} on {monthName} {day}", every = every, monthName = month_name(local.month), month = local.month, day = local.day)
        }
    }
}

fn ordinal_weekday(ordinal: Option<i64>, weekday: String) -> String {
    match ordinal {
        None => t!("every {weekday}", weekday = weekday),
        Some(-1) => t!("the last {weekday}", weekday = weekday),
        Some(ordinal) if ordinal < 0 => {
            t!("the {n, selectordinal, one {#st} two {#nd} few {#rd} other {#th}} to last {weekday}", n = ordinal.saturating_neg(), weekday = weekday)
        }
        Some(ordinal) => t!(
            "the {n, selectordinal, =1 {first} =2 {second} =3 {third} =4 {fourth} =5 {fifth} one {#st} two {#nd} few {#rd} other {#th}} {weekday}",
            n = ordinal,
            weekday = weekday
        ),
    }
}

fn ordinal_day(day: i64) -> String {
    match day {
        -1 => t!("the last day"),
        day if day < 0 => {
            t!("the {n, selectordinal, one {#st} two {#nd} few {#rd} other {#th}} to last day", n = day.saturating_neg())
        }
        day => t!("the {day, selectordinal, one {#st} two {#nd} few {#rd} other {#th}}", day = day),
    }
}

pub fn detail_time_label(occurrence: &CalendarOccurrence, time_zone: &str) -> String {
    let CalendarOccurrence { start, end, .. } = *occurrence;
    let day = |date: i64| {
        let at = wall_clock(date, time_zone);
        t!(
            "{weekday}, {monthName} {day}, {year}",
            weekday = weekday_short_name(at.weekday),
            monthName = month_name(at.month),
            month = at.month,
            day = at.day,
            year = at.year
        )
    };
    let clock = |date: i64| {
        let at = wall_clock(date, time_zone);
        let hour = if at.hour % 12 == 0 { 12 } else { at.hour % 12 };
        if at.hour < 12 {
            t!("{hour}:{minute} AM", hour = hour, paddedHour = pad2(hour), minute = pad2(at.minute))
        } else {
            t!("{hour}:{minute} PM", hour = hour, paddedHour = pad2(hour), minute = pad2(at.minute))
        }
    };
    if occurrence.is_all_day {
        let days = units_between(CalendarUnit::Day, start, end, time_zone);
        if days <= 1 {
            return day(start);
        }
        return t!(
            "{start} - {lastDay} ({days, plural, one {# day} other {# days}})",
            start = day(start),
            lastDay = day(add_days(end, -1, time_zone)),
            days = days
        );
    }
    if end <= start {
        return format!("{} {}", day(start), clock(start));
    }
    let same_day = is_same_day(start, end, time_zone) || (end == start_of_day(end, time_zone) && is_same_day(start, end - 1000, time_zone));
    let tail = if same_day { clock(end) } else { format!("{} {}", day(end), clock(end)) };
    let minutes = (end - start) / 60_000;
    let length = match (minutes / 60, minutes % 60) {
        (0, m) => t!("{m} min", m = m),
        (h, 0) => t!("{h} hr", h = h),
        (h, m) => t!("{h} hr {m} min", h = h, m = m),
    };
    format!("{} {} - {tail} ({length})", day(start), clock(start))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteRun {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

pub fn linked_notes(occurrence: &CalendarOccurrence) -> Vec<NoteRun> {
    let notes = occurrence.notes.as_str();
    let mut runs = Vec::new();
    let mut cursor = 0;
    let plain = |from: usize, to: usize| (from < to).then(|| NoteRun { text: notes[from..to].to_owned(), link: None });
    for found in http_links(notes) {
        runs.extend(plain(cursor, found.start));
        runs.push(NoteRun { text: notes[found.start..found.end].to_owned(), link: Some(found.url) });
        cursor = found.end;
    }
    runs.extend(plain(cursor, notes.len()));
    runs
}
