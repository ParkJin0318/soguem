#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Once;

use feature_calendar::{CalendarFeedKind, CalendarFeedService, CalendarFeeding, CalendarFetched, CalendarModule, CalendarOptions, CalendarPart, install};
use jskit::Result;
use jskit::rt::{Deferred, LocalFuture, boxed};
use serde::Serialize;
use serde_json::Value;
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices, Parts};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_content::{CalendarSchedule, WallClockInput, date_from};
use shared_protocol::IntegrationSettings;

pub const SEOUL: &str = "Asia/Seoul";

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn date(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    date_from(WallClockInput { year, month, day, hour, minute, second: 0 }, SEOUL)
}

pub fn event(lines: &[&str]) -> String {
    format!("BEGIN:VEVENT\r\n{}\r\nEND:VEVENT", lines.join("\r\n"))
}

pub fn feed(events: &[String]) -> String {
    let mut lines = vec!["BEGIN:VCALENDAR", "X-WR-TIMEZONE:Asia/Seoul"];
    lines.extend(events.iter().map(String::as_str));
    lines.push("END:VCALENDAR");
    lines.join("\r\n")
}

pub fn meeting(uid: &str) -> String {
    feed(&[event(&[&format!("UID:{uid}"), &format!("SUMMARY:{uid}"), "DTSTART;TZID=Asia/Seoul:20261002T140000", "DTEND;TZID=Asia/Seoul:20261002T150000"])])
}

pub type Answer = Deferred<Result<CalendarSchedule>>;

#[derive(Default)]
pub struct FakeFeed {
    pub asked: Cell<usize>,
    pub answers: RefCell<VecDeque<Answer>>,
}

impl FakeFeed {
    pub fn new(answers: &[&Answer]) -> Rc<Self> {
        Rc::new(FakeFeed { asked: Cell::new(0), answers: RefCell::new(answers.iter().map(|answer| (*answer).clone()).collect()) })
    }
}

impl CalendarFeeding for FakeFeed {
    fn schedule(&self) -> LocalFuture<Result<CalendarSchedule>> {
        self.asked.set(self.asked.get() + 1);
        boxed(self.answers.borrow_mut().pop_front().unwrap().wait())
    }
}

#[derive(Default)]
pub struct Site {
    pub asked: RefCell<Vec<String>>,
    pub answer: RefCell<Option<Result<CalendarFetched>>>,
    pub held: RefCell<Option<Deferred<()>>>,
}

impl Site {
    pub fn answering(body: &str) -> Rc<Self> {
        let site = Rc::new(Site::default());
        site.answer(200, body);
        site
    }

    pub fn answer(&self, status: u16, body: &str) {
        self.answer.replace(Some(Ok(CalendarFetched { data: body.as_bytes().to_vec(), status })));
    }

    pub fn service(self: &Rc<Self>, address: &str, kind: CalendarFeedKind) -> Option<Rc<CalendarFeedService>> {
        let site = self.clone();
        CalendarFeedService::create(
            address,
            kind,
            Some(Rc::new(move |url| {
                site.asked.borrow_mut().push(url);
                let (answer, held) = (site.answer.borrow().clone().unwrap(), site.held.borrow().clone());
                boxed(async move {
                    if let Some(held) = held {
                        held.wait().await;
                    }
                    answer
                })
            })),
        )
    }
}

pub struct Made {
    pub host: Rc<AppHost>,
    pub server: Rc<FakeServer>,
    pub module: Rc<CalendarModule>,
}

pub fn make(part: Option<CalendarPart>, now: i64, zone: &str) -> Made {
    let server = FakeServer::new();
    let init = AppHostInit {
        default_settings: Rc::new(|| IntegrationSettings { modules: vec!["calendar".to_owned()], ..IntegrationSettings::default() }),
        ..AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), move |_| {
            let parts = part.iter().fold(Parts::new(), |parts, part| parts.with(Rc::new(part.clone())));
            Ok(BaseServices { parts, ..BaseServices::default() })
        })
    };
    let host = AppHost::new(init).unwrap();
    let module = install(&host, CalendarOptions { now: Some(Rc::new(move || now)), time_zone: Some(zone.to_owned()) }).unwrap();
    host.r#use(module.clone()).unwrap();
    Made { host, server, module }
}

pub fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

pub fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    let items = value[key].as_array().unwrap();
    assert!(!items.is_empty(), "{key}");
    items
}

pub fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

#[track_caller]
pub fn same(actual: &(impl Serialize + ?Sized), expected: &Value, context: &dyn Display) {
    let (actual, expected) = (serde_json::to_string(actual).unwrap(), expected.to_string());
    assert!(actual == expected, "\n  러스트 {actual}\n  원본   {expected}\n---\n{context}");
}
