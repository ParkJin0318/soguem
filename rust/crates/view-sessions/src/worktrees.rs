use shared_protocol::intents::{SessionsWorktreeRemove, SessionsWorktrees, SessionsWorktreesCleanup};
use shared_protocol::*;
use ui_base::prelude::*;
use ui_base::shell;
use ui_kit::icons::{Brush, FolderOpen, GitBranch, Trash2};
use ui_kit::ui::{CheckboxInput, ControlSize, Item, ItemDensity, Text, TextColor, TextType, TextWeight};
use ui_kit::{Button, ButtonVariant, Chip, ConfirmDialog, Dialog, Empty, IconButton, InlineError, RiseScope, Size, Spinner};
use ui_session::tilde_path;

use crate::session_actions::{ask, put};
use crate::session_head::{HeadTitle, SessionHead};

fn owner_state(state: SessionWorktreeOwnerState) -> String {
    match state {
        SessionWorktreeOwnerState::Open => t!("Open session"),
        SessionWorktreeOwnerState::Dormant => t!("Session from a previous run"),
        SessionWorktreeOwnerState::Archived => t!("Archived session"),
    }
}

pub fn path_within<'a>(path: &'a str, directory: &str) -> Option<&'a str> {
    path.strip_prefix(directory)?.strip_prefix('/')
}

pub fn cleanup_notice(removed: i64, kept: i64) -> String {
    if kept > 0 {
        t!("Deleted {removed, plural, one {# worktree} other {# worktrees}} and kept {kept}.", removed = removed, kept = kept)
    } else {
        t!("Deleted {removed, plural, one {# worktree} other {# worktrees}}.", removed = removed)
    }
}

pub fn deletable(list: Option<&SessionWorktreeList>, include_dirty: bool) -> i64 {
    list.map_or(0, |list| if include_dirty { list.removable } else { list.removable - list.dirty })
}

#[derive(Clone, PartialEq)]
struct Confirming {
    path: String,
    message: String,
}

#[component]
pub fn WorktreesView(revision: ReadSignal<Option<SessionListState>>, on_open: EventHandler<SessionRowTarget>) -> Element {
    let intents = use_intent();
    let query = use_query_with::<SessionWorktreeList>(SessionsWorktrees::NAME, Some(NoArgs {}), revision.cloned());
    let error = use_signal(|| None::<String>);
    let confirming = use_signal(|| None::<Confirming>);
    let cleaning = use_signal(|| false);
    let include_dirty = use_signal(|| false);
    let notice = use_signal(|| None::<String>);
    let fail = use_callback(move |failure: jskit::Error| put(error, Some(error_message(failure))));

    let remove = use_callback(move |(path, discard): (String, bool)| {
        put(error, None);
        let args = SessionsWorktreeRemoveArgs { path: path.clone(), discard: discard.then_some(true) };
        let reply = ask::<SessionsWorktreeRemove>(intents, args, Some(&format!("sessions.worktree.remove:{path}")));
        spawn(async move {
            match reply.await {
                Ok(Some(SessionCloseConfirmation { confirmation })) => put(confirming, Some(Confirming { path, message: confirmation })),
                Ok(None) => query.refetch(),
                Err(failure) => fail.call(failure),
            }
        });
    });
    let cleanup = use_callback(move |()| {
        put(error, None);
        put(cleaning, false);
        let args = SessionsWorktreesCleanupArgs { include_dirty: *include_dirty.peek() };
        let reply = ask::<SessionsWorktreesCleanup>(intents, args, Some(SessionsWorktreesCleanup::NAME));
        spawn(async move {
            match reply.await {
                Ok(SessionsWorktreesCleanupReply { removed, kept }) => {
                    put(notice, Some(cleanup_notice(removed, kept)));
                    query.refetch();
                }
                Err(failure) => fail.call(failure),
            }
        });
    });
    let reveal = use_callback(move |path: String| {
        if let Some(Err(failure)) = shell::bridge().map(|shell| shell.reveal_path(&path)) {
            fail.call(failure);
        }
    });

    let list = query.data();
    let removable = list.as_ref().map_or(0, |list| list.removable);
    let dirty = list.as_ref().map_or(0, |list| list.dirty);
    let count = deletable(list.as_ref(), include_dirty());
    let known = list.is_some();
    let groups = list.map(|list| list.groups).unwrap_or_default();
    let has_shell = shell::bridge().is_some();

    rsx! {
        SessionHead {
            title: rsx! { HeadTitle { "worktree" } },
            tools_label: t!("Worktree actions"),
            sub: rsx! { span { class: "caption truncate", {t!("Repo copies opened as worktrees from the Sessions tab")} } },
            meta: query.loading().then(|| rsx! { Spinner { size: 12 } }),
            tools: rsx! {
                Button {
                    size: Size::Sm,
                    disabled: removable == 0,
                    on_click: move |_| {
                        put(include_dirty, false);
                        put(cleaning, true);
                    },
                    Brush { size: 16 }
                    {t!("Clean up…")}
                }
            },
        }
        div { class: "scroll",
            div { class: "readable ss-manage",
                RiseScope {
                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary,
                        {t!("When you archive or close a session, its worktree is deleted too if it has no changes. The conversation stays.")}
                    }
                    if let Some(message) = error() {
                        InlineError { message, on_dismiss: move |()| put(error, None) }
                    }
                    if let Some(message) = query.error() {
                        InlineError { message, on_retry: move |()| query.refetch() }
                    }
                    if let Some(notice) = notice() {
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, role: "status", {notice} }
                    }
                    if known && groups.is_empty() {
                        Empty {
                            title: t!("No worktrees."),
                            hint: t!("Turn on “Start in worktree” in the new session menu to open a repo copy for each session."),
                        }
                    }
                    for group in groups {
                        section { key: "{group.directory}", class: "ss-manage-group",
                            div { class: "ss-manage-group-head",
                                Text { r#type: TextType::Label, weight: TextWeight::Medium, max_lines: 1, {group.title} }
                                span { class: "caption truncate ss-truncate-head", bdi { {tilde_path(&group.directory)} } }
                            }
                            div { class: "ss-manage-rows", role: "list",
                                for worktree in group.worktrees {
                                    WorktreeItem {
                                        key: "{worktree.path}",
                                        directory: group.directory.clone(),
                                        worktree,
                                        has_shell,
                                        on_open,
                                        on_reveal: reveal,
                                        on_remove: move |path| remove.call((path, false)),
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        ConfirmDialog {
            open: confirming.read().is_some(),
            title: t!("Delete worktree with changes"),
            message: confirming().map(|asked| rsx! { {asked.message} }),
            confirm_label: t!("Delete anyway"),
            danger: true,
            on_confirm: {
                let asked = confirming();
                move |()| {
                    if let Some(asked) = &asked {
                        remove.call((asked.path.clone(), true));
                    }
                }
            },
            on_close: move |()| put(confirming, None),
        }
        Dialog {
            open: cleaning(),
            on_close: move |()| put(cleaning, false),
            title: t!("Clean up worktrees"),
            actions: rsx! {
                Button { on_click: move |_| put(cleaning, false), {t!("Cancel")} }
                Button {
                    variant: if include_dirty() { ButtonVariant::Danger } else { ButtonVariant::Primary },
                    on_click: move |_| cleanup.call(()),
                    {t!("Delete {removable, plural, one {# worktree} other {# worktrees}}", removable = count)}
                }
            },
            Text { r#as: "div", color: TextColor::Secondary,
                {t!("Deletes worktrees that no open session uses. Sessions and conversations stay, and commits on their branches stay in the original repo.")}
            }
            if dirty > 0 {
                CheckboxInput {
                    size: ControlSize::Sm,
                    value: include_dirty(),
                    on_change: move |checked| put(include_dirty, checked),
                    label: t!("Also delete {dirty, plural, one {# worktree} other {# worktrees}} with unsaved work", dirty = dirty),
                    description: rsx! { {t!("Those changes will be lost.")} },
                }
            }
        }
    }
}

#[component]
fn WorktreeItem(
    directory: String,
    worktree: SessionWorktreeRow,
    has_shell: bool,
    on_open: EventHandler<SessionRowTarget>,
    on_reveal: EventHandler<String>,
    on_remove: EventHandler<String>,
) -> Element {
    let path = worktree.path.clone();
    let shown = path_within(&path, &directory).map_or_else(|| tilde_path(&path), str::to_owned);
    let created = worktree.created_at.map(|created_at| t!(" · created {createdAt}", createdAt = long_day_time_text(created_at)));
    let locked = worktree.locked.is_some();
    let (revealed, removed) = (path.clone(), path.clone());
    rsx! {
        Item {
            r#as: "div",
            role: "listitem",
            density: ItemDensity::Compact,
            class: "ss-manage-row",
            label: rsx! {
                span { class: "ss-worktree-label",
                    Chip { GitBranch { size: 12 } {worktree.branch.unwrap_or_else(|| t!("Detached HEAD"))} }
                    span { class: "truncate caption", title: path, bdi { {shown} } }
                }
            },
            description: rsx! {
                span { class: "ss-worktree-facts",
                    span { class: "truncate",
                        if let Some(owner) = worktree.owner {
                            button {
                                r#type: "button",
                                class: "ss-worktree-owner",
                                onclick: move |_| on_open.call(owner.target.clone()),
                                {owner_state(owner.state)}
                                " · "
                                {owner.title.clone()}
                            }
                        } else {
                            {t!("No session using it")}
                        }
                        {created}
                    }
                    if let Some(unsaved) = worktree.unsaved {
                        span { class: "ss-worktree-unsaved", {unsaved} }
                    }
                }
            },
            end_content: rsx! {
                span { class: "ss-manage-actions",
                    if has_shell {
                        IconButton { label: t!("Show in Finder"), on_click: move |_| on_reveal.call(revealed.clone()), FolderOpen { size: 16 } }
                    }
                    IconButton {
                        label: worktree.locked.unwrap_or_else(|| t!("Delete")),
                        disabled: locked,
                        on_click: move |_| on_remove.call(removed.clone()),
                        Trash2 { size: 16 }
                    }
                }
            },
        }
    }
}
