use std::rc::Rc;

use jskit::re;
use jskit::time::{from_local, here, now_ms};
use server_data::retrieval::search::snippet;
use shared_base::{characters, from_iso, t, trim_whitespaces};
use unicode_normalization::UnicodeNormalization;

use crate::meeting::Meeting;

const DAY_MS: i64 = 86_400_000;
const SNIPPET_WIDTH: usize = 120;

#[derive(Clone, Debug, PartialEq)]
pub struct MeetingSection {
    pub title: String,
    pub meetings: Vec<Rc<Meeting>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MeetingRow {
    Header { title: String },
    Meeting { meeting: Rc<Meeting> },
}

pub struct MeetingList;

impl MeetingList {
    pub fn filter(meetings: &[Rc<Meeting>], query: &str) -> Vec<Rc<Meeting>> {
        let trimmed = trim_whitespaces(query);
        if trimmed.is_empty() {
            return meetings.to_vec();
        }
        let needle = folded(trimmed);
        let holds = |meeting: &Meeting| [&meeting.title, &meeting.summary, &meeting.transcript].into_iter().any(|field| folded(field).contains(&needle));
        meetings.iter().filter(|meeting| holds(meeting)).cloned().collect()
    }

    pub fn match_snippet(meeting: &Meeting, query: &str) -> Option<String> {
        let trimmed = trim_whitespaces(query);
        let needle = folded(trimmed);
        if needle.is_empty() {
            return None;
        }
        let text = [&meeting.summary, &meeting.transcript].into_iter().find(|field| folded(field).contains(&needle))?;
        Some(snippet(text, trimmed, Some(SNIPPET_WIDTH)))
    }

    pub fn sections(meetings: &[Rc<Meeting>], now: Option<i64>) -> Vec<MeetingSection> {
        let now = now.unwrap_or_else(now_ms);
        let mut buckets: Vec<MeetingSection> = Vec::new();
        for meeting in meetings {
            let title = bucket_title(from_iso(&meeting.scheduled_at).unwrap_or(0), now);
            match buckets.last_mut() {
                Some(last) if last.title == title => last.meetings.push(meeting.clone()),
                _ => buckets.push(MeetingSection { title, meetings: vec![meeting.clone()] }),
            }
        }
        buckets
    }

    pub fn rows(meetings: &[Rc<Meeting>], now: Option<i64>) -> Vec<MeetingRow> {
        Self::sections(meetings, now)
            .into_iter()
            .flat_map(|section| {
                let header = MeetingRow::Header { title: section.title };
                std::iter::once(header).chain(section.meetings.into_iter().map(|meeting| MeetingRow::Meeting { meeting }))
            })
            .collect()
    }

    pub fn row_id(row: &MeetingRow) -> String {
        match row {
            MeetingRow::Header { title } => format!("header-{title}"),
            MeetingRow::Meeting { meeting } => meeting.id.clone(),
        }
    }
}

fn folded(text: &str) -> String {
    let decomposed: String = text.nfd().collect();
    re!(r"\p{M}").replace_all(&decomposed, "").to_lowercase()
}

fn bucket_title(date: i64, now: i64) -> String {
    if same_day(date, now) {
        t!("Today")
    } else if same_day(date, adding_days(now, -1)) {
        t!("Yesterday")
    } else if whole_days(date, now) < 7 {
        t!("This week")
    } else {
        t!("Earlier")
    }
}

fn same_day(left: i64, right: i64) -> bool {
    here(left).date() == here(right).date()
}

fn adding_days(date: i64, days: i64) -> i64 {
    let at = here(date);
    let whole = from_local(at.year().into(), at.month().into(), i64::from(at.day()) + days, at.hour().into(), at.minute().into(), at.second().into());
    whole.map_or(date, |moved| moved + date.rem_euclid(1000))
}

fn whole_days(from: i64, to: i64) -> i64 {
    if to < from {
        return -whole_days(to, from);
    }
    let mut days = ((to - from).div_euclid(DAY_MS) - 1).max(0);
    while adding_days(from, days + 1) <= to {
        days += 1;
    }
    days
}

pub fn summary_preview(meeting: &Meeting) -> Option<String> {
    meeting.summary.split('\n').map(trim_whitespaces).filter(|line| !line.starts_with('#')).find_map(|line| {
        let mut rest = line;
        while let Some(marker) = characters(rest).first().filter(|first| ["-", "*", ">"].contains(first)) {
            rest = trim_whitespaces(&rest[marker.len()..]);
        }
        (!rest.is_empty()).then(|| rest.to_owned())
    })
}
