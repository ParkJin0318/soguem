use shared_protocol::*;
use shared_session::SessionSearchHit;
use ui_base::prelude::*;
use ui_kit::{InlineError, use_swap};

use crate::details::{LiveSessionDetail, PastSessionDetail, RegistrySessionDetail};
use crate::home::SessionHome;
use crate::session_actions::{ArchiveTarget, Selection, target_selection};
use crate::sessions_context::use_sessions;
use crate::worktrees::WorktreesView;

#[derive(Clone, PartialEq)]
pub enum Detail {
    Live { summary: LiveSessionSummary, branch: Option<String> },
    Worktrees,
    Registry { row: ExternalSessionRow, pending: bool },
    Past { hit: SessionSearchHit, archived: bool },
    Home,
}

impl Detail {
    pub fn key(&self) -> String {
        match self {
            Detail::Live { summary, .. } => format!("live:{}", summary.id),
            Detail::Registry { row, .. } => format!("registry:{}", row.key),
            Detail::Past { hit, .. } => format!("past:{}", hit.session_id),
            Detail::Worktrees => "worktrees".to_owned(),
            Detail::Home => "home".to_owned(),
        }
    }
}

fn branch_of(list: &SessionListState, live_id: &str) -> Option<String> {
    let key = format!("live:{live_id}");
    let mut rows = list.pinned.iter().chain(list.groups.iter().flat_map(|group| &group.rows));
    rows.find(|row| row.key == key)?.branch.clone()
}

pub fn detail_of(selection: Option<Selection>, live: Option<&LiveSessionsState>, list: Option<&SessionListState>, registry: Option<&RegistryState>) -> Detail {
    match selection {
        Some(Selection::Live { id }) => match live.and_then(|live| live.sessions.iter().find(|session| session.id == id)) {
            Some(summary) => Detail::Live { summary: summary.clone(), branch: list.and_then(|list| branch_of(list, &id)) },
            None => Detail::Home,
        },
        Some(Selection::Registry { row }) => {
            let row = registry.and_then(|registry| registry.rows.iter().find(|known| known.key == row.key)).cloned().unwrap_or(row);
            let pending = registry.is_some_and(|registry| registry.pending_key.as_ref() == Some(&row.key));
            Detail::Registry { row, pending }
        }
        Some(Selection::Past { hit, archived }) => Detail::Past { hit, archived },
        Some(Selection::Worktrees) => Detail::Worktrees,
        None => Detail::Home,
    }
}

#[component]
pub fn SessionsView(active: bool) -> Element {
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let list = use_topic::<SessionListState>(SESSIONS_LIST_TOPIC);
    let registry = use_topic::<RegistryState>(SESSIONS_REGISTRY_TOPIC);
    let sessions = use_sessions();
    let actions = sessions.actions;
    let detail = detail_of(actions.selection(), live.read().as_ref(), list.read().as_ref(), registry.read().as_ref());
    let detail_key = detail.key();
    let swap = use_swap(detail_key.clone());
    let error = actions.error().filter(|_| !(sessions.list_shown)());

    rsx! {
        for detail in [detail] {
            div { key: "{detail_key}", class: classes!("ss-detail", swap),
                if let Some(message) = error.clone() {
                    div { class: "ss-detail-error",
                        InlineError { message, on_dismiss: move |()| actions.clear_error() }
                    }
                }
                DetailBody { detail, active, list }
            }
        }
    }
}

#[component]
fn DetailBody(detail: Detail, active: bool, list: ReadSignal<Option<SessionListState>>) -> Element {
    let actions = use_sessions().actions;
    match detail {
        Detail::Live { summary, branch } => {
            let (id, archived, directory) = (summary.id.clone(), summary.id.clone(), summary.target.directory.clone());
            rsx! {
                LiveSessionDetail {
                    summary,
                    active,
                    branch,
                    on_restart: move |()| actions.start(&directory, false, false),
                    on_close: move |()| actions.close_live(&id),
                    on_archive: move |()| actions.archive(ArchiveTarget::Live(archived.clone())),
                }
            }
        }
        Detail::Worktrees => rsx! {
            WorktreesView { revision: list, on_open: move |target: SessionRowTarget| actions.set_selection(Some(target_selection(&target))) }
        },
        Detail::Registry { row, pending } => {
            let (handed, closed) = (row.clone(), row.clone());
            rsx! {
                RegistrySessionDetail {
                    row,
                    pending,
                    on_handoff: move |()| actions.handoff_external(&handed),
                    on_close: move |()| actions.close_external(&closed),
                }
            }
        }
        Detail::Past { hit, archived } => {
            let (resumed, session_id) = (hit.clone(), hit.session_id.clone());
            let restored = session_id.clone();
            rsx! {
                PastSessionDetail {
                    hit,
                    active,
                    archived,
                    on_resume: move |()| actions.resume_past(&resumed),
                    on_archive: move |()| actions.archive(ArchiveTarget::Session(session_id.clone())),
                    on_unarchive: move |()| actions.unarchive(&restored),
                }
            }
        }
        Detail::Home => rsx! { SessionHome { active } },
    }
}
