use std::cell::{Cell, RefCell};
use std::future::ready;

use futures::FutureExt;
use jskit::{Value, json, time};
use shared_base::{MODULE_CATALOG, default_sidebar, to_iso};
use shared_protocol::{
    AppModuleValue, AppSectionValue, AppStateValue, DESKTOP_STATUS_TOPIC, DesktopActivityTone, DesktopActivityView, DesktopAppChoice, DesktopAppView,
    DesktopReadiness, DesktopSessionValue, DesktopStatusValue, Intent, desktop_open_topic, desktop_session_topic, empty_desktop_session, intents,
};
use ui_base::{DaemonClient, Incoming, answer_intents, claim_topics, fixture_scene, sleep};
use wasm_bindgen_futures::spawn_local;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const SESSION_ID: &str = "fixture-session";
const RUNNING: [&str; 7] =
    ["Finder", "Google Chrome", "Slack", "soguem-shell", "TextEdit", "계산기", "이름이 아주 긴 앱 — 화면 낭독기와 손쉬운 사용 점검 도구 베타 2026"];
const ASK: &str = "조작할 때마다 묻습니다.";

fn ago(seconds: i64) -> String {
    to_iso(time::now_ms() - seconds * 1000)
}

fn app(name: &str, detail: Option<&str>, running: bool, policy: &str) -> DesktopAppView {
    DesktopAppView { key: name.to_lowercase(), name: name.to_owned(), detail: detail.map(str::to_owned), running, policy: policy.to_owned() }
}

fn activity(id: &str, seconds: i64, label: &str, app: &str, failure: Option<&str>) -> DesktopActivityView {
    DesktopActivityView {
        id: id.to_owned(),
        at: ago(seconds),
        label: label.to_owned(),
        app: Some(app.to_owned()),
        tone: if failure.is_some() { DesktopActivityTone::Error } else { DesktopActivityTone::Neutral },
        detail: failure.map(str::to_owned),
    }
}

fn attached() -> DesktopSessionValue {
    DesktopSessionValue {
        cursor: true,
        apps: vec![
            app("soguem-shell", Some("개발 빌드"), true, "조작은 세션의 권한 모드를 따릅니다."),
            app("Slack", None, true, ASK),
            app("TextEdit", Some("실행 중 아님"), false, ASK),
        ],
        activity: vec![
            activity("7", 8, "누름 · 버튼 「새 세션 ⌘N」", "soguem-shell", None),
            activity("6", 21, "입력 · 입력칸 「메시지 보내기」 · 24자", "Slack", None),
            activity("5", 40, "누름 · 버튼 「저장」", "soguem-shell", Some("STALE_REF: The element is gone or no longer matches its snapshot")),
            activity("4", 95, "키 · cmd+s", "soguem-shell", None),
            activity("3", 180, "앱 붙임", "Slack", None),
            activity("2", 260, "앱을 띄워 붙임", "soguem-shell", None),
        ],
    }
}

fn app_state() -> AppStateValue {
    let sections = MODULE_CATALOG.iter().flat_map(|spec| &spec.sections);
    AppStateValue {
        bootstrapped: true,
        sidebar: default_sidebar(),
        sections: sections.map(|section| AppSectionValue { id: section.id.clone(), group: section.group }).collect(),
        modules: MODULE_CATALOG
            .iter()
            .map(|spec| AppModuleValue {
                id: spec.id.clone(),
                title: spec.title(),
                description: spec.description(),
                requires: spec.requires.clone(),
                enabled: true,
            })
            .collect(),
        ..AppStateValue::default()
    }
}

fn status_of(scene: &str) -> DesktopStatusValue {
    let status = |state, title: Option<&str>, detail: Option<&str>, version: Option<&str>| DesktopStatusValue {
        state,
        title: title.map(str::to_owned),
        detail: detail.map(str::to_owned),
        version: version.map(str::to_owned),
    };
    match scene {
        "desktop-missing" => status(DesktopReadiness::Missing, Some("agent-desktop 가 없습니다"), Some("설정의 준비 상태에서 설치해 주십시오."), None),
        "desktop-denied" => status(DesktopReadiness::Denied, Some("손쉬운 사용 권한이 없습니다"), Some("설정의 준비 상태에서 허용해 주십시오."), Some("1.3.1")),
        _ => status(DesktopReadiness::Ready, None, None, Some("1.3.1")),
    }
}

fn act(session: &mut DesktopSessionValue, name: &str, args: &Value) {
    let named = args["app"].as_str();
    match (name, named, args["on"].as_bool()) {
        (intents::DesktopAttach::NAME, Some(name), _) if !session.apps.iter().any(|app| app.key == name.to_lowercase()) => {
            session.apps.push(app(name, None, true, ASK));
            session.activity.insert(0, activity(&format!("fixture-{}", time::now_ms()), 0, "앱 붙임", name, None));
        }
        (intents::DesktopDetach::NAME, Some(name), _) => session.apps.retain(|app| app.key != name.to_lowercase()),
        (intents::DesktopCursor::NAME, _, Some(on)) => session.cursor = on,
        _ => {}
    }
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let scene = fixture_scene("desktop");
    let owned = ["app".to_owned(), DESKTOP_STATUS_TOPIC.to_owned(), desktop_session_topic(SESSION_ID)];
    let topics = claim_topics(client, move |topic| owned.iter().any(|own| own == topic));
    let status = status_of(&scene);
    let session = RefCell::new(if scene == "desktop" { attached() } else { empty_desktop_session() });
    topics.state("app", app_state());
    topics.state(DESKTOP_STATUS_TOPIC, &status);
    topics.state(&desktop_session_topic(SESSION_ID), &*session.borrow());

    let shown = topics.clone();
    answer_intents(client, move |name, args| {
        if !name.starts_with("desktop.") {
            return None;
        }
        let reply = match name {
            intents::DesktopRefresh::NAME => json::to_value(&status),
            intents::DesktopApps::NAME => {
                let session = session.borrow();
                let is_attached = |name: &str| session.apps.iter().any(|app| app.key == name.to_lowercase());
                json::to_value(RUNNING.map(|name| DesktopAppChoice { name: name.to_owned(), attached: is_attached(name) }))
            }
            _ => {
                act(&mut session.borrow_mut(), name, args);
                let session = session.borrow().clone();
                shown.state(&desktop_session_topic(SESSION_ID), &session);
                if name == intents::DesktopAttach::NAME { json::to_value(session) } else { Value::Null }
            }
        };
        Some(ready(Ok(reply)).boxed_local())
    });

    for delay in [400, 1200, 2500] {
        let topics = topics.clone();
        spawn_local(async move {
            sleep(delay).await;
            topics.receive(Incoming::Event { topic: desktop_open_topic(SESSION_ID), value: Value::Null.into() });
        });
    }
}
