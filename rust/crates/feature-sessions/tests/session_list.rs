mod support;

use std::sync::LazyLock;

use feature_sessions::{ListEntry, SessionListInput, SessionListStateKind, build_session_list};
use jskit::time;
use shared_protocol::{SessionListRow, SessionListState, SessionRowTarget};
use shared_session::{DEFAULT_SESSION_LIST_VIEW, SessionGrouping, SessionListView, SessionRowAction, SessionRowIndicator, SessionSort, SessionStatusFilter};
use support::korean;

const HOME: &str = "/Users/dev";
const HOUR: i64 = 3_600_000;
static NOW: LazyLock<i64> = LazyLock::new(|| time::from_local(2026, 10, 19, 15, 0, 0).unwrap());

fn ago(hours: i64) -> f64 {
    (*NOW - hours * HOUR) as f64
}

fn at_home(path: &str) -> Option<String> {
    Some(format!("{HOME}/{path}"))
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

fn entry(key: &str) -> ListEntry {
    ListEntry {
        key: key.to_owned(),
        target: SessionRowTarget::Live { id: key.to_owned() },
        session_id: None,
        title: key.to_owned(),
        folder: at_home("soguem"),
        branch: None,
        worktree: false,
        state: SessionListStateKind::Review,
        indicator: SessionRowIndicator::None,
        status_label: "대기".to_owned(),
        badge: 0,
        live_id: None,
        archived: false,
        pinned_at: None,
        created_at: ago(10),
        active_at: ago(1),
        actions: vec![SessionRowAction::Rename, SessionRowAction::Archive, SessionRowAction::Close],
        directory: None,
        parent_key: None,
        agent_label: None,
    }
}

fn view() -> SessionListView {
    DEFAULT_SESSION_LIST_VIEW
}

fn build(entries: &[ListEntry], view: SessionListView) -> SessionListState {
    korean();
    build_session_list(SessionListInput { entries, view, home: HOME, now: *NOW })
}

fn keys(rows: &[SessionListRow]) -> Vec<&str> {
    rows.iter().map(|row| row.key.as_str()).collect()
}

fn titles(list: &SessionListState) -> Vec<&str> {
    list.groups.iter().map(|group| group.title.as_str()).collect()
}

fn all_keys(list: &SessionListState) -> Vec<&str> {
    list.groups.iter().flat_map(|group| keys(&group.rows)).collect()
}

fn parents(rows: &[SessionListRow]) -> Vec<(&str, Option<&str>)> {
    rows.iter().map(|row| (row.key.as_str(), row.parent_key.as_deref())).collect()
}

fn lines(rows: &[SessionListRow]) -> Vec<(&str, Option<&str>, Option<&str>)> {
    rows.iter().map(|row| (row.key.as_str(), row.parent_key.as_deref(), row.meta.as_deref())).collect()
}

#[test]
fn 원본_레포마다_한_묶음_묶음은_가장_최근_활동_순_묶음_안도_최근_활동_순이다() {
    let list = build(
        &[
            ListEntry { active_at: ago(3), ..entry("a") },
            ListEntry { folder: at_home("meeting"), active_at: ago(2), ..entry("b") },
            ListEntry { active_at: ago(1), ..entry("c") },
        ],
        view(),
    );
    let groups: Vec<_> = list.groups.iter().map(|group| (group.key.as_str(), group.title.as_str(), group.directory.as_deref(), keys(&group.rows))).collect();
    assert_eq!(
        groups,
        [
            ("folder:/Users/dev/soguem", "soguem", Some("/Users/dev/soguem"), vec!["c", "a"]),
            ("folder:/Users/dev/meeting", "meeting", Some("/Users/dev/meeting"), vec!["b"]),
        ]
    );
    assert!(!list.filtered);
}

#[test]
fn 폴더_안에서는_둘째_줄에_폴더를_싣지_않는다_브랜치만_worktree_의_분리된_head_는_worktree() {
    let list = build(
        &[ListEntry { branch: some("ABC-1/sort"), worktree: true, ..entry("task") }, ListEntry { worktree: true, ..entry("wt") }, entry("plain")],
        view(),
    );
    let row = |key: &str| list.groups[0].rows.iter().find(|row| row.key == key).unwrap();
    assert_eq!(row("task").meta.as_deref(), Some("ABC-1/sort"));
    assert_eq!(row("task").branch.as_deref(), Some("ABC-1/sort"));
    assert_eq!(row("wt").meta.as_deref(), Some("worktree"));
    assert_eq!(serde_json::to_value(row("wt")).unwrap()["worktree"], true);
    assert_eq!(row("plain").meta, None);
}

#[test]
fn 이름이_겹치는_폴더는_물결_경로로_가르고_홈은_홈_폴더를_모르는_세션은_끝의_폴더_없음() {
    let list = build(
        &[
            ListEntry { folder: at_home("work/app"), active_at: ago(4), ..entry("a") },
            ListEntry { folder: at_home("side/app"), active_at: ago(3), ..entry("b") },
            ListEntry { folder: some(HOME), active_at: ago(2), ..entry("c") },
            ListEntry { folder: None, active_at: ago(0), ..entry("d") },
        ],
        view(),
    );
    assert_eq!(titles(&list), ["홈", "~/side/app", "~/work/app", "폴더 없음"]);
    assert_eq!(list.groups.last().unwrap().directory, None);
}

#[test]
fn 이름순이면_묶음도_이름순이다() {
    let list = build(
        &[
            ListEntry { folder: at_home("zeta"), title: "가".to_owned(), active_at: ago(0), ..entry("z") },
            ListEntry { folder: at_home("alpha"), title: "나".to_owned(), active_at: ago(5), ..entry("a") },
        ],
        SessionListView { sort_by: SessionSort::Name, ..view() },
    );
    assert_eq!(titles(&list), ["alpha", "zeta"]);
    assert!(list.filtered);
}

#[test]
fn 모두_보관의_수는_보관할_수_있는_행만_센다() {
    let list = build(&[entry("a"), ListEntry { actions: vec![SessionRowAction::Reveal, SessionRowAction::Close], ..entry("unrecorded") }], view());
    assert_eq!(list.groups[0].archivable, 1);
}

#[test]
fn 고정한_세션은_고정한_차례로_위에_서고_최근에는_다시_나오지_않는다_고정_묶음의_둘째_줄은_폴더를_싣는다() {
    let list = build(
        &[ListEntry { pinned_at: Some(ago(1)), branch: some("main"), ..entry("late") }, ListEntry { pinned_at: Some(ago(2)), ..entry("early") }, entry("free")],
        view(),
    );
    let pinned: Vec<_> = list.pinned.iter().map(|row| (row.key.as_str(), row.meta.as_deref())).collect();
    assert_eq!(pinned, [("early", Some("soguem")), ("late", Some("main · soguem"))]);
    assert_eq!(all_keys(&list), ["free"]);
}

#[test]
fn 활성은_보관된_것을_빼고_보관됨은_보관된_것만_전체는_다() {
    let entries = [entry("on"), ListEntry { archived: true, actions: vec![SessionRowAction::Reveal, SessionRowAction::Unarchive], ..entry("off") }];
    let shown = |status: SessionStatusFilter| build(&entries, SessionListView { status, ..view() });
    assert_eq!(all_keys(&build(&entries, view())), ["on"]);
    assert_eq!(all_keys(&shown(SessionStatusFilter::Archived)), ["off"]);
    let all = shown(SessionStatusFilter::All);
    let mut sorted = all_keys(&all);
    sorted.sort_unstable();
    assert_eq!(sorted, ["off", "on"]);
    let off = all.groups[0].rows.iter().find(|row| row.key == "off").unwrap();
    assert_eq!(serde_json::to_value(off).unwrap()["archived"], true);
}

#[test]
fn 날짜는_마지막_활동일로_오늘_어제_요일_이전_둘째_줄에는_폴더를_싣는다() {
    let list = build(
        &[
            ListEntry { active_at: ago(1), ..entry("today") },
            ListEntry { active_at: ago(24), ..entry("yesterday") },
            ListEntry { active_at: ago(4 * 24), ..entry("thursday") },
            ListEntry { active_at: ago(30 * 24), ..entry("old") },
        ],
        SessionListView { group_by: SessionGrouping::Date, ..view() },
    );
    assert_eq!(titles(&list), ["오늘", "어제", "목요일", "이전"]);
    assert_eq!(list.groups[0].rows[0].meta.as_deref(), Some("soguem"));
    assert_eq!(list.groups[0].directory, None);
}

#[test]
fn 상태는_입력_필요_검토_대기_작업_중_완료_차례다() {
    let list = build(
        &[
            ListEntry { state: SessionListStateKind::Done, ..entry("done") },
            ListEntry { state: SessionListStateKind::Working, ..entry("working") },
            ListEntry { state: SessionListStateKind::NeedsInput, ..entry("needs") },
            ListEntry { state: SessionListStateKind::Review, ..entry("review") },
        ],
        SessionListView { group_by: SessionGrouping::State, ..view() },
    );
    let groups: Vec<_> = list.groups.iter().map(|group| (group.title.as_str(), keys(&group.rows))).collect();
    assert_eq!(groups, [("입력 필요", vec!["needs"]), ("검토 대기", vec!["review"]), ("작업 중", vec!["working"]), ("완료", vec!["done"])]);
}

#[test]
fn 없음은_이름_없는_묶음_하나다_만든_날_순이면_최근에_만든_것이_위() {
    let list = build(
        &[ListEntry { created_at: ago(9), active_at: ago(0), ..entry("old") }, ListEntry { created_at: ago(1), active_at: ago(5), ..entry("new") }],
        SessionListView { group_by: SessionGrouping::None, sort_by: SessionSort::Created, ..view() },
    );
    assert_eq!(list.groups.len(), 1);
    assert_eq!((list.groups[0].key.as_str(), list.groups[0].title.as_str()), ("all", ""));
    assert_eq!(keys(&list.groups[0].rows), ["new", "old"]);
}

#[test]
fn 일꾼은_맡긴_세션의_행_바로_아래에_맡긴_차례로_선다_묶음과_자리는_맡긴_세션을_따르고_둘째_줄에_에이전트가_붙는다() {
    let list = build(
        &[
            ListEntry { active_at: ago(5), ..entry("parent") },
            ListEntry { active_at: ago(1), ..entry("other") },
            ListEntry {
                parent_key: some("parent"),
                agent_label: some("Antigravity"),
                created_at: ago(1),
                active_at: ago(0),
                folder: at_home("elsewhere"),
                ..entry("late")
            },
            ListEntry { parent_key: some("parent"), agent_label: some("Claude"), created_at: ago(2), branch: some("main"), ..entry("early") },
        ],
        view(),
    );
    assert_eq!(list.groups.len(), 1);
    assert_eq!(
        lines(&list.groups[0].rows),
        [("other", None, None), ("parent", None, None), ("early", Some("parent"), Some("Claude · main")), ("late", Some("parent"), Some("Antigravity")),]
    );
    assert_eq!(list.groups[0].archivable, 4);
}

#[test]
fn 맡긴_세션이_목록에_없으면_여느_행이고_고정한_일꾼은_고정_묶음에_따로_선다_고정한_세션의_일꾼은_그_아래에_선다() {
    let orphan = build(&[ListEntry { parent_key: some("gone"), agent_label: some("Claude"), ..entry("worker") }, entry("plain")], view());
    assert_eq!(lines(&orphan.groups[0].rows), [("plain", None, None), ("worker", None, None)]);
    let filtered = build(&[ListEntry { archived: true, ..entry("parent") }, ListEntry { parent_key: some("parent"), ..entry("worker") }], view());
    assert_eq!(parents(&filtered.groups[0].rows), [("worker", None)]);
    let pinned = build(
        &[
            ListEntry { pinned_at: Some(ago(2)), ..entry("parent") },
            ListEntry { parent_key: some("parent"), agent_label: some("Claude"), ..entry("child") },
            entry("free"),
            ListEntry { parent_key: some("free"), pinned_at: Some(ago(1)), ..entry("pinnedChild") },
        ],
        view(),
    );
    assert_eq!(parents(&pinned.pinned), [("parent", None), ("child", Some("parent")), ("pinnedChild", None)]);
    assert_eq!(keys(&pinned.groups[0].rows), ["free"]);
}
