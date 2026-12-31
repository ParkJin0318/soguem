use shared_protocol::intents::{SessionRename, SessionResume, SessionSubmit, SessionsClose};
use shared_protocol::*;
use shared_session::{SessionHistoryEntry, SessionSearchHit, agent_label, task_progress_label};
use ui_base::prelude::*;
use ui_kit::icons::{Archive, ArchiveRestore, ArrowDownToLine, Ellipsis, GitBranch, ListChecks, SquarePen, Terminal, X};
use ui_kit::ui::{Banner, BannerContainer, BannerStatus, Card, CrossAlign, HStack, SpacingStep, Text, TextColor, TextType, TextWeight, VStack};
use ui_kit::{Button, ButtonVariant, Chip, IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, Size};
use ui_session::{ReviewToggle, SessionPanelToggles, SessionWorkspace, SideChatToggle, TasksToggle, conversation_model, tilde_path, use_session};

use crate::past_transcript::PastTranscript;
use crate::session_head::{HeadPath, HeadTitle, SessionHead};
use crate::sessions_context::use_sessions;

pub fn worktree_chip(branch: Option<&str>) -> String {
    branch.map_or_else(|| "worktree".to_owned(), |branch| format!("worktree · {branch}"))
}

#[component]
fn ProcessLabel(pid: i64) -> Element {
    rsx! {
        "PID "
        {pid.to_string()}
    }
}

#[component]
fn TitleField(initial: String, on_commit: EventHandler<String>, on_close: EventHandler<()>) -> Element {
    let mut draft = use_signal(move || initial);
    let input = use_element();
    use_mount(move || input.focus());
    rsx! {
        input {
            class: "ss-title-input",
            placeholder: t!("Session title"),
            "aria-label": t!("Session title"),
            value: draft(),
            spellcheck: "false",
            onmounted: input.mount(),
            oninput: move |event| draft.set(event.value()),
            onblur: move |_| on_close.call(()),
            onkeydown: move |event| {
                if event.is_composing() {
                    return;
                }
                match event.key() {
                    Key::Escape => on_close.call(()),
                    Key::Enter => {
                        let title = draft.peek().trim().to_owned();
                        on_close.call(());
                        on_commit.call(title);
                    }
                    _ => {}
                }
            },
        }
    }
}

#[component]
pub fn LiveSessionDetail(
    summary: LiveSessionSummary,
    active: bool,
    on_restart: EventHandler<()>,
    on_close: EventHandler<()>,
    on_archive: EventHandler<()>,
    branch: Option<String>,
) -> Element {
    let session = use_session(&summary.id);
    let actions = use_sessions().actions;
    let mut renaming = use_signal(|| false);
    let head = session.head.clone();
    let title = head.as_ref().map_or_else(|| summary.title.clone(), |head| head.title.clone());
    let session_id = head.as_ref().and_then(|head| head.status.session_id.clone());
    let running = if head.is_some() { session.is_running } else { summary.is_running };
    let agent = head.as_ref().map_or(summary.agent, |head| head.agent);
    let has_session = session_id.is_some();
    let can_clear = session.is_running;

    let cwd = head.as_ref().and_then(|head| head.status.cwd.clone()).unwrap_or_else(|| summary.target.directory.clone());
    let resume = {
        let (id, title) = (summary.id.clone(), title.clone());
        use_callback(move |()| {
            let Some(session_id) = session_id.clone() else { return };
            let id = id.clone();
            let entry = SessionHistoryEntry { session_id, title: title.clone(), cwd: cwd.clone(), agent, updated_at: None };
            let resumed = actions.ask::<SessionResume>(SessionResumeArgs { id: id.clone(), entry }, Some(&format!("session.resume:{id}")));
            actions.settle(resumed, move |()| {
                let key = format!("sessions.close:{id}");
                actions.settle(actions.ask::<SessionsClose>(SessionsCloseArgs { id, discard_worktree: None }, Some(&key)), |_| {});
            });
        })
    };
    let live_id = summary.id.clone();
    let clear = use_callback(move |()| {
        let args = SessionSubmitArgs { id: live_id.clone(), text: "/clear".to_owned(), ..Default::default() };
        actions.settle(actions.ask::<SessionSubmit>(args, None), |_| {});
    });
    let live_id = summary.id.clone();
    let rename = use_callback(move |title: String| {
        actions.settle(actions.ask::<SessionRename>(SessionRenameArgs { id: live_id.clone(), title }, None), |()| {});
    });

    let progress = head.as_ref().and_then(|head| task_progress_label(&conversation_model(head, &session.items)));
    let facts = progress.map(|progress| {
        rsx! {
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "ss-detail-meta", ListChecks { size: 12 } {progress} }
        }
    });
    let directory = summary.target.directory.clone();
    let worktree_of = summary.target.worktree_of.clone();
    let home = tilde_path(worktree_of.as_deref().unwrap_or(&directory));
    let chip = match (&worktree_of, &branch) {
        (Some(_), branch) => rsx! {
            span { class: "ss-detail-chip", title: tilde_path(&directory),
                Chip { GitBranch { size: 12 } {worktree_chip(branch.as_deref())} }
            }
        },
        (None, Some(branch)) => rsx! {
            span { class: "ss-detail-chip", Chip { GitBranch { size: 12 } {branch.clone()} } }
        },
        (None, None) => rsx! {},
    };
    let shown_title = if renaming() {
        rsx! {
            TitleField { initial: title, on_commit: rename, on_close: move |()| renaming.set(false) }
        }
    } else {
        rsx! {
            HeadTitle { title: t!("Double-click to rename"), on_double_click: move |_| renaming.set(true), {title} }
        }
    };
    let menu = vec![
        MenuItem::new(rsx! { SquarePen { size: 13 } {t!("New session in the same folder")} }, move || clear.call(())).disabled(!can_clear),
        MenuItem::new(rsx! { Archive { size: 13 } {t!("Archive")} }, move || on_archive.call(())).disabled(!has_session).divider(true),
    ];

    rsx! {
        SessionHead {
            title: shown_title,
            sub: rsx! { HeadPath { {home} } {chip} },
            facts: Vec::from_iter(facts),
            tools: rsx! {
                SessionPanelToggles { session_id: summary.id.clone() }
                TasksToggle { session_id: summary.id.clone(), head: head.clone() }
                SideChatToggle { session_id: summary.id.clone(), head: head.clone() }
                ReviewToggle { session_id: summary.id.clone(), active }
                span { class: "ss-head-wide",
                    IconButton { label: t!("New session in the same folder"), disabled: !can_clear, on_click: move |_| clear.call(()), SquarePen { size: 16 } }
                    IconButton {
                        label: t!("Archive. Ends the session and moves it to the archive"),
                        disabled: !has_session,
                        on_click: move |_| on_archive.call(()),
                        Archive { size: 16 }
                    }
                }
                span { class: "ss-head-narrow",
                    Menu {
                        align: MenuAlign::Right,
                        items: menu,
                        trigger: move |menu: MenuTrigger| rsx! {
                            IconButton { label: t!("Session actions"), on_click: move |_| menu.open.call(()), Ellipsis { size: 16 } }
                        },
                    }
                }
            },
        }
        SessionWorkspace { session, directory, place: summary.target.label.clone(), active }
        if !running {
            Banner {
                class: "ss-ended-bar",
                status: BannerStatus::Info,
                container: BannerContainer::Section,
                title: rsx! { {t!("The session has ended.")} },
                end_content: rsx! {
                    span { class: "ss-ended-actions",
                        Button { variant: ButtonVariant::Ghost, size: Size::Sm, on_click: move |_| on_close.call(()), {t!("Close")} }
                        if has_session {
                            Button { size: Size::Sm, on_click: move |_| on_restart.call(()), {t!("New session in the same place")} }
                            Button { variant: ButtonVariant::Primary, size: Size::Sm, on_click: move |_| resume.call(()), {t!("Continue")} }
                        } else {
                            Button { variant: ButtonVariant::Primary, size: Size::Sm, on_click: move |_| on_restart.call(()), {t!("New session in the same place")} }
                        }
                    }
                },
            }
        }
    }
}

#[component]
pub fn PastSessionDetail(
    hit: SessionSearchHit,
    active: bool,
    on_resume: EventHandler<()>,
    archived: bool,
    on_archive: EventHandler<()>,
    on_unarchive: EventHandler<()>,
) -> Element {
    let has_folder = hit.cwd.is_some();
    let path = hit.cwd.as_deref().map_or_else(|| hit.directory_label.clone(), tilde_path);
    rsx! {
        SessionHead {
            title: rsx! { HeadTitle { {hit.title.clone()} } },
            sub: rsx! {
                HeadPath { {path} }
                if let Some(agent) = hit.agent {
                    span { class: "ss-detail-chip", Chip { {agent_label(agent)} } }
                }
            },
            facts: vec![rsx! {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ss-detail-meta", {long_day_time_text(hit.modified_at.0)} }
            }],
            tools: rsx! {
                if archived {
                    Button { size: Size::Sm, on_click: move |_| on_unarchive.call(()), ArchiveRestore { size: 16 } {tc!("sessions", "Unarchive")} }
                } else {
                    IconButton { label: t!("Move to archive"), on_click: move |_| on_archive.call(()), Archive { size: 16 } }
                }
                if has_folder {
                    Button { variant: ButtonVariant::Primary, size: Size::Sm, on_click: move |_| on_resume.call(()), {t!("Continue")} }
                }
            },
        }
        PastTranscript { hit, active, on_resume: has_folder.then_some(on_resume) }
    }
}

pub fn registry_state_texts(row: &ExternalSessionRow) -> (String, Option<String>) {
    let state = if row.status == Some(ExternalSessionStatus::Busy) { t!("Running") } else { tc!("sessions", "Idle") };
    (state, row.started_at.map(|started_at| format!(" · {}", long_day_time_text(started_at))))
}

#[component]
pub fn RegistrySessionDetail(row: ExternalSessionRow, pending: bool, on_handoff: EventHandler<()>, on_close: EventHandler<()>) -> Element {
    let path = if row.cwd.is_empty() { row.directory_label.clone() } else { tilde_path(&row.cwd) };
    let agent = agent_label(row.agent);
    let (can_close, can_handoff) = (row.can_close, row.can_handoff);
    let (state, since) = registry_state_texts(&row);
    rsx! {
        SessionHead {
            title: rsx! { HeadTitle { {row.display_name.clone()} } },
            sub: rsx! {
                HeadPath { {path} }
                span { class: "ss-detail-chip", Chip { {agent.clone()} } }
                if let Some(pid) = row.pid {
                    span { class: "ss-detail-chip", Chip { ProcessLabel { pid } } }
                }
            },
            facts: vec![rsx! {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ss-detail-meta",
                    {state}
                    {since}
                }
            }],
            tools: rsx! {
                if can_close {
                    Button { variant: ButtonVariant::Ghost, size: Size::Sm, pending, on_click: move |_| on_close.call(()), X { size: 15 } {t!("End")} }
                }
                if can_handoff {
                    Button { variant: ButtonVariant::Primary, size: Size::Sm, pending, on_click: move |_| on_handoff.call(()),
                        ArrowDownToLine { size: 15 }
                        {t!("Bring into app")}
                    }
                }
            },
        }
        div { class: "scroll", padding: "24px", flex: "1",
            Card { padding: SpacingStep::S5, style: "max-width:560px",
                VStack { gap: SpacingStep::S3,
                    HStack { gap: SpacingStep::S2, v_align: CrossAlign::Center,
                        Terminal { size: 18 }
                        Text { r#type: TextType::Label, weight: TextWeight::Semibold, {t!("A {agent} session running elsewhere", agent = agent)} }
                    }
                    Text { r#type: TextType::Body, color: TextColor::Secondary,
                        if row.pid.is_some() {
                            {t!("This session is running outside the app, such as in a terminal. Choose “Bring into app” to safely end the original process and continue the conversation in this app.")}
                        } else {
                            {t!("This session is active outside the app. Choose “Bring into app” to continue the conversation in this app's Sessions tab.")}
                        }
                    }
                    Text { r#type: TextType::Supporting, color: TextColor::Tertiary, class: "selectable",
                        {t!("Session ID · {sessionID}", sessionID = row.session_id)}
                    }
                    HStack { gap: SpacingStep::S2,
                        if can_handoff {
                            Button { variant: ButtonVariant::Primary, size: Size::Sm, pending, on_click: move |_| on_handoff.call(()),
                                ArrowDownToLine { size: 15 }
                                {t!("Bring into app")}
                            }
                        }
                        if can_close {
                            Button { variant: ButtonVariant::Ghost, size: Size::Sm, pending, on_click: move |_| on_close.call(()),
                                X { size: 15 }
                                {t!("End original session")}
                            }
                        }
                    }
                }
            }
        }
    }
}
