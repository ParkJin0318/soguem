use std::fmt;
use std::rc::Rc;

use httpkit::{FetchRequest, WebClient};
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, text};
use server_data::extra_ca;
use shared_content::{CalendarSchedule, current_time_zone, holiday_schedule, schedule_from_ics};
use url::Url;

use crate::calendar_store::CalendarFeeding;

const WEBCAL: &str = "webcal://";
const FEED_MARK: &str = "BEGIN:VCALENDAR";
const FETCH_TIMEOUT_MS: u64 = 30_000;
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}',
    '\u{8d}', '\u{17d}', '\u{8f}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2dc}', '\u{2122}',
    '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarFeedError {
    Http { status: u16 },
    BadFeed,
}

impl fmt::Display for CalendarFeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalendarFeedError::Http { status } => write!(f, "http({status})"),
            CalendarFeedError::BadFeed => f.write_str("badFeed"),
        }
    }
}

impl std::error::Error for CalendarFeedError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CalendarFeedKind {
    #[default]
    Events,
    Holidays,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarFetched {
    pub data: Vec<u8>,
    pub status: u16,
}

pub type CalendarFetch = Rc<dyn Fn(String) -> LocalFuture<Result<CalendarFetched>>>;

pub struct CalendarFeedService {
    url: String,
    kind: CalendarFeedKind,
    fetch: CalendarFetch,
}

impl CalendarFeedService {
    pub fn create(address: &str, kind: CalendarFeedKind, fetch: Option<CalendarFetch>) -> Option<Rc<Self>> {
        let trimmed = text::trim(address);
        let url = match trimmed.get(..WEBCAL.len()) {
            Some(scheme) if scheme.eq_ignore_ascii_case(WEBCAL) => format!("https://{}", &trimmed[WEBCAL.len()..]),
            _ => trimmed.to_owned(),
        };
        let parsed = Url::parse(&url).ok()?;
        matches!(parsed.scheme(), "http" | "https").then(|| Rc::new(CalendarFeedService { url, kind, fetch: fetch.unwrap_or_else(default_fetch) }))
    }
}

impl CalendarFeeding for CalendarFeedService {
    fn schedule(&self) -> LocalFuture<Result<CalendarSchedule>> {
        let (kind, fetched) = (self.kind, (self.fetch)(self.url.clone()));
        boxed(async move {
            let CalendarFetched { data, status } = fetched.await?;
            if !(200..300).contains(&status) {
                return Err(CalendarFeedError::Http { status }.into());
            }
            let text = decode(&data);
            if !text.contains(FEED_MARK) {
                return Err(CalendarFeedError::BadFeed.into());
            }
            let read = match kind {
                CalendarFeedKind::Events => schedule_from_ics,
                CalendarFeedKind::Holidays => holiday_schedule,
            };
            Ok(read(&text, &current_time_zone()))
        })
    }
}

fn decode(data: &[u8]) -> String {
    match str::from_utf8(data) {
        Ok(text) => text.strip_prefix('\u{feff}').unwrap_or(text).to_owned(),
        Err(_) => data.iter().map(|&byte| if let 0x80..=0x9f = byte { WINDOWS_1252[usize::from(byte - 0x80)] } else { char::from(byte) }).collect(),
    }
}

fn default_fetch() -> CalendarFetch {
    Rc::new(|url| {
        boxed(async move {
            let extra_roots = extra_ca().into_iter().map(String::into_bytes).collect();
            let fetch = WebClient { extra_roots, ..WebClient::new() }.build()?;
            let response = fetch(FetchRequest::get(url).timeout(FETCH_TIMEOUT_MS)).await?;
            Ok(CalendarFetched { status: response.status, data: response.bytes().await? })
        })
    })
}
