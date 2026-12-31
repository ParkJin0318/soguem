use serde_json::{Value, json};
use shared_protocol::{LiveSessionSummary, LiveSessionsState, RegistryState, SessionListRow, SessionListState};
use soguem_pwa::components::app::{document_title, neighbour_session, slide_class};
use soguem_pwa::components::new_session::{cursor_at, cursor_down, matching_targets};
use soguem_pwa::components::page_header::{Leading, leading_of};
use soguem_pwa::components::pair::{code_digits, failure_text, is_whole_code};
use soguem_pwa::components::sidebar::{CollapsedGroups, preview_length, pull_distance, row_label, row_session_id, shown_archive, shown_rows};
use soguem_pwa::components::toast::error_text;
use soguem_pwa::components::welcome::{Guide, GuideFacts, guide_of};
use soguem_pwa::hooks::Route;
use soguem_pwa::pair::PairAttempt;
use soguem_pwa::push::{JsFailure, PushSupport};

fn row(key: &str, indicator: &str, extra: Value) -> Value {
    let mut row =
        json!({ "key": key, "target": { "kind": "live", "id": key }, "title": key, "indicator": indicator, "statusLabel": "Idle", "badge": 0, "actions": [] });
    row.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    row
}

fn read_row(value: Value) -> SessionListRow {
    serde_json::from_value(value).unwrap()
}

fn list() -> SessionListState {
    serde_json::from_value(json!({
        "view": { "groupBy": "date", "sortBy": "activity", "status": "all" }, "filtered": false,
        "pinned": [row("고정", "none", json!({})), row("고정 대기", "needsInput", json!({ "meta": "Soguem" }))],
        "groups": [
            { "key": "today", "title": "Today", "rows": [row("오늘", "working", json!({ "meta": "soguem" })), row("오늘 대기", "needsInput", json!({}))], "archivable": 0 },
            { "key": "plain", "title": "", "rows": [row("Plain", "ended", json!({}))], "archivable": 0 },
            { "key": "empty", "title": "Empty", "rows": [], "archivable": 0 },
        ],
    }))
    .unwrap()
}

fn registry() -> RegistryState {
    let row = |name: &str, folder: &str| json!({ "key": name, "agent": "claude", "sessionID": name, "origin": "external", "displayName": name, "cwd": "/w", "directoryLabel": folder, "canHandoff": true, "canClose": true });
    serde_json::from_value(json!({ "rows": [row("터미널", "soguem"), row("Other", "tools")] })).unwrap()
}

fn shown(needle: &str) -> (Vec<(String, String, bool, Vec<String>)>, Vec<String>, usize) {
    let shown = shown_rows(Some(&list()), Some(&registry()), needle);
    let groups = shown.groups.into_iter().map(|group| (group.key, group.title, group.warning, group.rows.into_iter().map(|row| row.key).collect())).collect();
    (groups, shown.elsewhere.into_iter().map(|row| row.key).collect(), shown.total)
}

fn group(key: &str, title: &str, warning: bool, rows: &[&str]) -> (String, String, bool, Vec<String>) {
    (key.to_owned(), title.to_owned(), warning, rows.iter().map(|row| (*row).to_owned()).collect())
}

#[test]
fn 답을_기다리는_세션을_맨_위에_한_번만_보인다() {
    let (groups, elsewhere, total) = shown("");
    assert_eq!(
        groups,
        [
            group("waiting", "Waiting for you", true, &["고정 대기", "오늘 대기"]),
            group("pinned", "Pinned", false, &["고정"]),
            group("today", "Today", false, &["오늘"]),
            group("plain", "Recent", false, &["Plain"]),
        ]
    );
    assert_eq!(elsewhere, ["터미널", "Other"]);
    assert_eq!(total, 7);
}

#[test]
fn 제목과_폴더에서_대소문자_없이_찾는다() {
    let (groups, elsewhere, total) = shown("soguem");
    assert_eq!(groups, [group("waiting", "Waiting for you", true, &["고정 대기"]), group("today", "Today", false, &["오늘"])]);
    assert_eq!(elsewhere, ["터미널"]);
    assert_eq!(total, 7);
    assert_eq!(shown("없는 말"), (vec![], vec![], 7));
    let nothing = shown_rows(None, None, "");
    assert!(nothing.groups.is_empty() && nothing.elsewhere.is_empty() && nothing.total == 0);
}

#[test]
fn 보관한_세션도_찾는다() {
    let hit = |id: &str, title: &str, folder: &str| json!({ "sessionID": id, "agent": "claude", "title": title, "directoryLabel": folder, "directory": "/w", "cwd": "/w", "modifiedAt": 0, "snippet": "" });
    let live: LiveSessionsState = serde_json::from_value(
        json!({ "sessions": [], "launchTargets": [], "dormant": [], "archived": [hit("a", "Alpha", "soguem"), hit("b", "Beta", "tools")] }),
    )
    .unwrap();
    let ids = |needle: &str| shown_archive(Some(&live), needle).into_iter().map(|hit| hit.session_id).collect::<Vec<_>>();
    assert_eq!(ids(""), ["a", "b"]);
    assert_eq!(ids("tool"), ["b"]);
    assert_eq!(ids("alpha"), ["a"]);
    assert!(shown_archive(None, "").is_empty());
}

#[test]
fn 접은_묶음을_예전_형식_그대로_읽고_쓴다() {
    let mut groups = CollapsedGroups::parse(Some(r#"["pinned","today",3,null]"#));
    assert!(groups.contains("pinned") && groups.contains("today") && !groups.contains("3"));
    groups.toggle("pinned");
    groups.toggle("archived");
    assert_eq!(groups.encode(), r#"["today","archived"]"#);
    for broken in [None, Some("{"), Some("{}"), Some("null")] {
        assert_eq!(CollapsedGroups::parse(broken).encode(), "[]");
    }
    let many = (0..203).map(|index| format!("g{index}")).collect::<Vec<_>>();
    let kept = CollapsedGroups::parse(Some(&jskit::json::stringify(&many))).encode();
    assert_eq!(serde_json::from_str::<Vec<String>>(&kept).unwrap(), many[3..]);
}

#[test]
fn 긴_묶음은_여섯_줄만_먼저_보인다() {
    assert_eq!([preview_length(4, false), preview_length(6, false), preview_length(9, false), preview_length(9, true)], [4, 6, 6, 9]);
}

#[test]
fn 당긴_거리는_절반만_따라오고_끝이_있다() {
    assert_eq!([-20.0, 0.0, 40.0, 121.0, 180.0, 500.0].map(pull_distance), [0.0, 0.0, 20.0, 60.5, 90.0, 90.0]);
}

#[test]
fn 줄의_이름은_상태와_폴더와_안_읽음을_읽어_준다() {
    let plain = read_row(row("제목", "none", json!({})));
    assert_eq!(row_label(&plain, false), "제목, Idle");
    let archived = read_row(row("제목", "none", json!({ "meta": "soguem", "archived": true })));
    assert_eq!(row_label(&archived, true), "제목, Idle, soguem, archived, unread reply");
    assert_eq!(row_session_id(&plain), Some("제목"));
}

#[test]
fn 새_세션의_폴더를_이름과_경로에서_찾는다() {
    let targets: Vec<_> = [("Home", "/Users/me"), ("soguem", "/Users/me/Code/soguem"), ("Tools", "/opt/tools")]
        .map(|(label, directory)| serde_json::from_value(json!({ "id": label, "kind": "repo", "label": label, "directory": directory })).unwrap())
        .into();
    let labels = |needle: &str| matching_targets(&targets, needle).into_iter().map(|target| target.label).collect::<Vec<_>>();
    assert_eq!(labels(""), ["Home", "soguem", "Tools"]);
    assert_eq!(labels("code"), ["soguem"]);
    assert_eq!(labels("tools"), ["Tools"]);
    assert_eq!([cursor_at(0, 0), cursor_at(5, 3), cursor_at(1, 3), cursor_at(-1, 3)], [0, 2, 1, -1]);
    assert_eq!([cursor_down(0, 0), cursor_down(2, 3), cursor_down(0, 3), cursor_down(-1, 3)], [-1, 2, 1, 0]);
}

fn sessions() -> Vec<LiveSessionSummary> {
    ["a", "b", "c"]
        .map(|id| {
            serde_json::from_value(json!({
                "id": id, "title": format!("세션 {id}"), "target": { "id": "home", "kind": "home", "label": "Home", "directory": "/" },
                "isRunning": false, "phase": { "kind": "ready" }, "phaseLabel": "", "pendingCount": 0, "agent": "claude",
            }))
            .unwrap()
        })
        .into()
}

#[test]
fn 문서_제목은_기다리는_수와_자리를_적는다() {
    let sessions = sessions();
    assert_eq!(document_title(&Route::List, &sessions, 0), "soguem");
    assert_eq!(document_title(&Route::session("b"), &sessions, 2), "(2) 세션 b · soguem");
    assert_eq!(document_title(&Route::session("gone"), &sessions, 0), "soguem");
    assert_eq!(document_title(&Route::New, &sessions, 0), "New session · soguem");
    assert_eq!(document_title(&Route::Settings, &sessions, 1), "(1) Settings · soguem");
}

#[test]
fn 옆_세션으로_옮기고_끝에서_멈춘다() {
    let sessions = sessions();
    let at = |id: &str, forward| neighbour_session(&sessions, &Route::session(id), forward).unwrap();
    assert_eq!([at("a", true), at("c", true), at("b", false), at("a", false), at("gone", true)], ["b", "c", "a", "a", "a"]);
    assert_eq!(neighbour_session(&sessions, &Route::List, false), Some("a"));
    assert_eq!(neighbour_session(&[], &Route::List, true), None);
}

#[test]
fn 좁은_화면에서만_밀려_들어온다() {
    assert_eq!(
        [slide_class(true, true), slide_class(true, false), slide_class(false, true), slide_class(false, false)],
        ["", "", "slide-from-start", "slide-from-end"]
    );
    assert_eq!([leading_of(false, true), leading_of(true, true), leading_of(true, false)], [Leading::Sessions, Leading::ShowSidebar, Leading::Nothing]);
}

#[test]
fn 페어링_번호는_숫자_여섯_자리다() {
    assert_eq!(code_digits("12 34-56 78"), "123456");
    assert_eq!(code_digits("１2a"), "2");
    assert!(is_whole_code("012345") && !is_whole_code("01234") && !is_whole_code("01234a"));
    assert_eq!(failure_text(PairAttempt::Paired), None);
    assert_eq!(failure_text(PairAttempt::Expired).as_deref(), Some("No code is available. Make a new pairing code on the Mac."));
}

#[test]
fn 안내는_설치를_먼저_묻고_설치한_뒤에_알림을_묻는다() {
    let facts = |support, standalone, install_dismissed, push_prompted| guide_of(GuideFacts { support, standalone, install_dismissed, push_prompted });
    assert_eq!(facts(PushSupport::NeedsInstall, false, false, false), Some(Guide::Install));
    assert_eq!(facts(PushSupport::NeedsInstall, false, true, false), None);
    assert_eq!(facts(PushSupport::Default, true, false, false), Some(Guide::Push));
    assert_eq!(facts(PushSupport::Default, true, false, true), None);
    assert_eq!(facts(PushSupport::Default, false, false, false), None);
    assert_eq!(facts(PushSupport::Granted, true, false, false), None);
}

#[test]
fn 오류_알림은_서버의_말을_먼저_쓴다() {
    assert_eq!(error_text(&jskit::err!("세션이 없습니다"), "Failed".to_owned()), "세션이 없습니다");
    assert_eq!(error_text(&jskit::err!(""), "Failed".to_owned()), "Failed");
    let failure = JsFailure { name: "TypeError".to_owned(), message: "Load failed".to_owned() };
    assert_eq!(error_text(&failure.into(), "Failed".to_owned()), "Failed");
}
