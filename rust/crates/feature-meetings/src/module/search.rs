use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use jskit::Result;
use jskit::rt::LocalFuture;
use server_data::{mark_parts, query_terms};
use shared_base::t;
use shared_protocol::{MeetingHeaderRow, MeetingItemRow, MeetingListRow, MeetingsListValue};

use crate::meeting::Meeting;
use crate::meeting_list::MeetingList;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingHit {
    pub id: String,
    pub snippet: String,
}

pub type MeetingRank = Rc<dyn Fn(&str, i64, Option<bool>) -> LocalFuture<Result<Option<Vec<MeetingHit>>>>>;

#[derive(Clone, Debug, PartialEq)]
pub struct RankedMeeting {
    pub meeting: Rc<Meeting>,
    pub snippet: Option<String>,
}

const SEARCH_LIMIT: i64 = 30;

pub async fn ranked_meetings(meetings: &[Rc<Meeting>], query: &str, limit: i64, rank: &MeetingRank, rerank: Option<bool>) -> Vec<RankedMeeting> {
    let substring = MeetingList::filter(meetings, query);
    let hits = rank(query, limit, Some(rerank.unwrap_or(true))).await.ok().flatten().unwrap_or_default();
    let by_id: HashMap<&str, &Rc<Meeting>> = meetings.iter().map(|meeting| (meeting.id.as_str(), meeting)).collect();
    let mut found: Vec<RankedMeeting> =
        hits.into_iter().filter_map(|hit| Some(RankedMeeting { meeting: (*by_id.get(hit.id.as_str())?).clone(), snippet: Some(hit.snippet) })).collect();
    let seen: HashSet<String> = found.iter().map(|ranked| ranked.meeting.id.clone()).collect();
    found.extend(substring.into_iter().filter(|meeting| !seen.contains(&meeting.id)).map(|meeting| RankedMeeting { meeting, snippet: None }));
    found
}

pub struct SearchOptions {
    pub rank: MeetingRank,
    pub rerank: bool,
    pub row: Rc<dyn Fn(&Rc<Meeting>) -> MeetingItemRow>,
}

pub async fn search_value(meetings: &[Rc<Meeting>], query: &str, options: SearchOptions) -> MeetingsListValue {
    let found = ranked_meetings(meetings, query, SEARCH_LIMIT, &options.rank, Some(options.rerank)).await;
    let terms = query_terms(query);
    let count = found.len() as i64;
    let mut rows = Vec::with_capacity(found.len() + 1);
    if count > 0 {
        rows.push(MeetingListRow::Header(MeetingHeaderRow {
            id: "header-search".to_owned(),
            title: t!("By relevance · {rowsCount, plural, one {# result} other {# results}}", rowsCount = count),
            is_first: true,
        }));
    }
    rows.extend(found.into_iter().map(|RankedMeeting { meeting, snippet }| {
        let text = snippet.or_else(|| MeetingList::match_snippet(&meeting, query));
        MeetingListRow::Meeting(MeetingItemRow { r#match: text.map(|text| mark_parts(&text, &terms)), ..(options.row)(&meeting) })
    }));
    MeetingsListValue { rows, count }
}
