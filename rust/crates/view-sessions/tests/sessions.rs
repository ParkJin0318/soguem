use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared_protocol::*;
use shared_session::{
    AgentKind, DEFAULT_SESSION_LIST_VIEW, SessionGrouping, SessionListKey, SessionRowAction, SessionSearchHit, SessionSort, SessionStatusFilter,
};
use ui_base::nav_focus;
use view_sessions::*;

fn from<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn hit(id: &str) -> SessionSearchHit {
    from(json!({ "sessionID": id, "title": format!("제목 {id}"), "directoryLabel": "soguem", "modifiedAt": 5 }))
}

fn external(key: &str, status: Option<&str>) -> ExternalSessionRow {
    let mut row = json!({
        "key": key, "agent": "claude", "sessionID": "x1", "origin": "external", "displayName": "밖의 세션", "cwd": "/Users/dev/meeting",
        "directoryLabel": "meeting", "canHandoff": true, "canClose": true,
    });
    if let Some(status) = status {
        row["status"] = json!(status);
    }
    from(row)
}

fn row(key: &str, more: Value) -> SessionListRow {
    let mut row =
        json!({ "key": key, "target": { "kind": "live", "id": key }, "title": key, "indicator": "none", "statusLabel": "대기", "badge": 0, "actions": [] });
    row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    from(row)
}

fn list(pinned: Vec<SessionListRow>, rows: Vec<SessionListRow>, elsewhere: Vec<SessionListRow>) -> SessionListState {
    let group = SessionListGroup { key: "folder:soguem".into(), title: "soguem".into(), directory: None, rows, archivable: 0 };
    SessionListState { view: DEFAULT_SESSION_LIST_VIEW, filtered: false, pinned, groups: vec![group], elsewhere: Some(elsewhere) }
}

fn live(id: &str) -> Selection {
    Selection::Live { id: id.into() }
}

fn past(id: &str) -> Selection {
    Selection::Past { hit: hit(id), archived: false }
}

#[test]
fn 행의_대상은_같은_갈래의_선택이_된다() {
    assert!(target_selection(&SessionRowTarget::Live { id: "a".into() }) == live("a"));
    assert!(target_selection(&SessionRowTarget::Past { hit: hit("d1"), archived: None }) == past("d1"));
    assert!(target_selection(&SessionRowTarget::Past { hit: hit("d1"), archived: Some(true) }) == Selection::Past { hit: hit("d1"), archived: true });
    let row = external("claude:1", None);
    assert!(target_selection(&SessionRowTarget::Registry { row: row.clone() }) == Selection::Registry { row });
}

#[test]
fn 고른_행은_갈래와_열쇠가_모두_맞아야_한다() {
    let at = SessionRowTarget::Live { id: "a".into() };
    assert!(selects(Some(&live("a")), &at));
    assert!(!selects(Some(&live("b")), &at));
    assert!(!selects(Some(&past("a")), &at));
    assert!(!selects(Some(&Selection::Worktrees), &at));
    assert!(!selects(None, &at));
    let mut renamed = hit("d1");
    renamed.title = "새 제목".into();
    assert!(selects(Some(&past("d1")), &SessionRowTarget::Past { hit: renamed, archived: Some(true) }));
    let registry = SessionRowTarget::Registry { row: external("claude:1", Some("busy")) };
    assert!(selects(Some(&Selection::Registry { row: external("claude:1", None) }), &registry));
    assert!(!selects(Some(&Selection::Registry { row: external("claude:2", None) }), &registry));
}

#[test]
fn 보관을_풀면_지난_세션의_보관_표시만_내린다() {
    assert!(Selection::Past { hit: hit("d1"), archived: true }.unarchived() == past("d1"));
    assert!(live("a").unarchived() == live("a"));
}

#[test]
fn 보관한_대상을_보고_있었는지_안다() {
    let opened = ArchiveTarget::Live("a".into());
    let ended = ArchiveTarget::Session("a".into());
    assert!(opened.holds(&live("a")) && !opened.holds(&past("a")) && !opened.holds(&live("b")));
    assert!(ended.holds(&past("a")) && !ended.holds(&live("a")));
    assert_eq!([opened.id(), ended.id()], ["a", "a"]);
}

#[test]
fn 묶음_보관_확인은_수와_이름을_말한다() {
    assert_eq!(
        archive_group_message("soguem", 3),
        "Archives 3 sessions in soguem. Pinned sessions stay as they are. Worktrees with uncommitted changes are kept, not deleted."
    );
    assert_eq!(
        archive_group_message("", 1),
        "Archives 1 session in the list. Pinned sessions stay as they are. Worktrees with uncommitted changes are kept, not deleted."
    );
}

#[test]
fn 목록_메뉴의_고름은_그_항목만_바꾼다() {
    let status = view_patch(SessionListKey::Status, "archived");
    assert_eq!(status, SessionListViewPatch { status: SessionStatusFilter::parse("archived"), ..SessionListViewPatch::default() });
    assert!(status.status.is_some());
    let grouped = view_patch(SessionListKey::GroupBy, "date");
    assert_eq!(grouped, SessionListViewPatch { group_by: Some(SessionGrouping::Date), ..SessionListViewPatch::default() });
    for option in shared_session::SESSION_LIST_MENU.iter().flat_map(|group| group.options.iter().map(move |option| (group.key, option.value))) {
        assert_ne!(view_patch(option.0, option.1), SessionListViewPatch::default(), "{}", option.1);
    }
    assert!(SessionSort::parse("없는 값").is_none());
}

#[test]
fn 접힌_묶음은_알림을_더하고_도는_세션이_있는지_본다() {
    let mut group = SessionListGroup::default();
    assert_eq!(group_summary(&group), GroupSummary { badge: 0, working: false });
    group.rows = vec![row("a", json!({ "badge": 2 })), row("b", json!({ "badge": 1, "indicator": "working" }))];
    assert_eq!(group_summary(&group), GroupSummary { badge: 3, working: true });
}

#[test]
fn 행의_설명은_제목과_덧말을_잇는다() {
    assert_eq!(row_title("제목", Some("main")), "제목 · main");
    assert_eq!(row_title("제목", None), "제목");
}

#[test]
fn 행_메뉴는_셸이_없으면_폴더_열기를_빼고_묶음마다_금을_긋는다() {
    use SessionRowAction::*;
    assert_eq!(row_menu(&[Rename, Pin, Reveal, Archive, Close], true), [(Rename, false), (Pin, false), (Reveal, true), (Archive, true), (Close, false)]);
    assert_eq!(row_menu(&[Rename, Pin, Reveal, Archive, Close], false), [(Rename, false), (Pin, false), (Archive, true), (Close, false)]);
    assert_eq!(row_menu(&[Reveal, Unarchive], true), [(Reveal, false), (Unarchive, true)]);
    assert_eq!(row_menu(&[Reveal, Unarchive], false), [(Unarchive, false)]);
    assert_eq!(row_menu(&[], true), []);
}

#[test]
fn 입력을_기다리거나_못_본_행만_굵게_쓴다() {
    let waiting = row("a", json!({ "indicator": "needsInput" }));
    assert!(emphasizes(&waiting, false, true));
    let open = row("a", json!({ "liveID": "a" }));
    assert!(emphasizes(&open, true, false));
    assert!(!emphasizes(&open, true, true));
    assert!(!emphasizes(&open, false, false));
    assert!(!emphasizes(&row("a", json!({})), true, false));
}

#[test]
fn 목록에_보이는_도는_세션을_자리_순으로_모은다() {
    let state = list(
        vec![row("고정", json!({ "liveID": "p" }))],
        vec![row("a", json!({ "liveID": "a" })), row("past:b", json!({}))],
        vec![row("밖", json!({ "liveID": "e" }))],
    );
    assert_eq!(listed_live_ids(&state), ["p", "a", "e"]);
}

fn summary(id: &str) -> LiveSessionSummary {
    from(json!({
        "id": id, "title": id, "target": { "kind": "repo", "label": "soguem", "directory": "/Users/dev/soguem" }, "isRunning": true,
        "phase": { "kind": "ready" }, "phaseLabel": "대기", "pendingCount": 0, "agent": "claude",
    }))
}

#[test]
fn 고른_세션이_사라지면_첫_화면을_보인다() {
    let state = LiveSessionsState { sessions: vec![summary("a")], ..LiveSessionsState::default() };
    assert_eq!(detail_of(Some(live("a")), Some(&state), None, None).key(), "live:a");
    assert!(detail_of(Some(live("b")), Some(&state), None, None) == Detail::Home);
    assert!(detail_of(Some(live("a")), None, None, None) == Detail::Home);
    assert_eq!(detail_of(None, Some(&state), None, None).key(), "home");
    assert_eq!(detail_of(Some(Selection::Worktrees), Some(&state), None, None).key(), "worktrees");
    assert_eq!(detail_of(Some(past("d1")), None, None, None).key(), "past:d1");
}

#[test]
fn 도는_세션의_브랜치는_고정과_묶음의_행에서_찾는다() {
    let state = LiveSessionsState { sessions: vec![summary("a"), summary("b"), summary("c")], ..LiveSessionsState::default() };
    let rows = list(
        vec![row("live:a", json!({ "branch": "main" }))],
        vec![row("live:b", json!({ "branch": "topic" }))],
        vec![row("live:c", json!({ "branch": "밖" }))],
    );
    let branch = |id: &str| match detail_of(Some(live(id)), Some(&state), Some(&rows), None) {
        Detail::Live { branch, .. } => branch,
        _ => panic!("도는 세션이 아닙니다"),
    };
    assert_eq!([branch("a").as_deref(), branch("b").as_deref(), branch("c").as_deref()], [Some("main"), Some("topic"), None]);
}

#[test]
fn 밖의_세션은_지금_아는_행으로_바꿔_보인다() {
    let registry = RegistryState { rows: vec![external("claude:1", Some("busy"))], pending_key: Some("claude:1".into()), ..RegistryState::default() };
    let chosen = |key: &str, registry: Option<&RegistryState>| match detail_of(Some(Selection::Registry { row: external(key, None) }), None, None, registry) {
        Detail::Registry { row, pending } => (row.status.is_some(), pending),
        _ => panic!("밖의 세션이 아닙니다"),
    };
    assert_eq!(chosen("claude:1", Some(&registry)), (true, true));
    assert_eq!(chosen("claude:2", Some(&registry)), (false, false));
    assert_eq!(chosen("claude:1", None), (false, false));
}

#[test]
fn 작업_폴더_표지는_브랜치를_붙인다() {
    assert_eq!(worktree_chip(Some("topic")), "worktree · topic");
    assert_eq!(worktree_chip(None), "worktree");
}

#[test]
fn 밖의_세션의_상태는_도는지와_시작한_때를_말한다() {
    assert_eq!(registry_state_texts(&external("a", Some("busy"))), ("Running".to_string(), None));
    assert_eq!(registry_state_texts(&external("a", Some("idle"))), ("Idle".to_string(), None));
    assert_eq!(registry_state_texts(&external("a", None)), ("Idle".to_string(), None));
    let started = ExternalSessionRow { started_at: Some(1_700_000_000_000), ..external("a", Some("busy")) };
    let (state, since) = registry_state_texts(&started);
    assert_eq!(state, "Running");
    assert!(since.as_ref().is_some_and(|since| since.starts_with(" · ") && since.len() > " · ".len()), "{since:?}");
}

#[test]
fn 찾기의_고름은_결과_안에_머문다() {
    assert_eq!([moved(0, Step::Down, 3), moved(2, Step::Down, 3), moved(0, Step::Down, 0)], [1, 2, 0]);
    assert_eq!([moved(2, Step::Up, 3), moved(0, Step::Up, 3)], [1, 0]);
}

#[test]
fn 찾은_세션의_열쇠는_에이전트로_가른다() {
    assert_eq!(hit_key(&SessionSearchHit { agent: Some(AgentKind::Agy), ..hit("a") }), "agy:a");
    assert_eq!(hit_key(&hit("a")), "claude:a");
}

#[test]
fn 덧말은_빈_것을_빼고_잇는다() {
    assert_eq!(joined_facts([Some("soguem"), Some(""), Some("찾은 글")]), "soguem · 찾은 글");
    assert_eq!(joined_facts([None, None, None]), "");
}

#[test]
fn 빈_찾기는_까닭을_말한다() {
    assert_eq!(empty_text("정렬", true), "No sessions match “정렬”.");
    assert_eq!(empty_text("  ", true), "No past sessions ran in this folder.");
    assert_eq!(empty_text("", false), "No past sessions.");
}

#[test]
fn 첫_화면의_폴더는_이름으로_거른다() {
    let state: LiveSessionsState = from(json!({
        "sessions": [], "dormant": [],
        "launchTargets": [
            { "kind": "home", "label": "홈", "directory": "/Users/dev" },
            { "kind": "repo", "label": "Soguem", "directory": "/Users/dev/soguem" },
            { "kind": "worktree", "label": "soguem · ABC-123", "directory": "/Users/dev/soguem/.worktrees/ABC-123" },
        ],
    }));
    let labels = |query: &str| found_targets(&state.launch_targets, query).into_iter().map(|target| target.label).collect::<Vec<_>>();
    assert_eq!(labels(" SOGUEM "), ["Soguem", "soguem · ABC-123"]);
    assert_eq!(labels("").len(), 3);
    assert!(labels("없음").is_empty());
}

#[test]
fn 폴더의_고름은_걸러져도_목록_안에_머문다() {
    assert_eq!([cursor_at(5, 3), cursor_at(1, 3), cursor_at(4, 0)], [2, 1, 0]);
    assert_eq!([cursor_down(0, 3), cursor_down(2, 3), cursor_down(0, 0)], [1, 2, -1]);
    assert_eq!([cursor_up(2), cursor_up(0), cursor_up(-1)], [1, 0, 0]);
}

#[test]
fn 폴더_안의_길은_뿌리를_뗀다() {
    assert_eq!(path_within("/a/b/c", "/a/b"), Some("c"));
    assert_eq!(path_within("/a/bc", "/a/b"), None);
    assert_eq!(path_within("/x", "/a/b"), None);
}

#[test]
fn 작업_폴더_정리는_지운_수와_남긴_수를_말한다() {
    assert_eq!(cleanup_notice(2, 1), "Deleted 2 worktrees and kept 1.");
    assert_eq!(cleanup_notice(1, 0), "Deleted 1 worktree.");
    let list = SessionWorktreeList { groups: vec![], removable: 3, dirty: 1 };
    assert_eq!([deletable(Some(&list), true), deletable(Some(&list), false), deletable(None, true)], [3, 2, 0]);
}

#[test]
fn 예시_화면은_주소로_켠다() {
    assert!(fixture_requested("#/session/fixture/home", ""));
    assert!(fixture_requested("", "?fixture=sessions"));
    assert!(!fixture_requested("#/session", "?fixture=usage"));
}

#[test]
fn 단축키는_명령_글쇠만_눌렀을_때_듣는다() {
    let command = ShortcutKeys { meta: true, ..ShortcutKeys::default() };
    assert_eq!(shortcut("KeyK", command, false), Some(Shortcut::Search));
    assert_eq!(shortcut("KeyN", command, false), Some(Shortcut::NewSession));
    assert_eq!(shortcut("KeyJ", command, false), None);
    assert_eq!(shortcut("KeyK", command, true), None);
    assert_eq!(shortcut("KeyK", ShortcutKeys::default(), false), None);
    for more in [ShortcutKeys { shift: true, ..command }, ShortcutKeys { ctrl: true, ..command }, ShortcutKeys { alt: true, ..command }] {
        assert_eq!(shortcut("KeyK", more, false), None);
    }
}

#[test]
fn 다른_화면이_넘긴_자리를_읽는다() {
    let search = nav_focus([("search", "정렬"), ("directory", "/a"), ("sessionID", "x")]);
    assert!(
        focus_target(&search)
            == Some(FocusTarget::Search(SessionSearchStart { query: Some("정렬".into()), directory: Some("/a".into()), directory_label: None }))
    );
    assert!(focus_target(&nav_focus([("sessionID", "x")])) == Some(FocusTarget::Select(live("x"))));
    let known = nav_focus([("pastSessionID", "d1"), ("title", "제목 d1"), ("directoryLabel", "soguem"), ("modifiedAt", "5"), ("cwd", "/a"), ("agent", "agy")]);
    let expected = SessionSearchHit { cwd: Some("/a".into()), agent: Some(AgentKind::Agy), ..hit("d1") };
    assert!(focus_target(&known) == Some(FocusTarget::Select(Selection::Past { hit: expected, archived: false })));
    let bare = SessionSearchHit { title: "d1".into(), directory_label: String::new(), modified_at: jskit::Num(0.0), ..hit("d1") };
    assert!(focus_target(&nav_focus([("pastSessionID", "d1")])) == Some(FocusTarget::Select(Selection::Past { hit: bare, archived: false })));
    assert!(focus_target(&nav_focus([("다른", "x")])).is_none());
}
