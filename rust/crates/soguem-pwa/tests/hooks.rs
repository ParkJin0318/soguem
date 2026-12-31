use std::collections::HashSet;

use soguem_pwa::attachments::{first_scale, fits_as_is, scaled};
use soguem_pwa::hooks::{ConnectionState, LiveSessions, Route, connection_state, followed_session, parse_route, relative_time, route_href};

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn session(id: &str, card: Option<&str>) -> Route {
    Route::Session { session_id: id.into(), card: card.map(str::to_owned) }
}

#[test]
fn 주소에서_화면을_읽는다() {
    assert_eq!(parse_route(""), Route::List);
    assert_eq!(parse_route("#/"), Route::List);
    assert_eq!(parse_route("#/new"), Route::New);
    assert_eq!(parse_route("#/settings"), Route::Settings);
    assert_eq!(parse_route("#/unknown/1"), Route::List);
    assert_eq!(parse_route("#/s"), Route::List);
    assert_eq!(parse_route("#/s/abc"), session("abc", None));
    assert_eq!(parse_route("#/s/abc?card=permission%3A1"), session("abc", Some("permission:1")));
    assert_eq!(parse_route("#/s/abc?other=1&card=a+b"), session("abc", Some("a b")));
    assert_eq!(parse_route("#/s/%ED%95%9C%EA%B8%80%2F1"), session("한글/1", None));
}

#[test]
fn 화면의_주소는_다시_같은_화면으로_읽힌다() {
    assert_eq!(route_href(&Route::List), "#/");
    assert_eq!(route_href(&Route::New), "#/new");
    assert_eq!(route_href(&Route::Settings), "#/settings");
    assert_eq!(route_href(&session("a/b c", Some("p:1&2"))), "#/s/a%2Fb%20c?card=p%3A1%262");
    for route in [Route::List, Route::New, Route::Settings, Route::session("한글/1"), session("a/b c", Some("p:1&2 +"))] {
        assert_eq!(parse_route(&route_href(&route)), route);
    }
}

#[test]
fn 지난_시간을_사람의_말로_쓴다() {
    let now = 1_790_000_000_000;
    let ago = |passed: i64| relative_time(now - passed, now);
    assert_eq!(ago(-5 * MINUTE), "just now");
    assert_eq!(ago(44 * SECOND), "just now");
    assert_eq!(ago(45 * SECOND), "1 min ago");
    assert_eq!(ago(59 * MINUTE), "59 min ago");
    assert_eq!(ago(60 * MINUTE), "1 hr ago");
    assert_eq!(ago(23 * HOUR), "23 hr ago");
    assert_eq!(ago(DAY), "1 day ago");
    assert_eq!(ago(6 * DAY), "6 days ago");
    assert!(!ago(7 * DAY).contains("ago"));
}

#[test]
fn 연결이_끊긴_시간에_따라_상태를_가른다() {
    assert_eq!(connection_state(true, true, 0), ConnectionState::Connected);
    assert_eq!(connection_state(false, false, 0), ConnectionState::Connecting);
    assert_eq!(connection_state(false, true, 8_000), ConnectionState::Reconnecting);
    assert_eq!(connection_state(false, true, 8_001), ConnectionState::Unreachable);
    assert_eq!(connection_state(false, false, 8_001), ConnectionState::Unreachable);
}

fn live(focused: Option<&str>, ids: &[&str]) -> LiveSessions {
    LiveSessions { focused: focused.map(str::to_owned), ids: ids.iter().map(|id| (*id).to_owned()).collect::<HashSet<_>>() }
}

#[test]
fn 보던_세션이_바뀌었을_때만_새_세션으로_따라간다() {
    let before = live(Some("a"), &["a", "b"]);
    let forked = live(Some("c"), &["a", "b", "c"]);
    let replaced = live(Some("c"), &["b", "c"]);
    let here = Route::session("a");
    assert_eq!(followed_session(None, &replaced, &here, true), None);
    assert_eq!(followed_session(Some(&before), &before, &here, true), None);
    assert_eq!(followed_session(Some(&before), &forked, &here, false), None);
    assert_eq!(followed_session(Some(&before), &forked, &here, true), Some("c".into()));
    assert_eq!(followed_session(Some(&before), &replaced, &here, false), Some("c".into()));
    assert_eq!(followed_session(Some(&before), &replaced, &Route::List, true), None);
    assert_eq!(followed_session(Some(&before), &replaced, &Route::session("c"), true), None);
    assert_eq!(followed_session(Some(&before), &live(None, &["b"]), &here, true), None);
}

#[test]
fn 작은_사진은_그대로_보내고_큰_사진은_줄인다() {
    assert!(fits_as_is("image/png", 1_000.0, 1.0));
    assert!(!fits_as_is("image/heic", 1_000.0, 1.0));
    assert!(!fits_as_is("image/png", 1_000.0, 0.5));
    assert!(!fits_as_is("image/png", 100_000_000.0, 1.0));
    assert_eq!(first_scale(100, 80), 1.0);
    let scale = first_scale(4_032, 3_024);
    assert!(scale < 1.0);
    assert_eq!(scaled(4_032, scale) * 3, scaled(3_024, scale) * 4);
    assert_eq!(scaled(1, 0.01), 1);
}
