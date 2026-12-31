mod support;

use std::cell::RefCell;
use std::rc::Rc;

use feature_calendar::{CalendarFeedError, CalendarFeedKind, CalendarFeedService, CalendarFeeding, CalendarState, CalendarStore, STALE_INTERVAL_MS};
use httpkit::FetchError;
use jskit::rt::{self, Deferred, DomError};
use jskit::{Error, time};
use shared_content::{CalendarSchedule, schedule_from_ics};
use support::{Answer, FakeFeed, SEOUL, Site, event, feed, korean, meeting};

fn schedule(uid: &str) -> CalendarSchedule {
    schedule_from_ics(&meeting(uid), SEOUL)
}

fn answered(uid: &str) -> Answer {
    Deferred::resolved(Ok(schedule(uid)))
}

fn refused(error: impl Into<Error>) -> Answer {
    Deferred::resolved(Err(error.into()))
}

fn shown(store: &CalendarStore) -> Option<String> {
    Some(store.last_schedule()?.masters[0].uid.clone())
}

fn failed(message: &str) -> CalendarState {
    CalendarState::Failed { message: message.to_owned() }
}

fn store() -> (Rc<CalendarStore>, Rc<RefCell<Vec<CalendarState>>>) {
    korean();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let made: Rc<RefCell<Option<Rc<CalendarStore>>>> = Rc::default();
    let (own, log) = (made.clone(), seen.clone());
    let store = CalendarStore::new(move || {
        if let Some(store) = own.borrow().as_ref() {
            log.borrow_mut().push(store.state());
        }
    });
    made.replace(Some(store.clone()));
    (store, seen)
}

#[test]
fn feed_service() {
    rt::run(async {
        let site = Site::answering(&feed(&[event(&["UID:a", "SUMMARY:a", "DTSTART:20261002T000000Z"])]));
        let ok = site.service(" webcal://example.com/a.ics ", CalendarFeedKind::Events).unwrap();
        assert_eq!(ok.schedule().await.unwrap().masters.len(), 1);
        assert_eq!(*site.asked.borrow(), ["https://example.com/a.ics"]);

        let failure = async |status, body: &str| {
            site.answer(status, body);
            let service = site.service("https://x/a.ics", CalendarFeedKind::Events).unwrap();
            *service.schedule().await.unwrap_err().downcast_ref::<CalendarFeedError>().unwrap()
        };
        assert_eq!(failure(403, "").await, CalendarFeedError::Http { status: 403 });
        assert_eq!(failure(200, "<html>login</html>").await, CalendarFeedError::BadFeed);

        assert!(CalendarFeedService::create("  ", CalendarFeedKind::Events, None).is_none());
        assert!(CalendarFeedService::create("file:///etc/hosts", CalendarFeedKind::Events, None).is_none());
    });
}

#[test]
fn 불러오면_상태가_차례로_바뀌고_일정과_휴일이_실린다() {
    rt::run(async {
        let (store, seen) = store();
        assert!(!store.has_loaded());
        let (events, holidays) = (FakeFeed::new(&[&answered("a")]), FakeFeed::new(&[&answered("h")]));
        let loading = store.load(Some(events), Some(holidays), false, time::now_ms());
        assert_eq!(store.state(), CalendarState::Loading);
        loading.wait().await;
        assert_eq!(*seen.borrow(), [CalendarState::Loading, CalendarState::Loaded]);
        assert_eq!((shown(&store).as_deref(), store.revision(), store.has_loaded()), (Some("a"), 1, true));
        assert_eq!(store.holidays().unwrap().masters[0].uid, "h");
    });
}

#[test]
fn 주소가_없으면_unconfigured_이고_있던_일정을_비우며_판을_올린다() {
    rt::run(async {
        let (store, _) = store();
        store.load(None, None, false, 0).wait().await;
        assert_eq!((store.state(), store.revision()), (CalendarState::Unconfigured, 0));
        store.load(Some(FakeFeed::new(&[&answered("a")])), None, false, time::now_ms()).wait().await;
        store.load(None, None, false, 0).wait().await;
        assert_eq!((store.state(), store.revision(), shown(&store)), (CalendarState::Unconfigured, 2, None));
    });
}

#[test]
fn 불러오는_중에_주소가_없어지면_늦게_온_답을_버린다() {
    rt::run(async {
        let (store, _) = store();
        let slow = Deferred::new();
        let loading = store.load(Some(FakeFeed::new(&[&slow])), None, false, time::now_ms());
        store.load(None, None, false, 0);
        slow.resolve(Ok(schedule("a")));
        loading.wait().await;
        assert_eq!((store.state(), shown(&store)), (CalendarState::Unconfigured, None));
    });
}

#[test]
fn 불러오는_중의_요청은_합류하고_force_는_새로_시작해_앞_답을_버린다() {
    rt::run(async {
        let (store, seen) = store();
        let (slow, quick) = (Deferred::new(), Deferred::new());
        let events = FakeFeed::new(&[&slow, &quick]);
        let load = |force| store.load(Some(events.clone()), None, force, time::now_ms());
        let first = load(false);
        assert!(first.same(&load(false)));
        assert_eq!(events.asked.get(), 1);
        let second = load(true);
        assert_eq!(events.asked.get(), 2);
        quick.resolve(Ok(schedule("new")));
        second.wait().await;
        slow.resolve(Ok(schedule("old")));
        first.wait().await;
        assert_eq!((shown(&store).as_deref(), store.revision()), (Some("new"), 1));
        assert_eq!(*seen.borrow(), [CalendarState::Loading, CalendarState::Loading, CalendarState::Loaded]);
    });
}

#[test]
fn 십_분_안에는_다시_받지_않고_지나거나_force_면_다시_받는다() {
    rt::run(async {
        let (store, _) = store();
        let events = FakeFeed::new(&[&answered("a"), &answered("b"), &answered("c")]);
        let load = |force, now| store.load(Some(events.clone()), None, force, now);
        load(false, time::now_ms()).wait().await;
        let loaded_at = time::now_ms();
        load(false, loaded_at + STALE_INTERVAL_MS - 1_000).wait().await;
        assert_eq!((events.asked.get(), store.revision()), (1, 1));
        load(false, loaded_at + STALE_INTERVAL_MS).wait().await;
        assert_eq!((events.asked.get(), store.revision()), (2, 2));
        load(true, time::now_ms()).wait().await;
        assert_eq!((events.asked.get(), shown(&store).as_deref()), (3, Some("c")));
    });
}

#[test]
fn 실패하면_앞_일정은_남기고_다음_요청에서_바로_다시_받는다() {
    rt::run(async {
        let (store, _) = store();
        let events = FakeFeed::new(&[&answered("a"), &refused(CalendarFeedError::Http { status: 503 }), &answered("b")]);
        let load = |force| store.load(Some(events.clone()), None, force, time::now_ms());
        load(false).wait().await;
        load(true).wait().await;
        assert_eq!(store.state(), failed("일정을 불러오지 못했습니다. (HTTP 503)"));
        assert_eq!((shown(&store).as_deref(), store.revision()), (Some("a"), 1));
        load(false).wait().await;
        assert_eq!((store.state(), shown(&store).as_deref()), (CalendarState::Loaded, Some("b")));
    });
}

#[test]
fn 휴일_피드가_실패해도_일정은_실린다() {
    rt::run(async {
        let (store, _) = store();
        let holidays = FakeFeed::new(&[&refused(CalendarFeedError::BadFeed)]);
        store.load(Some(FakeFeed::new(&[&answered("a")])), Some(holidays), false, time::now_ms()).wait().await;
        assert_eq!((store.state(), shown(&store).as_deref()), (CalendarState::Loaded, Some("a")));
        assert!(store.holidays().is_none());
    });
}

#[test]
fn 실패_이유를_사람_말로_싣는다() {
    rt::run(async {
        let coded = |code| FetchError { code: Some(code), message: "x".to_owned() };
        let cases: [(Error, &str); 6] = [
            (CalendarFeedError::BadFeed.into(), "ICS 피드가 아닌 응답을 받았습니다. 설정의 주소를 확인해 주십시오."),
            (DomError::timed_out("x"), "일정을 불러오지 못했습니다. 요청 시간이 초과되었습니다."),
            (DomError::aborted("x"), "일정을 불러오지 못했습니다. 요청 시간이 초과되었습니다."),
            (coded("CERT_HAS_EXPIRED").into(), "일정을 불러오지 못했습니다. 서버 인증서를 확인하지 못했습니다."),
            (coded("ECONNREFUSED").into(), "일정을 불러오지 못했습니다. 네트워크에 연결하지 못했습니다."),
            (Error::msg("x"), "일정을 불러오지 못했습니다. 네트워크에 연결하지 못했습니다."),
        ];
        for (error, message) in cases {
            let (store, _) = store();
            store.load(Some(FakeFeed::new(&[&refused(error)])), None, false, 0).wait().await;
            assert_eq!(store.state(), failed(message));
        }
    });
}
