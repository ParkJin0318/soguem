mod support;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use feature_calendar::{CALENDAR_MODULE, CALENDAR_PACK, CalendarFeedKind, CalendarPart};
use indexmap::IndexMap;
use jskit::rt::{self, Deferred};
use jskit::time;
use serde_json::json;
use server_host::{AppModule, BaseServices, CalendarSeam, Parts};
use server_session::{SESSION_ENGINE, SessionExtension, SessionExtensionContext, SessionExtensionHost};
use shared_protocol::{CalendarDayTone, CalendarState, CalendarValue, CalendarWeekArgs, LoadArgs, OVERVIEW_TOPICS, intents};
use soguem_tools::{APP_OPERATIONS, AppCalendarEvents, AppCalendarState};
use support::{Made, SEOUL, Site, date, event, feed, korean, make, meeting};

fn now() -> i64 {
    date(2026, 10, 2, 9, 0)
}

fn part(events: &Rc<Site>, holidays: Option<&Rc<Site>>) -> CalendarPart {
    CalendarPart {
        calendar_feed: events.service("https://x/events.ics", CalendarFeedKind::Events),
        holiday_feed: holidays.and_then(|site| site.service("https://x/holidays.ics", CalendarFeedKind::Holidays)),
    }
}

impl Made {
    fn published(&self) -> CalendarValue {
        self.server.last_as(OVERVIEW_TOPICS.calendar).unwrap()
    }

    async fn settled(&self) {
        for _ in 0..200 {
            if !matches!(self.published().state, CalendarState::Idle | CalendarState::Loading) {
                return;
            }
            rt::tick().await;
        }
        panic!("{:?}", self.published());
    }

    async fn events(&self, args: serde_json::Value) -> AppCalendarEvents {
        serde_json::from_value(self.host.call_cli(APP_OPERATIONS.calendar_events, Some(args), None).await.unwrap()).unwrap()
    }
}

#[test]
fn 조립되면_피드를_불러_토픽에_싣고_주간_화면이_일정과_휴일을_낸다() {
    rt::run(async {
        korean();
        let off = event(&["UID:h", "SUMMARY:개천절", "DTSTART;VALUE=DATE:20261003", "DTEND;VALUE=DATE:20261004", "DESCRIPTION:공휴일"]);
        let (events, holidays) = (Site::answering(&meeting("회의")), Site::answering(&feed(&[off])));
        let made = make(Some(part(&events, Some(&holidays))), now(), SEOUL);
        made.host.bootstrap().wait().await;
        made.settled().await;
        assert_eq!(made.published(), CalendarValue { state: CalendarState::Loaded, message: None, has_schedule: true, revision: 1 });

        let week = made.server.ask::<intents::OverviewCalendarWeek>(&CalendarWeekArgs { anchor: time::iso(now()) }).await.unwrap();
        assert_eq!(week.range_label, "2026.9.27 – 10.3");
        assert_eq!((week.previous_anchor, week.next_anchor), (time::iso(date(2026, 9, 25, 9, 0)), time::iso(date(2026, 10, 9, 9, 0))));
        assert_eq!(week.days.iter().map(|day| day.occurrences.len()).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(week.days[5].occurrences[0].time_label, "14:00~15:00");
        assert!(week.days[5].is_today);
        assert_eq!(week.days[6].holiday_name.as_deref(), Some("개천절"));
        assert_eq!([week.days[0].tone, week.days[5].tone, week.days[6].tone], [CalendarDayTone::Red, CalendarDayTone::Default, CalendarDayTone::Red]);
        assert_eq!(made.module.calendar_schedule().unwrap().masters[0].uid, "회의");
    });
}

#[test]
fn 피드_주소가_없으면_안내할_상태만_낸다() {
    rt::run(async {
        for part in [None, Some(CalendarPart::default())] {
            let made = make(part, now(), SEOUL);
            made.host.bootstrap().wait().await;
            assert_eq!(made.published(), CalendarValue { state: CalendarState::Unconfigured, message: None, has_schedule: false, revision: 0 });
            let listed = made.events(json!({})).await;
            assert_eq!((listed.state, listed.events.len()), (AppCalendarState::Unconfigured, 0));
        }
    });
}

#[test]
fn 새로고침은_force_일_때만_십_분_안에_다시_받는다() {
    rt::run(async {
        let site = Site::answering(&meeting("a"));
        let made = make(Some(part(&site, None)), time::now_ms(), SEOUL);
        made.host.bootstrap().wait().await;
        made.settled().await;
        let load = async |force| {
            made.server.ask::<intents::OverviewCalendarLoad>(&LoadArgs { force }).await.unwrap();
            made.settled().await;
            site.asked.borrow().len()
        };
        assert_eq!(load(None).await, 1);
        assert_eq!(load(Some(false)).await, 1);
        assert_eq!(load(Some(true)).await, 2);
        made.server.call("overview.calendar.load", None).await.unwrap();
        assert_eq!(site.asked.borrow().len(), 2);
    });
}

#[test]
fn 다시_조립하면_이미_불러온_일정도_새로_받는다() {
    rt::run(async {
        let site = Site::answering(&meeting("a"));
        let made = make(Some(part(&site, None)), time::now_ms(), SEOUL);
        made.host.bootstrap().wait().await;
        made.settled().await;
        site.answer(200, &meeting("b"));
        made.host.reassemble().await.unwrap();
        made.settled().await;
        assert_eq!(site.asked.borrow().len(), 2);
        assert_eq!(made.module.calendar_schedule().unwrap().masters[0].uid, "b");
    });
}

#[test]
fn cli_는_불러오기를_기다렸다가_그날_일정을_낸다() {
    rt::run(async {
        let site = Site::answering(&meeting("회의"));
        let held = Deferred::new();
        site.held.replace(Some(held.clone()));
        let made = make(Some(part(&site, None)), now(), SEOUL);
        made.host.bootstrap().wait().await;
        let release = async {
            rt::sleep(20).await;
            held.resolve(());
        };
        let (listed, ()) = futures::join!(made.events(json!({})), release);
        assert_eq!(site.asked.borrow().len(), 1);
        assert_eq!((listed.state, listed.time_zone.as_str()), (AppCalendarState::Ready, SEOUL));
        assert_eq!((listed.from.as_str(), listed.to.as_str()), ("2026-10-01T15:00:00Z", "2026-10-02T15:00:00Z"));
        assert_eq!(listed.events.iter().map(|event| (event.title.as_str(), event.date.as_str())).collect::<Vec<_>>(), [("회의", "2026-10-02")]);
        assert_eq!(made.events(json!({ "from": "2026-10-03" })).await.events, []);
    });
}

#[test]
fn 실패해도_앞서_받은_일정은_메시지와_함께_낸다() {
    rt::run(async {
        korean();
        let site = Site::answering(&meeting("회의"));
        let made = make(Some(part(&site, None)), now(), SEOUL);
        made.host.bootstrap().wait().await;
        made.settled().await;
        site.answer(503, "");
        made.module.load_calendar(true);
        made.settled().await;
        let message = "일정을 불러오지 못했습니다. (HTTP 503)";
        assert_eq!(made.published(), CalendarValue { state: CalendarState::Failed, message: Some(message.to_owned()), has_schedule: true, revision: 1 });
        let listed = made.events(json!({})).await;
        assert_eq!((listed.state, listed.message.as_deref(), listed.events.len()), (AppCalendarState::Ready, Some(message), 1));
    });
}

#[derive(Default)]
struct FakeEngine(RefCell<IndexMap<String, Rc<dyn SessionExtension>>>);

impl SessionExtensionHost for FakeEngine {
    fn extend(&self, extension: Rc<dyn SessionExtension>) {
        self.0.borrow_mut().insert(extension.name().to_owned(), extension);
    }

    fn unextend(&self, name: &str) {
        self.0.borrow_mut().shift_remove(name);
    }
}

impl AppModule for FakeEngine {
    fn name(&self) -> &str {
        SESSION_ENGINE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn SessionExtensionHost>(self)
    }
}

impl FakeEngine {
    fn packs(&self) -> Vec<(String, Vec<String>)> {
        let of = |extension: &Rc<dyn SessionExtension>| extension.contribute(&SessionExtensionContext::default()).plugin_dirs;
        self.0.borrow().iter().map(|(name, extension)| (name.clone(), of(extension))).collect()
    }
}

#[test]
fn 조립할_때_세션_엔진에_팩을_붙이고_끝날_때_뗀다() {
    rt::run(async {
        let root = tempfile::tempdir().unwrap();
        let packs_root = root.path().to_str().unwrap().to_owned();
        let folder = root.path().join(CALENDAR_PACK);
        let attached = [(CALENDAR_MODULE.to_owned(), vec![folder.to_str().unwrap().to_owned()])];
        let (made, engine) = (make(None, now(), SEOUL), Rc::new(FakeEngine::default()));
        made.host.r#use(engine.clone()).unwrap();
        let assemble = || made.module.clone().assembled(Rc::new(BaseServices { packs_root: packs_root.clone(), ..BaseServices::default() }));

        fs::create_dir(&folder).unwrap();
        assemble().await.unwrap();
        assert_eq!(engine.packs(), attached);
        fs::remove_dir(&folder).unwrap();
        assemble().await.unwrap();
        assert_eq!(engine.packs(), []);
        fs::create_dir(&folder).unwrap();
        assemble().await.unwrap();
        assert_eq!(engine.packs(), attached);
        made.module.clone().shutdown().await.unwrap();
        assert_eq!(engine.packs(), []);
    });
}
