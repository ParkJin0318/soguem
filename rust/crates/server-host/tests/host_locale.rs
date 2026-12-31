mod support;

use std::cell::RefCell;
use std::rc::Rc;

use jskit::rt;
use serde_json::{Value, json};
use server_data::{EntityKind, LocalStore};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit};
use shared_base::Locale;
use shared_protocol::{IntegrationSettings, LOCALE_TOPIC};
use support::{Probe, run, services};

struct Case {
    server: Rc<FakeServer>,
    host: Rc<AppHost>,
    applied: Rc<RefCell<Vec<Locale>>>,
}

fn make(saved: Option<Locale>) -> Case {
    let server = FakeServer::new();
    let store = LocalStore::temporary().unwrap();
    if let Some(locale) = saved {
        store.upsert(EntityKind::Setting, &IntegrationSettings { locale, ..IntegrationSettings::default() }).unwrap();
    }
    let applied = Rc::new(RefCell::new(Vec::new()));
    let own = applied.clone();
    let init =
        AppHostInit { locale: Some(Rc::new(move |locale| own.borrow_mut().push(locale))), ..AppHostInit::new(server.clone(), store, |_| Ok(services())) };
    Case { server, host: AppHost::new(init).unwrap(), applied }
}

fn with_locale(host: &AppHost, locale: Locale) -> IntegrationSettings {
    IntegrationSettings { locale, ..(*host.settings()).clone() }
}

fn told(server: &FakeServer) -> Option<Value> {
    server.last(LOCALE_TOPIC)
}

#[test]
fn 저장된_언어를_띄울_때_바로_걸고_locale_주제로_낸다() {
    run(async {
        let Case { server, host, applied } = make(Some(Locale::Ko));
        assert_eq!(*applied.borrow(), [Locale::Ko]);
        host.bootstrap().wait().await;
        assert_eq!(told(&server), Some(json!({ "locale": "ko" })));
        host.shutdown().await;
    });
}

#[test]
fn 언어를_바꿔_저장하면_서버의_언어와_locale_주제가_따라_바뀐다() {
    run(async {
        let Case { server, host, applied } = make(Some(Locale::En));
        host.bootstrap().wait().await;
        assert_eq!(told(&server), Some(json!({ "locale": "en" })));
        host.save_settings(with_locale(&host, Locale::Ko)).await.unwrap();
        assert_eq!(applied.borrow().last(), Some(&Locale::Ko));
        assert_eq!(told(&server), Some(json!({ "locale": "ko" })));
        host.shutdown().await;
    });
}

#[test]
fn 첫_설정_중에_고른_언어는_저장_전에도_바로_걸리고_설정을_마친_뒤에는_미리보기로_바뀌지_않는다() {
    run(async {
        let Case { server, host, applied } = make(None);
        host.bootstrap().wait().await;
        assert_eq!(told(&server), Some(json!({ "locale": "en" })));
        host.preview_locale(Locale::Ko);
        assert_eq!(applied.borrow().last(), Some(&Locale::Ko));
        assert_eq!(told(&server), Some(json!({ "locale": "ko" })));
        host.save_settings(with_locale(&host, Locale::Ko)).await.unwrap();
        host.preview_locale(Locale::En);
        assert_eq!(told(&server), Some(json!({ "locale": "ko" })));
        host.shutdown().await;
    });
}

#[test]
fn 첫_설정_중에_고른_언어로_모듈의_주제도_다시_낸다_앞_언어로_지은_이름이_화면에_남지_않는다() {
    run(async {
        let Case { host, applied, .. } = make(None);
        let republished = Rc::new(RefCell::new(Vec::new()));
        let (own, seen) = (republished.clone(), applied.clone());
        Probe::new("probe").reload(move || own.borrow_mut().push(seen.borrow().last().copied())).on(&host);
        host.bootstrap().wait().await;
        republished.borrow_mut().clear();
        host.preview_locale(Locale::Ko);
        rt::sleep(0).await;
        assert_eq!(*republished.borrow(), [Some(Locale::Ko)]);
        host.shutdown().await;
    });
}
