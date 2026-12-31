use std::collections::HashSet;
use std::rc::Rc;

use futures::FutureExt;
use futures::future::LocalBoxFuture;
use shared_protocol::{
    SessionAddNoticeArgs, SessionForkArgs, SessionGitActionArgs, SessionGitActionKind, SessionRewindArgs, SessionStopBackgroundArgs, SessionSubmitArgs,
    SessionsSpawnTaskArgs, intents,
};
use shared_session::{
    AttachedSnippet, BackgroundTask, BackgroundTaskState, ConversationContent, ConversationItem, DISMISS_TASK_FULL_NAME, DurationFormat, Notice, NoticeKind,
    RewindPoint, RewindScope, SpawnedTask, TaskEntry, TaskStatus, TurnAction, WRAP_UP_FULL_NAME, background_headline, background_state_label,
    dismissed_task_id,
};
use ui_base::prelude::*;
use ui_kit::icons::{Circle, CircleCheck, CircleStop, CircleX, ListChecks, Square, SquareTerminal};
use ui_kit::ui::{
    ChevronPosition, Collapsible, Layout, LayoutContent, LayoutPanel, ResizableDirection, ResizableOptions, ResizeHandle, Text, TextColor, TextType,
    use_resizable,
};
use ui_kit::{IconButton, InlineError, Size, Spinner};

use crate::background_output::BackgroundOutput;
use crate::composer::Composer;
use crate::composer_state::{ComposerPicker, composer_state, use_composer};
use crate::interaction_cards::InteractionDock;
use crate::items_store::Items;
use crate::panels::{ExtensionPanel, SessionExtensionDocks, close_open_session_panel, use_open_panel};
use crate::review_panel::ReviewPanel;
use crate::review_state::{review_state, use_file_opener_provider, use_review_state};
use crate::side_chat::{SideChatPanel, use_side_chat};
use crate::tasks_panel::TasksPanel;
use crate::tasks_panel_state::{tasks_panel, use_subagent_opener_provider, use_tasks_panel};
use crate::transcript::Transcript;
use crate::use_session::{SessionIntents, SessionView, use_session_intent, use_viewing_session};
use crate::wrap_up_row::{TurnBoxActions, use_turn_box_provider};

const PANEL_DEFAULT_WIDTH: f64 = 460.0;
const PANEL_MIN_WIDTH: f64 = 340.0;
const CONVERSATION_MIN_WIDTH: f64 = 360.0;

#[derive(Props, Clone)]
pub struct ConversationProps {
    pub session: SessionView,
    pub directory: Option<String>,
    pub place: Option<String>,
    pub active: bool,
}

fn same_session(left: &SessionView, right: &SessionView) -> bool {
    let same_head = match (&left.head, &right.head) {
        (Some(left), Some(right)) => Rc::ptr_eq(left, right),
        (None, None) => true,
        _ => false,
    };
    same_head && Rc::ptr_eq(&left.items, &right.items) && left.id == right.id && left.loaded == right.loaded && left.is_running == right.is_running
}

impl PartialEq for ConversationProps {
    fn eq(&self, other: &Self) -> bool {
        same_session(&self.session, &other.session) && self.directory == other.directory && self.place == other.place && self.active == other.active
    }
}

fn use_openers(session_id: &str) {
    let file_of = session_id.to_owned();
    use_file_opener_provider(move |(path, line, line_end)| review_state(&file_of).open_file(&path, line, line_end));
    let agent_of = session_id.to_owned();
    use_subagent_opener_provider(move |tool_use_id| tasks_panel(&agent_of).open_agent(&tool_use_id));
}

#[component]
fn Openers(session_id: String, children: Element) -> Element {
    use_openers(&session_id);
    children
}

#[component]
pub fn SessionWorkspace(props: ConversationProps) -> Element {
    let ConversationProps { session, directory, place, active } = props;
    let session_id = session.id.clone();
    let review = use_review_state(&session_id).open;
    let tasks = use_tasks_panel(&session_id).open;
    let side = use_side_chat(&session_id).open;
    let panel_open = use_open_panel(&session_id).is_some() || review || tasks;
    let workspace = use_element();
    let mut workspace_width = use_signal(|| f64::INFINITY);
    use_resize(workspace, move |width, _| {
        if width > 0.0 && *workspace_width.peek() != width {
            workspace_width.set(width);
        }
    });
    let closing = session_id.clone();
    let on_collapse_change = use_callback(move |collapsed: bool| {
        if collapsed {
            close_open_session_panel(&closing);
        }
    });
    let region = use_resizable(ResizableOptions {
        default_size: PANEL_DEFAULT_WIDTH,
        min_size: PANEL_MIN_WIDTH,
        max_size: PANEL_MIN_WIDTH.max(workspace_width() - CONVERSATION_MIN_WIDTH),
        collapsible: true,
        is_collapsed: Some(!panel_open),
        auto_save_id: Some("soguem.session.panel".to_owned()),
        on_collapse_change: Some(on_collapse_change),
        ..ResizableOptions::default()
    });
    let (head, is_running) = (session.head.clone(), session.is_running);
    let items = session.items.clone();
    rsx! {
        Layout {
            reference: workspace, class: "ss-workspace", "data-panel": panel_open.then_some("open"),
            content: rsx! {
                LayoutContent { padding: 0, is_scrollable: false, class: "ss-workspace-main", Conversation { session, directory, place, active } }
            },
            end: rsx! {
                if panel_open {
                    ResizeHandle {
                        direction: ResizableDirection::Horizontal, is_reversed: true, has_divider: true, resizable: region.props, label: t!("Resize panel"),
                        class: "ss-workspace-handle",
                    }
                }
                LayoutPanel { resizable: region.props, padding: 0, is_scrollable: false, label: t!("Session panel"), class: "ss-workspace-panel",
                    if review {
                        ReviewPanel { session_id: session_id.clone(), is_running, active }
                    }
                    if let Some(head) = head.clone().filter(|_| tasks) {
                        Openers { session_id: session_id.clone(), TasksPanel { session_id: session_id.clone(), head, items: items.clone(), active } }
                    }
                    if let Some(head) = head.clone().filter(|_| side) {
                        SideChatPanel { session_id: session_id.clone(), head, is_running, active }
                    }
                    ExtensionPanel { session_id: session_id.clone(), is_running, active }
                }
            },
        }
    }
}

fn dismissed_tasks(items: &Items) -> HashSet<String> {
    let calls = items.iter().filter_map(|item| item.call()).filter(|call| call.name == DISMISS_TASK_FULL_NAME);
    calls.filter_map(|call| dismissed_task_id(&call.input)).collect()
}

fn live_turn_box(items: &Items) -> Option<String> {
    let turn = items.iter().rev().take_while(|item| !item.is_user());
    turn.filter_map(|item| item.call()).find(|call| call.name == WRAP_UP_FULL_NAME).map(|call| call.tool_use_id.clone())
}

fn with_notice(intent: SessionIntents, id: String, sent: LocalBoxFuture<'static, Result<()>>, describe: fn(String) -> String) {
    spawn(async move {
        if let Err(error) = sent.await {
            let notice = Notice { kind: NoticeKind::Error, text: describe(error_message(error)) };
            let _ = intent.call::<intents::SessionAddNotice>(SessionAddNoticeArgs { id, notice }).await;
        }
    });
}

#[component]
fn Conversation(props: ConversationProps) -> Element {
    let ConversationProps { session, directory, place, active } = props;
    let SessionView { id, head, items, loaded, is_running } = session;
    use_viewing_session(&id, active);
    use_openers(&id);
    let intent = use_session_intent();

    let of = id.clone();
    let quote = use_callback(move |snippet: AttachedSnippet| composer_state(&of).add_snippet(snippet));
    let of = id.clone();
    let rewind = use_callback(move |item: Rc<ConversationItem>| {
        let text = match &item.content {
            ConversationContent::User { text } => jskit::text::trim(text).split('\n').next().unwrap_or_default(),
            _ => "",
        };
        let text = if text.is_empty() { t!("Message with attachments") } else { jskit::text::slice(text, 0, 200).to_owned() };
        let composer = composer_state(&of);
        composer.set_picker(Some(ComposerPicker::RewindScope { point: RewindPoint { item_id: item.id.clone(), text, at: None, code: false } }));
        composer.focus();
    });
    let of = id.clone();
    let edit = use_callback(move |item: Rc<ConversationItem>| {
        let sent = intent.call::<intents::SessionRewind>(SessionRewindArgs { id: of.clone(), item_id: item.id.clone(), scope: RewindScope::Conversation });
        with_notice(intent, of.clone(), sent, |error| t!("Couldn't edit the message · {error}", error = error));
    });
    let of = id.clone();
    let fork = use_callback(move |item: Rc<ConversationItem>| {
        let sent = intent.call::<intents::SessionFork>(SessionForkArgs { id: of.clone(), before_item_id: Some(item.id.clone()) });
        with_notice(intent, of.clone(), sent, |error| t!("Couldn't fork the conversation · {error}", error = error));
    });

    let of = id.clone();
    let compose = use_callback(move |text: String| {
        let composer = composer_state(&of);
        composer.edit(text);
        composer.focus();
    });
    let cwd = head.as_ref().and_then(|head| head.status.cwd.clone()).or(directory);
    let start_task = use_callback(move |(task_id, task): (String, SpawnedTask)| {
        let args = SessionsSpawnTaskArgs { task_id, title: task.title, prompt: task.prompt, cwd: cwd.clone() };
        intent.call::<intents::SessionsSpawnTask>(args).map(|opened| opened.map(|_| ())).boxed_local()
    });
    let of = id.clone();
    let act = use_callback(move |action: TurnAction| {
        let id = of.clone();
        let sent = match action {
            TurnAction::Reply { message, .. } => {
                let args = SessionSubmitArgs { id, text: message, ..SessionSubmitArgs::default() };
                intent.call::<intents::SessionSubmit>(args).map(|sent| sent.map(|_| ())).boxed_local()
            }
            TurnAction::App { .. } => intent.call::<intents::SessionGitAction>(SessionGitActionArgs { id, action: SessionGitActionKind::Commit }),
        };
        spawn(async move {
            let _ = sent.await;
        });
    });
    use_turn_box_provider(Some(TurnBoxActions {
        live_id: live_turn_box(&items).filter(|_| is_running),
        act,
        dismissed_tasks: Rc::new(dismissed_tasks(&items)),
        start_task,
        compose: is_running.then_some(compose),
    }));

    let Some(head) = head else {
        return rsx! {
            div { class: "ss-conversation",
                div { class: "empty ss-placeholder-reveal", Spinner {} }
            }
        };
    };
    let dock = rsx! {
        if let Some(message) = head.start_error.clone() {
            div { class: "ss-start-error", InlineError { message } }
        }
        SessionExtensionDocks { session_id: id.clone(), is_running }
        TaskPanel { session_id: id.clone(), tasks: head.tasks.clone() }
        BackgroundPanel { session_id: id.clone(), tasks: head.background.clone() }
        InteractionDock { session_id: id.clone(), pending: head.pending.clone(), active }
        Composer { session_id: id.clone(), head: head.clone(), is_running, active }
    };
    rsx! {
        div { class: "ss-conversation",
            Transcript {
                head, items, loaded, place, active, image_session_id: id.clone(), findable: true, on_quote: is_running.then_some(quote),
                on_rewind: is_running.then_some(rewind), on_edit: is_running.then_some(edit), on_fork: Some(fork), scroll_key: id, ended: !is_running, dock,
            }
        }
    }
}

#[component]
fn BackgroundPanel(session_id: String, tasks: Vec<BackgroundTask>) -> Element {
    let intent = use_session_intent();
    let mut open = use_signal(|| false);
    let mut expanded = use_signal(|| None::<String>);
    if tasks.is_empty() {
        return VNode::empty();
    }
    let running = tasks.iter().filter(|task| task.state == BackgroundTaskState::Running).count() as i64;
    let count = if running > 0 { t!("{running} running", running = running) } else { t!("{tasksCount}", tasksCount = tasks.len() as i64) };
    let headline = background_headline(&tasks);
    let rows = tasks.into_iter().map(|task| {
        let BackgroundTask { id, title, state, started_at, finished_at, summary, .. } = task;
        let is_expanded = expanded.read().as_ref() == Some(&id);
        let label = background_state_label(state);
        let status = match finished_at {
            Some(finished_at) => format!("{label} · {}", DurationFormat::short((finished_at - started_at) as f64 / 1000.0)),
            None => label,
        };
        let (toggled, stopped, key) = (id.clone(), id.clone(), id.clone());
        let session_id = session_id.clone();
        let output_of = session_id.clone();
        rsx! {
            div { key: "{key}", role: "listitem", class: "ss-background-task",
                div { class: "ss-background-line",
                    button {
                        r#type: "button", class: "ss-background-row", "data-state": state.as_str(), aria_expanded: is_expanded.to_string(),
                        title: summary.unwrap_or_else(|| title.clone()),
                        onclick: move |_| {
                            let next = (expanded.peek().as_ref() != Some(&toggled)).then(|| toggled.clone());
                            expanded.set(next);
                        },
                        span { class: "ss-task-mark",
                            match state {
                                BackgroundTaskState::Running => rsx! { Spinner { size: 12.0 } },
                                BackgroundTaskState::Completed => rsx! { CircleCheck { size: 14.0 } },
                                BackgroundTaskState::Failed => rsx! { CircleX { size: 14.0 } },
                                BackgroundTaskState::Stopped => rsx! { CircleStop { size: 14.0 } },
                            }
                        }
                        span { class: "truncate", "{title}" }
                        span { class: "spacer" }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{status}" }
                    }
                    if state == BackgroundTaskState::Running {
                        IconButton {
                            size: Size::Xs, label: t!("Stop {title}", title = title.clone()),
                            on_click: move |_| {
                                let sent = intent.call::<intents::SessionStopBackground>(SessionStopBackgroundArgs { id: session_id.clone(), task_id: stopped.clone() });
                                spawn(async move {
                                    let _ = sent.await;
                                });
                            },
                            Square { size: 11.0 }
                        }
                    }
                }
                if is_expanded {
                    BackgroundOutput { session_id: output_of, task_id: id }
                }
            }
        }
    });
    rsx! {
        div { class: "ss-tasks-wrap",
            Collapsible {
                class: "ss-tasks", chevron_position: ChevronPosition::End, is_open: open(), on_open_change: move |next| open.set(next),
                trigger: rsx! {
                    span { class: "ss-tasks-head",
                        if running > 0 {
                            Spinner { size: 12.0 }
                        } else {
                            SquareTerminal { size: 14.0 }
                        }
                        span { class: "truncate", "{headline}" }
                        span { class: "spacer" }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{count}" }
                    }
                },
                div { class: "ss-tasks-list", role: "list", {rows} }
            }
        }
    }
}

#[component]
fn TaskPanel(session_id: String, tasks: Vec<TaskEntry>) -> Element {
    let (composer, snapshot) = use_composer(&session_id);
    if tasks.is_empty() {
        return VNode::empty();
    }
    let first = |status: TaskStatus| tasks.iter().find(|task| task.status == status);
    let headline = match (first(TaskStatus::InProgress), first(TaskStatus::Pending)) {
        (Some(current), _) => current.active_form.clone().unwrap_or_else(|| current.subject.clone()),
        (None, Some(next)) => next.subject.clone(),
        (None, None) => t!("All to-dos are done"),
    };
    let done = tasks.iter().filter(|task| task.status == TaskStatus::Completed).count();
    let total = tasks.len();
    rsx! {
        div { class: "ss-tasks-wrap",
            Collapsible {
                class: "ss-tasks", chevron_position: ChevronPosition::End, is_open: snapshot.shows_tasks,
                on_open_change: move |open| composer.set_shows_tasks(open),
                trigger: rsx! {
                    span { class: "ss-tasks-head",
                        ListChecks { size: 14.0 }
                        span { class: "truncate", "{headline}" }
                        span { class: "spacer" }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{done}" "/" "{total}" }
                    }
                },
                div { class: "ss-tasks-list", role: "list",
                    for task in tasks {
                        div { key: "{task.id}", role: "listitem", class: "ss-task", "data-status": task.status.as_str(),
                            span { class: "ss-task-mark",
                                match task.status {
                                    TaskStatus::Completed => rsx! { CircleCheck { size: 14.0 } },
                                    TaskStatus::InProgress => rsx! { Spinner { size: 12.0 } },
                                    TaskStatus::Pending => rsx! { Circle { size: 14.0 } },
                                }
                            }
                            span { "{task.subject}" }
                        }
                    }
                }
            }
        }
    }
}
