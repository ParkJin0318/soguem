use feature_sessions::{ListEntry, SessionListInput, SessionListStateKind, build_session_list};
use jskit::json;
use serde::Deserialize;
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::SessionRowTarget;
use shared_session::{SessionListView, SessionRowAction, SessionRowIndicator};

#[derive(Deserialize)]
struct Golden {
    zone: String,
    home: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    now: i64,
    entries: Vec<Entry>,
    views: Vec<Shown>,
}

#[derive(Deserialize)]
struct Shown {
    view: SessionListView,
    list: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    key: String,
    target: SessionRowTarget,
    #[serde(rename = "sessionID")]
    session_id: Option<String>,
    title: String,
    folder: Option<String>,
    branch: Option<String>,
    worktree: bool,
    state: SessionListStateKind,
    indicator: SessionRowIndicator,
    status_label: String,
    badge: i64,
    #[serde(rename = "liveID")]
    live_id: Option<String>,
    archived: bool,
    pinned_at: Option<f64>,
    created_at: f64,
    active_at: f64,
    actions: Vec<SessionRowAction>,
    directory: Option<String>,
    parent_key: Option<String>,
    agent_label: Option<String>,
}

impl From<Entry> for ListEntry {
    fn from(entry: Entry) -> Self {
        let Entry { key, target, session_id, title, folder, branch, worktree, state, indicator, status_label, badge, live_id, archived, .. } = entry;
        let Entry { pinned_at, created_at, active_at, actions, directory, parent_key, agent_label, .. } = entry;
        ListEntry {
            key,
            target,
            session_id,
            title,
            folder,
            branch,
            worktree,
            state,
            indicator,
            status_label,
            badge,
            live_id,
            archived,
            pinned_at,
            created_at,
            active_at,
            actions,
            directory,
            parent_key,
            agent_label,
        }
    }
}

#[test]
fn 세션_목록의_묶음과_차례와_날짜_경계가_원본과_글자까지_같다() {
    let golden: Golden = serde_json::from_str(include_str!("golden/session-list.json")).unwrap();
    unsafe { std::env::set_var("TZ", &golden.zone) };
    load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
    load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
    set_locale(Locale::Ko);
    for (set, case) in golden.cases.into_iter().enumerate() {
        let entries: Vec<ListEntry> = case.entries.into_iter().map(ListEntry::from).collect();
        for Shown { view, list } in case.views {
            let shown = build_session_list(SessionListInput { entries: &entries, view, home: &golden.home, now: case.now });
            assert_eq!(json::stringify(&shown), list, "{set} {view:?}");
        }
    }
}
