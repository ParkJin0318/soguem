use std::collections::HashSet;
use std::rc::Rc;

use shared_protocol::intents::SessionsListView;
use shared_protocol::*;
use shared_session::{SessionGrouping, SessionRowAction, SessionRowIndicator, SessionStatusFilter};
use ui_base::prelude::*;
use ui_base::shell;
use ui_kit::icons::{
    Archive, ArchiveRestore, ArrowDownToLine, Ellipsis, FolderGit2, FolderOpen, GitFork, MailWarning, Pencil, Pin, PinOff, Plus, Search, SquarePen, X,
};
use ui_kit::ui::{Kbd, SideNavItem, Text, TextColor, TextType};
use ui_kit::{IconButton, InlineError, Menu, MenuAlign, MenuItem, MenuTrigger, RiseScope, Size, use_fresh};

use crate::session_actions::{Selection, put, selects, target_selection};
use crate::session_list::{SessionGroupView, SessionListFilter, SessionRowView, use_collapsed_groups};
use crate::sessions_context::use_sessions;

fn action_label(action: SessionRowAction) -> Element {
    match action {
        SessionRowAction::Handoff => rsx! { ArrowDownToLine { size: 13 } {t!("Bring into app")} },
        SessionRowAction::Rename => rsx! { Pencil { size: 13 } {t!("Rename")} },
        SessionRowAction::Pin => rsx! { Pin { size: 13 } {t!("Pin")} },
        SessionRowAction::Unpin => rsx! { PinOff { size: 13 } {t!("Unpin")} },
        SessionRowAction::MarkUnread => rsx! { MailWarning { size: 13 } {t!("Mark as unread")} },
        SessionRowAction::Fork => rsx! { GitFork { size: 13 } {tc!("sessions", "Fork into a new session")} },
        SessionRowAction::Reveal => rsx! { FolderOpen { size: 13 } {t!("Show in Finder")} },
        SessionRowAction::Archive => rsx! { Archive { size: 13 } {t!("Archive")} },
        SessionRowAction::Unarchive => rsx! { ArchiveRestore { size: 13 } {t!("Unarchive")} },
        SessionRowAction::Close => rsx! { X { size: 13 } {t!("Close")} },
    }
}

pub fn row_menu(actions: &[SessionRowAction], can_reveal: bool) -> Vec<(SessionRowAction, bool)> {
    let shown = actions.iter().copied().filter(|action| *action != SessionRowAction::Reveal || can_reveal);
    let starts_group = |action| matches!(action, SessionRowAction::Reveal | SessionRowAction::Archive | SessionRowAction::Unarchive);
    shown.enumerate().map(|(index, action)| (action, index > 0 && starts_group(action))).collect()
}

pub fn emphasizes(row: &SessionListRow, unseen: bool, selected: bool) -> bool {
    row.indicator == SessionRowIndicator::NeedsInput || (row.live_id.is_some() && unseen && !selected)
}

fn listed(list: &SessionListState) -> impl Iterator<Item = &SessionListRow> {
    let grouped = list.groups.iter().flat_map(|group| &group.rows);
    list.pinned.iter().chain(grouped).chain(list.elsewhere.iter().flatten())
}

pub fn listed_live_ids(list: &SessionListState) -> Vec<String> {
    listed(list).filter_map(|row| row.live_id.clone()).collect()
}

#[component]
pub fn SessionSidebarActions(current: bool) -> Element {
    let actions = use_sessions().actions;
    let is_selected = current && actions.selection().is_none();
    rsx! {
        SideNavItem {
            label: t!("New session"),
            icon: rsx! { SquarePen { size: 16, "aria-hidden": "true" } },
            is_selected,
            on_click: move |_| actions.show(None),
            end_content: rsx! { Kbd { keys: "⌘N" } },
        }
    }
}

#[component]
fn SidebarRow(row: SessionListRow, selection: Option<Selection>, unseen: bool, fresh: bool) -> Element {
    let actions = use_sessions().actions;
    let selected = selects(selection.as_ref(), &row.target);
    let renaming = matches!(row.target, SessionRowTarget::Live { .. }) && actions.renaming_key().as_ref() == Some(&row.key);
    let can_reveal = row.directory.is_some() && shell::bridge().is_some();
    let row = Rc::new(row);
    let menu: Vec<MenuItem> = row_menu(&row.actions, can_reveal)
        .into_iter()
        .map(|(action, divider)| {
            let row = row.clone();
            MenuItem::new(action_label(action), move || actions.run_row_action(&row, action)).divider(divider)
        })
        .collect();
    let (committed, cancelled) = (row.clone(), row.clone());
    let target = row.target.clone();
    rsx! {
        SessionRowView {
            title: row.title.clone(),
            meta: row.meta.clone(),
            worktree: row.worktree == Some(true),
            indicator: row.indicator,
            status_label: row.status_label.clone(),
            badge: row.badge,
            emphasized: emphasizes(&row, unseen, selected),
            dim: row.archived == Some(true),
            nested: row.parent_key.is_some(),
            selected,
            fresh,
            menu,
            on_select: move |()| actions.show(Some(target_selection(&target))),
            renaming,
            on_commit: move |title| actions.finish_rename(&committed, Some(title)),
            on_cancel: move |()| actions.finish_rename(&cancelled, None),
        }
    }
}

#[component]
fn SidebarGroup(group: SessionListGroup, headless: bool, folds: StoredSet, group_keys: Vec<String>, children: Element) -> Element {
    let actions = use_sessions().actions;
    let key = group.key.clone();
    let directory = group.directory.clone();
    let start_here = use_callback(move |()| {
        if let Some(directory) = &directory {
            actions.start(directory, actions.worktree(), false);
        }
    });
    let has_directory = group.directory.is_some();
    let archivable = group.archivable;

    let mut menu = Vec::new();
    if has_directory {
        menu.push(MenuItem::new(rsx! { Plus { size: 13 } {t!("New session")} }, move || start_here.call(())));
    }
    let (closing, opening) = (group_keys.clone(), group_keys);
    menu.push(MenuItem::new(t!("Collapse all"), move || folds.set_all(&closing, true)).divider(true));
    menu.push(MenuItem::new(t!("Expand all"), move || folds.set_all(&opening, false)));
    if archivable > 0 {
        let label = rsx! { Archive { size: 13 } {t!("Archive all ({archivable})", archivable = archivable)} };
        let group = group.clone();
        menu.push(MenuItem::new(label, move || actions.archive_group(&group)).divider(true));
    }

    rsx! {
        SessionGroupView {
            collapsed: folds.has(&key),
            on_toggle: move |()| folds.toggle(&key),
            group,
            headless,
            menu,
            on_new: has_directory.then_some(start_here),
            {children}
        }
    }
}

#[component]
pub fn SessionSidebar(current: bool) -> Element {
    let sessions = use_sessions();
    let actions = sessions.actions;
    use_mount(move || {
        put(sessions.list_shown, true);
        move || put(sessions.list_shown, false)
    });
    let list = use_topic::<SessionListState>(SESSIONS_LIST_TOPIC);
    let attention = use_topic::<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC);
    let folds = use_collapsed_groups();
    let selection = actions.selection().filter(|_| current);

    let list = list.read();
    let list = list.as_ref();
    let attention = attention.read();
    let unseen: HashSet<&str> = attention.iter().flat_map(|state| &state.unseen).map(String::as_str).collect();
    let live_ids = list.map(listed_live_ids).unwrap_or_default();
    let fresh = use_fresh(&live_ids, &list.map(|list| jskit::json::stringify(&list.view)).unwrap_or_default());

    let change_view = use_callback(move |args: SessionsListViewArgs| actions.settle(actions.ask::<SessionsListView>(args, None), |()| {}));

    let rows = |rows: &[SessionListRow]| -> Element {
        rsx! {
            for row in rows.iter() {
                SidebarRow {
                    key: "{row.key}",
                    row: row.clone(),
                    selection: selection.clone(),
                    unseen: row.live_id.as_deref().is_some_and(|id| unseen.contains(id)),
                    fresh: row.live_id.as_ref().is_some_and(|id| fresh.contains(id)),
                }
            }
        }
    };
    let section = |key: &'static str, title: String, shown: &[SessionListRow]| -> Element {
        rsx! {
            SessionGroupView {
                group: SessionListGroup { key: key.to_owned(), title, rows: shown.to_vec(), ..Default::default() },
                headless: false,
                collapsed: folds.has(key),
                on_toggle: move |()| folds.toggle(key),
                menu: Vec::new(),
                {rows(shown)}
            }
        }
    };
    let group_keys: Vec<String> = list.iter().flat_map(|list| &list.groups).map(|group| group.key.clone()).collect();
    let manage_items = vec![MenuItem::new(rsx! { FolderGit2 { size: 13 } {t!("Manage worktrees")} }, move || actions.show(Some(Selection::Worktrees)))];

    rsx! {
        div { class: "ss-side",
            div { class: "ss-side-head",
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ss-side-title", {t!("Sessions")} }
                span { class: "ss-side-tools",
                    IconButton {
                        size: Size::Xs,
                        label: t!("Search past sessions (⌘K)"),
                        on_click: move |_| sessions.open_search.call(()),
                        Search { size: 12 }
                    }
                    if let Some(list) = list {
                        SessionListFilter {
                            list: list.clone(),
                            on_change: move |view| change_view.call(SessionsListViewArgs { view: Some(view), reset: None }),
                            on_reset: move |()| change_view.call(SessionsListViewArgs { view: None, reset: Some(true) }),
                        }
                    }
                    Menu {
                        align: MenuAlign::Right,
                        items: manage_items,
                        trigger: move |menu: MenuTrigger| rsx! {
                            IconButton { size: Size::Xs, label: t!("Manage sessions"), on_click: move |_| menu.open.call(()), Ellipsis { size: 12 } }
                        },
                    }
                }
            }
            if let Some(message) = actions.error() {
                div { class: "ss-side-error",
                    InlineError { message, on_dismiss: move |()| actions.clear_error() }
                }
            }
            div { class: "ss-session-list", role: "listbox", "aria-label": t!("Sessions"),
                RiseScope {
                    if let Some(list) = list {
                        if !list.pinned.is_empty() {
                            {section("pinned", tc!("sessions", "Pinned"), &list.pinned)}
                        }
                        if listed(list).next().is_none() {
                            Text { r#as: "p", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "ss-side-empty",
                                if list.view.status == SessionStatusFilter::Archived {
                                    {t!("No archived sessions.")}
                                } else {
                                    {t!("No sessions. Start a new session.")}
                                }
                            }
                        } else {
                            for group in list.groups.iter() {
                                SidebarGroup {
                                    key: "{group.key}",
                                    group: group.clone(),
                                    headless: list.view.group_by == SessionGrouping::None,
                                    folds,
                                    group_keys: group_keys.clone(),
                                    {rows(&group.rows)}
                                }
                            }
                        }
                        if let Some(elsewhere) = list.elsewhere.as_ref().filter(|rows| !rows.is_empty()) {
                            {section("elsewhere", t!("Running elsewhere"), elsewhere)}
                        }
                    }
                }
            }
        }
    }
}
