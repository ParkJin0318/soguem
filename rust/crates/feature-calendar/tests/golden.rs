mod support;

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use feature_calendar::{
    AppCalendarInput, CalendarFeedError, CalendarFeedKind, CalendarFeeding, CalendarFetched, CalendarPart, CalendarState, CalendarStore, CalendarWeekInput,
    app_calendar_events, calendar_value, calendar_week_value,
};
use httpkit::FetchError;
use jskit::rt::{self, Deferred, DomError};
use jskit::{Error, json as js, time};
use serde_json::{Value, json};
use shared_content::{CalendarSchedule, holiday_schedule, schedule_from_ics};
use soguem_tools::APP_OPERATIONS;
use support::{FakeFeed, Site, golden, list, make, same, text};

fn at(value: &Value, key: &str) -> i64 {
    time::parse(text(value, key)).unwrap()
}

fn state(value: &Value) -> CalendarState {
    match text(value, "kind") {
        "idle" => CalendarState::Idle,
        "loading" => CalendarState::Loading,
        "loaded" => CalendarState::Loaded,
        "unconfigured" => CalendarState::Unconfigured,
        "failed" => CalendarState::Failed { message: text(value, "message").to_owned() },
        other => panic!("{other}"),
    }
}

fn schedule(golden: &Value, case: &Value) -> Option<CalendarSchedule> {
    let name = case["feed"].as_str()?;
    Some(schedule_from_ics(text(&golden["feeds"], name), text(case, "zone")))
}

fn code(name: &str) -> &'static str {
    ["CERT_HAS_EXPIRED", "DEPTH_ZERO_SELF_SIGNED_CERT", "ERR_TLS_CERT_ALTNAME_INVALID", "UNABLE_TO_VERIFY_LEAF_SIGNATURE", "ECONNREFUSED", "ENOTFOUND"]
        .into_iter()
        .find(|code| *code == name)
        .unwrap()
}

fn failure(name: &str) -> Error {
    match name {
        "timeout" => DomError::timed_out("x"),
        "abort" => DomError::aborted("x"),
        "plain" => Error::msg("x"),
        "http" => CalendarFeedError::Http { status: 503 }.into(),
        "badFeed" => CalendarFeedError::BadFeed.into(),
        other => FetchError { code: Some(code(other.strip_prefix("code:").unwrap())), message: "x".to_owned() }.into(),
    }
}

#[test]
fn 주간_화면의_값이_원본과_같다() {
    let golden = golden("presentation");
    for case in list(&golden, "weeks") {
        let zone = text(case, "zone");
        let holidays = case["holidays"].as_bool().unwrap().then(|| holiday_schedule(text(&golden, "holidays"), zone));
        let value = calendar_week_value(&CalendarWeekInput {
            schedule: schedule(&golden, case).as_ref(),
            holidays: holidays.as_ref(),
            anchor: at(case, "anchor"),
            time_zone: zone,
            now: at(&golden, "now"),
        });
        same(&value, &case["value"], &format!("{} {} {zone}", case["feed"], case["anchor"]));
    }
}

#[test]
fn cli_목록의_값이_원본과_같다() {
    let golden = golden("presentation");
    for case in list(&golden, "lists") {
        let zone = text(case, "zone");
        let value = app_calendar_events(&AppCalendarInput {
            schedule: schedule(&golden, case).as_ref(),
            state: &state(&case["state"]),
            from: at(case, "from"),
            to: at(case, "to"),
            time_zone: zone,
        });
        same(&value, &case["value"], &format!("{} {} {zone} {}", case["feed"], case["from"], case["state"]));
    }
}

#[test]
fn 토픽의_값이_원본과_같다() {
    let golden = golden("presentation");
    for case in list(&golden, "values") {
        let value = calendar_value(&state(&case["state"]), case["hasSchedule"].as_bool().unwrap(), case["revision"].as_i64().unwrap());
        same(&value, &case["value"], &case["state"]);
    }
}

#[test]
fn 받을_주소가_원본과_같다() {
    let golden = golden("module");
    rt::run(async {
        for case in list(&golden, "urls") {
            let site = Site::answering("");
            if let Some(service) = site.service(text(case, "address"), CalendarFeedKind::Events) {
                service.schedule().await.unwrap_err();
            }
            same(&site.asked.borrow().first(), &case["url"], &case["address"]);
        }
    });
}

#[test]
fn 응답을_읽은_결과가_원본과_같다() {
    let golden = golden("module");
    rt::run(async {
        for case in list(&golden, "replies") {
            let kind = if text(case, "kind") == "holidays" { CalendarFeedKind::Holidays } else { CalendarFeedKind::Events };
            let (data, status) = (STANDARD.decode(text(case, "body")).unwrap(), case["status"].as_u64().unwrap() as u16);
            let site = Rc::new(Site { answer: RefCell::new(Some(Ok(CalendarFetched { data, status }))), ..Site::default() });
            let read = match site.service("https://x/a.ics", kind).unwrap().schedule().await {
                Ok(schedule) => json!({ "masters": schedule.masters.iter().map(|master| [&master.uid, &master.summary]).collect::<Vec<_>>() }),
                Err(error) => json!({ "error": error.message() }),
            };
            for key in ["masters", "error"] {
                same(&read[key], &case[key], &format!("{status} {}", text(case, "body")));
            }
        }
    });
}

#[test]
fn 실패_문구가_원본과_같다() {
    let golden = golden("module");
    rt::run(async {
        for case in list(&golden, "messages") {
            let store = CalendarStore::new(|| ());
            let refused = Deferred::resolved(Err(failure(text(case, "failure"))));
            store.load(Some(FakeFeed::new(&[&refused])), None, false, 0).wait().await;
            assert_eq!(store.state(), state(&case["state"]), "{}", case["failure"]);
        }
    });
}

#[test]
fn cli_의_답과_거절이_원본과_같다() {
    let golden = golden("module");
    for case in list(&golden, "answers") {
        rt::run(async {
            let site = Site::answering(text(&golden, "timed"));
            let part = CalendarPart { calendar_feed: site.service("https://x/a.ics", CalendarFeedKind::Events), holiday_feed: None };
            let made = make(Some(part), at(&golden, "now"), text(case, "zone"));
            made.host.bootstrap().wait().await;
            let answer = made.host.call_cli(APP_OPERATIONS.calendar_events, Some(case["args"].clone()), None).await;
            let context = format!("{} {}", case["zone"], js::stringify(&case["args"]));
            match (&case["value"], &case["error"], &case["refused"]) {
                (value @ Value::Object(_), ..) => same(&answer.unwrap(), value, &context),
                (_, Value::String(message), _) => assert_eq!(answer.unwrap_err().message(), *message, "{context}"),
                (_, _, Value::Bool(true)) => {
                    assert!(answer.unwrap_err().message().contains(if case["args"]["from"].is_null() { "days" } else { "from" }), "{context}")
                }
                _ => panic!("{context}"),
            }
        });
    }
}
