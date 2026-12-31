use std::rc::Rc;

use jskit::intl::{DateOptions, Style};
use shared_protocol::{
    IDArgs, Intent, LiveSessionSummary, LiveSessionsState, SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, SessionBackgroundOutputArgs, SessionForkArgs,
    SessionGitActionArgs, SessionGitActionKind, SessionHead, SessionListState, SessionRenameArgs, SessionResumeArgs, SessionRewindArgs,
    SessionRewindPreviewArgs, SessionRowTarget, SessionStopBackgroundArgs, SessionSubmitArgs, SessionTranscript, SessionsArchiveArgs, SessionsCloseArgs,
    SessionsOpenArgs, SessionsResumePastArgs, SessionsTranscriptArgs, SessionsUnarchiveArgs, intents, session_topic,
};
use shared_session::{
    AttachedSnippet, BackgroundTask, BackgroundTaskState, ConversationItem, LiveSessionPhase, RewindPoint, RewindPreview, RewindScope, SessionHistoryEntry,
    SessionSearchHit, TaskEntry, TaskStatus, TurnAction,
};
use ui_base::icons::{
    Activity, Archive, ArchiveRestore, ArrowDown, Check, ChevronDown, Circle, Copy as CopyIcon, Ellipsis, GitFork, History, ListChecks, Quote, RotateCw,
    ScrollText, SquarePen, Undo2,
};
use ui_base::prelude::*;
use ui_kit::ui::use_live_text;
use ui_session::composer_state::composer_state;
use ui_session::{SessionIntents, use_session, use_session_intent};
use wasm_bindgen::JsCast;

use super::chat_list::{ChatList, Working, use_list_handle};
use super::composer::SessionComposer;
use super::icons::{Glyph, Icon};
use super::page_header::PageHeader;
use super::pending_cards::PendingStack;
use super::sheet::{ConfirmSheet, ConfirmTone, Sheet, use_sheet_close};
use super::toast::{ToastOptions, toast, toast_error, toast_with};
use crate::device::write_clipboard;
use crate::hooks::{Route, expect_session_switch, navigate, then, use_height_var};
use crate::presence::use_viewing;
use crate::same::{Same, use_derived};

const QUOTE_UNITS: i64 = 20_000;
const QUOTABLE: &str = ".chat-list .item.assistant, .chat-list .turn-box";

pub fn folder_name(path: Option<&str>) -> Option<String> {
    let path = path.filter(|path| !path.is_empty())?;
    path.trim_end_matches('/').rsplit('/').next().map(str::to_owned)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub hit: SessionSearchHit,
    pub archived: bool,
}

pub fn find_past(live: &LiveSessionsState, list: Option<&SessionListState>, id: &str) -> Option<Past> {
    let found = |hits: &[SessionSearchHit]| hits.iter().find(|hit| hit.session_id == id).cloned();
    if let Some(hit) = live.archived.as_deref().and_then(found) {
        return Some(Past { hit, archived: true });
    }
    if let Some(hit) = found(&live.dormant) {
        return Some(Past { hit, archived: false });
    }
    let list = list?;
    list.pinned.iter().chain(list.groups.iter().flat_map(|group| &group.rows)).find_map(|row| match &row.target {
        SessionRowTarget::Past { hit, archived } if hit.session_id == id => Some(Past { hit: hit.clone(), archived: *archived == Some(true) }),
        _ => None,
    })
}

pub fn closed_past(head: &SessionHead, now: i64) -> Option<Past> {
    let session_id = head.status.session_id.clone()?;
    let cwd = head.status.cwd.clone();
    let hit = SessionSearchHit {
        session_id,
        title: head.title.clone(),
        directory_label: folder_name(cwd.as_deref()).unwrap_or_default(),
        cwd,
        modified_at: now.into(),
        snippet: None,
        agent: Some(head.agent),
    };
    Some(Past { hit, archived: false })
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[component]
pub fn Chat(session_id: String, card: Option<String>) -> Element {
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let list = use_topic::<SessionListState>(SESSIONS_LIST_TOPIC);
    let head = use_topic::<Rc<SessionHead>>(session_topic(&session_id));
    let live = live.read();
    if let Some(summary) = live.as_ref().and_then(|live| live.sessions.iter().find(|session| session.id == session_id)) {
        return rsx! { LiveChat { session_id, summary: summary.clone(), card } };
    }
    let past =
        live.as_ref().and_then(|live| find_past(live, list.read().as_ref(), &session_id).or_else(|| closed_past(head.read().as_ref()?, jskit::time::now_ms())));
    if let Some(past) = past {
        return rsx! {
            for past in [past] {
                PastChat { key: "{past.hit.session_id}", past }
            }
        };
    }
    let title = head.read().as_ref().map_or_else(|| t!("Session"), |head| head.title.clone());
    rsx! {
        div { class: "page chat-page",
            PageHeader { title: rsx! { "{title}" } }
            div { class: "chat-body",
                div { class: "chat-loading", role: "status",
                    if live.is_none() {
                        span { class: "spinner" }
                        {t!("Loading the session from the Mac…")}
                    } else {
                        {t!("Can't find this session. It was closed or switched to another session.")}
                    }
                }
            }
        }
    }
}

fn selected_text() -> Option<String> {
    let selection = document().get_selection().ok().flatten()?;
    let text = String::from(selection.to_string());
    let text = jskit::text::trim(&text);
    let anchor = selection.anchor_node()?;
    let element = anchor.dyn_ref::<web_sys::Element>().cloned().or_else(|| anchor.parent_element())?;
    let inside = element.closest(QUOTABLE).ok().flatten().is_some();
    (inside && !text.is_empty()).then(|| jskit::text::slice(text, 0, QUOTE_UNITS).to_owned())
}

#[component]
fn Transcript(
    #[props(into)] items: Same<Vec<Rc<ConversationItem>>>,
    image_session: Option<String>,
    working: Option<Working>,
    on_act: Option<EventHandler<TurnAction>>,
    dock: Element,
    selectable: Option<EventHandler<String>>,
) -> Element {
    let list = use_list_handle();
    let mut selection = use_signal(|| None::<String>);
    let dock_mount = use_height_var("--dock-h", move |_, _| list.keep_bottom());
    use_listener_when(selectable.is_some(), Target::Document, "selectionchange", ListenerOptions::default(), move |_| {
        let selected = selected_text();
        if *selection.peek() != selected {
            selection.set(selected);
        }
    });
    let quote_selection = move |_| {
        let (Some(text), Some(selectable)) = (selection.peek().clone(), selectable) else { return };
        selectable.call(text);
        if let Ok(Some(selected)) = document().get_selection() {
            let _ = selected.remove_all_ranges();
        }
        selection.set(None);
    };
    let at_bottom = list.at_bottom();
    rsx! {
        div { class: "chat-body",
            div { class: "chat-list", ChatList { list, items, image_session, on_act, working } }

            button {
                r#type: "button", class: "jump-latest", "data-shown": "{!at_bottom}", tabindex: if at_bottom { "-1" } else { "0" }, "aria-hidden": "{at_bottom}",
                onclick: move |_| list.glide_to_bottom(), "aria-label": t!("Jump to bottom"),
                Icon { icon: Glyph(ArrowDown) }
            }

            div { class: "dock chrome", onmounted: dock_mount,
                div { class: "dock-column",
                    if selection.read().is_some() {
                        button {
                            r#type: "button", class: "pill quote-selection", onpointerdown: move |event| event.prevent_default(), onclick: quote_selection,
                            Icon { icon: Glyph(Quote) }
                            span { class: "pill-label", {t!("Quote and ask")} }
                        }
                    }
                    {dock}
                }
            }
        }
    }
}

fn phase_dot(phase: LiveSessionPhase) -> Element {
    let tone = match phase {
        LiveSessionPhase::Exited { .. } => return rsx! {},
        LiveSessionPhase::AwaitingDecision => "warning",
        LiveSessionPhase::Working => "accent pulse",
        LiveSessionPhase::Ready => "open",
    };
    rsx! { span { class: "dot {tone}", "aria-hidden": "true" } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SheetName {
    Menu,
    Rename,
    Rewind,
}

fn completed(tasks: &[TaskEntry]) -> usize {
    tasks.iter().filter(|task| task.status == TaskStatus::Completed).count()
}

#[component]
fn LiveChat(session_id: String, summary: LiveSessionSummary, card: Option<String>) -> Element {
    let session = use_session(&session_id);
    let intent = use_session_intent();
    let mut sheet = use_signal(|| None::<SheetName>);
    let mut archive_confirm = use_signal(|| None::<String>);
    use_viewing(Some(session_id.clone()));
    let head = session.head.clone();
    let is_running = session.is_running;
    let turn_active = head.as_ref().is_some_and(|head| head.status.is_turn_active);

    let id = session_id.clone();
    use_listener_when(turn_active, Target::Window, "keydown", ListenerOptions::default(), move |event| {
        let escape = event.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|event| event.key() == "Escape");
        if escape && sheet.peek().is_none() {
            let interrupting = intent.call_keyed::<intents::SessionInterrupt>(IDArgs { id: id.clone() }, &format!("session.interrupt:{id}"));
            then(interrupting, |_| {});
        }
    });

    let title = head.as_ref().map_or_else(|| summary.title.clone(), |head| head.title.clone());
    let phase = head.as_ref().map_or_else(|| summary.phase, |head| head.phase);
    let cwd = head.as_ref().and_then(|head| head.status.cwd.clone()).unwrap_or_else(|| summary.target.directory.clone());
    let place = joined([summary.phase_label.as_str(), summary.target.label.as_str()]);
    let tasks = head.as_ref().map(|head| head.tasks.clone()).unwrap_or_default();
    let close_sheet = move |name: SheetName| {
        move |()| {
            if *sheet.peek() == Some(name) {
                sheet.set(None);
            }
        }
    };

    let id = session_id.clone();
    let act = use_callback(move |action: TurnAction| {
        let id = id.clone();
        let sending = async move {
            match action {
                TurnAction::Reply { message, .. } => {
                    intent.call::<intents::SessionSubmit>(SessionSubmitArgs { id, text: message, ..Default::default() }).await.map(drop)
                }
                TurnAction::App { .. } => intent.call::<intents::SessionGitAction>(SessionGitActionArgs { id, action: SessionGitActionKind::Commit }).await,
            }
        };
        reporting(sending, || t!("Couldn't send. Check the connection and tap again."));
    });

    let id = session_id.clone();
    let quote = use_callback(move |text: String| composer_state(&id).add_snippet(AttachedSnippet { label: Some(t!("Reply")), text }));

    let id = session_id.clone();
    let archive = use_callback(move |discard: bool| {
        let args = SessionsArchiveArgs { id: Some(id.clone()), session_id: None, discard_worktree: discard.then_some(true) };
        let archiving = intent.call_keyed::<intents::SessionsArchive>(args, &format!("sessions.archive:{id}"));
        let work = async move {
            match archiving.await {
                Ok(Some(reply)) => return Some(reply.confirmation),
                Ok(None) => {
                    toast(t!("Archived."));
                    navigate(&Route::List, true);
                }
                Err(error) => toast_error(&error, t!("Couldn't archive. Check the connection and choose again.")),
            }
            None
        };
        then(work, move |confirmation| {
            if confirmation.is_some() {
                archive_confirm.set(confirmation);
            }
        });
    });

    let id = session_id.clone();
    let fork = move |()| {
        expect_session_switch();
        let args = SessionForkArgs { id: id.clone(), before_item_id: None };
        reporting(intent.call::<intents::SessionFork>(args), || t!("Couldn't fork the conversation."));
    };

    let dock = head.clone().map(|head| {
        rsx! {
            if !tasks.is_empty() {
                TaskCard { tasks: tasks.clone() }
            }
            BackgroundCard { session_id: session_id.clone(), tasks: head.background.clone(), running: is_running }
            PendingStack { session_id: session_id.clone(), pending: head.pending.clone(), focus_card: card }
            if is_running {
                SessionComposer { session_id: session_id.clone(), head: head.clone(), is_running, on_rewind: move |()| sheet.set(Some(SheetName::Rewind)) }
            } else {
                EndedCard { session_id: session_id.clone(), head: head.clone(), directory: summary.target.directory.clone() }
            }
        }
    });
    let transcript = head.as_ref().filter(|_| session.loaded).zip(dock).map(|(head, dock)| {
        let working = turn_active.then(|| Working { waiting: !head.pending.is_empty(), since: head.status.turn_started_at });
        rsx! {
            Transcript {
                items: session.items.clone(), image_session: session_id.clone(), dock, selectable: is_running.then_some(quote), on_act: is_running.then_some(act), working,
            }
        }
    });
    let progress = (!tasks.is_empty()).then(|| t!("{doneTasks}/{tasksCount} done", doneTasks = completed(&tasks), tasksCount = tasks.len()));

    rsx! {
        div { class: "page chat-page",
            PageHeader {
                title: rsx! { "{title}" },
                sub: rsx! {
                    {phase_dot(phase)}
                    span { class: "page-sub-text", "{place}" }
                    if let Some(progress) = progress {
                        span { class: "page-fact", Icon { icon: Glyph(ListChecks), class_name: "small" } "{progress}" }
                    }
                },
                trailing: rsx! {
                    button { r#type: "button", class: "icon-btn", onclick: move |_| sheet.set(Some(SheetName::Menu)), "aria-label": t!("Session menu"),
                        Icon { icon: Glyph(Ellipsis) }
                    }
                },
            }

            if let Some(transcript) = transcript {
                {transcript}
            } else {
                div { class: "chat-body",
                    div { class: "chat-loading", role: "status", span { class: "spinner" } {t!("Loading the conversation…")} }
                }
            }

            if sheet() == Some(SheetName::Menu) {
                SessionMenu {
                    title: title.clone(), cwd: cwd.clone(), running: is_running, can_archive: head.as_ref().is_some_and(|head| head.status.session_id.is_some()),
                    on_close: close_sheet(SheetName::Menu), on_rename: move |()| sheet.set(Some(SheetName::Rename)),
                    on_rewind: move |()| sheet.set(Some(SheetName::Rewind)), on_archive: move |()| archive.call(false), on_fork: fork,
                }
            }
            if sheet() == Some(SheetName::Rename) {
                RenameSheet { session_id: session_id.clone(), title: title.clone(), on_close: close_sheet(SheetName::Rename) }
            }
            if sheet() == Some(SheetName::Rewind) {
                RewindSheet { session_id: session_id.clone(), on_close: close_sheet(SheetName::Rewind) }
            }
            if let Some(confirmation) = archive_confirm() {
                ConfirmSheet {
                    title: t!("Archive a session that still has changes?"), confirm_label: t!("Archive anyway"), tone: ConfirmTone::Danger,
                    on_close: move |()| archive_confirm.set(None), body: rsx! { p { "{confirmation}" } }, on_confirm: move |()| archive.call(true),
                }
            }
        }
    }
}

fn reporting(work: impl Future<Output = Result<()>> + 'static, fallback: impl Fn() -> String + 'static) {
    let reported = async move {
        if let Err(error) = work.await {
            toast_error(&error, fallback());
        }
    };
    then(reported, |()| {});
}

async fn resume_ended(intent: SessionIntents, id: String, entry: SessionHistoryEntry) -> Result<()> {
    let resuming = intent.call_keyed::<intents::SessionResume>(SessionResumeArgs { id: id.clone(), entry }, &format!("session.resume:{id}"));
    resuming.await?;
    let args = SessionsCloseArgs { id: id.clone(), discard_worktree: None };
    intent.call_keyed::<intents::SessionsClose>(args, &format!("sessions.close:{id}")).await.map(drop)
}

#[component]
fn EndedCard(session_id: String, #[props(into)] head: Same<SessionHead>, directory: String) -> Element {
    let intent = use_session_intent();
    let mut busy = use_signal(|| false);
    let agent_session_id = head.status.session_id.clone();
    let can_continue = agent_session_id.is_some();
    let entry = agent_session_id.map(|agent_session_id| SessionHistoryEntry {
        session_id: agent_session_id,
        title: head.title.clone(),
        cwd: directory.clone(),
        agent: head.agent,
        updated_at: None,
    });
    let resume = move |_| {
        let Some(entry) = entry.clone().filter(|_| !*busy.peek()) else { return };
        busy.set(true);
        expect_session_switch();
        let resuming = resume_ended(intent, session_id.clone(), entry);
        let work = async move {
            if let Err(error) = resuming.await {
                toast_error(&error, t!("Couldn't resume the session. Make sure the Mac is awake and tap again."));
            }
        };
        then(work, move |()| busy.set(false));
    };
    let restart = move |_| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        let args = SessionsOpenArgs { directory: directory.clone(), worktree: None };
        let opening = intent.call_keyed::<intents::SessionsOpen>(args, &format!("sessions.open:{directory}"));
        let work = async move {
            match opening.await {
                Ok(opened) => navigate(&Route::session(opened.id), true),
                Err(error) => toast_error(&error, t!("Couldn't open a new session. Make sure the Mac is awake and tap again.")),
            }
        };
        then(work, move |()| busy.set(false));
    };
    let reason = match &head.start_error {
        Some(error) => error.split('\n').next().unwrap_or_default().to_owned(),
        None => t!("The conversation is kept. Continue to reopen the same conversation."),
    };
    rsx! {
        section { class: "resume-card", "aria-labelledby": "ended-title",
            div { class: "resume-head",
                Icon { icon: Glyph(History), class_name: "resume-icon" }
                div { class: "resume-text-box",
                    h2 { id: "ended-title", class: "resume-title", {t!("The session has ended")} }
                    p { class: "resume-text", "{reason}" }
                }
            }
            div { class: "resume-actions",
                button { r#type: "button", class: "btn", "aria-disabled": busy().then_some("true"), onclick: restart, {t!("New session in the same folder")} }
                span { class: "spacer" }
                if can_continue {
                    button { r#type: "button", class: "btn btn-primary", "aria-disabled": busy().then_some("true"), onclick: resume,
                        if busy() {
                            span { class: "spinner", "aria-hidden": "true" }
                        }
                        {t!("Continue")}
                    }
                }
            }
        }
    }
}

pub fn task_card_title(tasks: &[TaskEntry]) -> String {
    match tasks.iter().find(|task| task.status == TaskStatus::InProgress) {
        Some(current) => current.active_form.clone().unwrap_or_else(|| current.subject.clone()),
        None if completed(tasks) == tasks.len() => t!("All tasks done"),
        None => tc!("pwa", "Tasks"),
    }
}

#[component]
fn TaskCard(tasks: Vec<TaskEntry>) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        div { class: "dock-card",
            button { r#type: "button", class: "dock-card-head", onclick: move |_| open.toggle(), "aria-expanded": "{open}",
                Icon { icon: Glyph(ListChecks), class_name: "dock-card-icon" }
                span { class: "dock-card-title", {task_card_title(&tasks)} }
                span { class: "dock-card-count",
                    "{completed(&tasks)}"
                    "/"
                    "{tasks.len()}"
                }
                Icon { icon: Glyph(ChevronDown), class_name: "disclosure down" }
            }
            if open() {
                ol { class: "task-list",
                    for task in tasks {
                        li { key: "{task.id}", class: "task", "data-status": task.status.as_str(),
                            span { class: "task-mark", "aria-hidden": "true",
                                match task.status {
                                    TaskStatus::Completed => rsx! { Icon { icon: Glyph(Check), class_name: "bold" } },
                                    TaskStatus::InProgress => rsx! { span { class: "spinner" } },
                                    TaskStatus::Pending => rsx! { Icon { icon: Glyph(Circle) } },
                                }
                            }
                            span { "{task.subject}" }
                            span { class: "sr-only",
                                match task.status {
                                    TaskStatus::Completed => t!(" (done)"),
                                    TaskStatus::InProgress => t!(" (in progress)"),
                                    TaskStatus::Pending => String::new(),
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn BackgroundCard(session_id: String, tasks: Vec<BackgroundTask>, running: bool) -> Element {
    let intent = use_session_intent();
    let mut open = use_signal(|| false);
    let mut output = use_signal(|| None::<BackgroundTask>);
    let id = session_id.clone();
    let stop = use_callback(move |task_id: String| {
        let key = format!("session.stopBackground:{task_id}");
        let args = SessionStopBackgroundArgs { id: id.clone(), task_id };
        reporting(intent.call_keyed::<intents::SessionStopBackground>(args, &key), || t!("Couldn't stop it. Tap again."));
    });
    let shown: Vec<BackgroundTask> = tasks.into_iter().filter(|task| task.backgrounded && task.state == BackgroundTaskState::Running).collect();
    let Some(first) = shown.first() else { return rsx! {} };
    let (first_title, count) = (first.title.clone(), shown.len());
    rsx! {
        div { class: "dock-card",
            button { r#type: "button", class: "dock-card-head", onclick: move |_| open.toggle(), "aria-expanded": "{open}",
                span { class: "spinner dock-card-icon", "aria-hidden": "true" }
                span { class: "dock-card-title", "{first_title}" }
                span { class: "dock-card-count", {t!("Background {shownCount}", shownCount = count)} }
                Icon { icon: Glyph(ChevronDown), class_name: "disclosure down" }
            }
            if open() {
                ul { class: "background-list",
                    for task in shown {
                        li { key: "{task.id}", class: "background-task",
                            Icon { icon: Glyph(Activity), class_name: "small" }
                            span { class: "background-text", span { class: "background-title", "{task.title}" } }
                            button {
                                r#type: "button", class: "btn btn-ghost small", "aria-label": t!("Show output of {title}", title = task.title.clone()),
                                onclick: {
                                    let task = task.clone();
                                    move |_| output.set(Some(task.clone()))
                                },
                                Icon { icon: Glyph(ScrollText) }
                                {t!("Output")}
                            }
                            if running {
                                button {
                                    r#type: "button", class: "btn small", "aria-label": t!("Stop {title}", title = task.title.clone()),
                                    onclick: {
                                        let task_id = task.id.clone();
                                        move |_| stop.call(task_id.clone())
                                    },
                                    {tc!("worker-chip-row", "Stop")}
                                }
                            }
                        }
                    }
                }
            }
            if let Some(task) = output() {
                TaskOutputSheet { session_id: session_id.clone(), task, on_close: move |()| output.set(None) }
            }
        }
    }
}

#[component]
fn TaskOutputSheet(session_id: String, task: BackgroundTask, on_close: EventHandler<()>) -> Element {
    let args = SessionBackgroundOutputArgs { id: session_id, task_id: task.id.clone() };
    let result = use_query::<shared_protocol::SessionBackgroundOutputReply>(intents::SessionBackgroundOutput::NAME, Some(args));
    let pre = use_element();
    let version = result.version();
    use_layout(version, move || {
        if version > 0 {
            frame(move || {
                if let Some(pre) = pre.get() {
                    pre.set_scroll_y(f64::from(pre.scroll_height()));
                }
            });
        }
    });
    let (loading, data, error) = (result.loading(), result.data(), result.error());
    let reading = data.is_none() && error.is_none();
    rsx! {
        Sheet {
            title: task.title.clone(), on_close,
            actions: rsx! {
                button {
                    r#type: "button", class: "btn btn-secondary block", "aria-disabled": loading.then_some("true"),
                    onclick: move |_| {
                        if !loading {
                            result.refetch();
                        }
                    },
                    if loading {
                        span { class: "spinner", "aria-hidden": "true" }
                    } else {
                        Icon { icon: Glyph(RotateCw) }
                    }
                    {t!("Reload")}
                }
            },
            if let Some(error) = error {
                p { class: "field-error", role: "alert", "{error}" }
            }
            if reading {
                {busy_note(t!("Reading…"))}
            }
            if let Some(data) = data {
                pre { onmounted: pre.mount(), class: "tool-pre task-output",
                    if data.text.is_empty() { {t!("(no output yet)")} } else { "{data.text}" }
                }
                if data.truncated == Some(true) {
                    p { class: "sheet-note", {t!("Too long, showing the end only.")} }
                }
            }
        }
    }
}

fn busy_note(text: String) -> Element {
    rsx! {
        p { class: "sheet-note", span { class: "spinner", "aria-hidden": "true" } " " "{text}" }
    }
}

#[component]
fn SessionMenu(
    title: String,
    cwd: String,
    running: bool,
    can_archive: bool,
    on_close: EventHandler<()>,
    on_rename: EventHandler<()>,
    on_rewind: EventHandler<()>,
    on_archive: EventHandler<()>,
    on_fork: EventHandler<()>,
) -> Element {
    rsx! {
        Sheet { title: t!("Session"), on_close,
            div { class: "menu-summary",
                p { class: "menu-title", "{title}" }
                p { class: "menu-path", bdi { "{cwd}" } }
            }
            SessionMenuRows { cwd: cwd.clone(), running, can_archive, on_rename, on_rewind, on_archive, on_fork }
        }
    }
}

#[component]
fn MenuRow(icon: Glyph, title: String, detail: Option<String>, on_click: EventHandler<()>) -> Element {
    rsx! {
        button { r#type: "button", class: "group-row", onclick: move |_| on_click.call(()),
            span { class: "row-tile", Icon { icon } }
            span { class: "row-text",
                span { class: "row-title", "{title}" }
                if let Some(detail) = detail {
                    span { class: "row-sub", "{detail}" }
                }
            }
        }
    }
}

fn copy_path(path: &str) {
    let copying = write_clipboard(path);
    wasm_bindgen_futures::spawn_local(async move {
        match copying.await {
            Ok(()) => toast(t!("Copied the folder path.")),
            Err(_) => toast_with(t!("Couldn't copy. Touch and hold the path to select it."), ToastOptions::error()),
        }
    });
}

#[component]
fn SessionMenuRows(
    cwd: String,
    running: bool,
    can_archive: bool,
    on_rename: EventHandler<()>,
    on_rewind: EventHandler<()>,
    on_archive: EventHandler<()>,
    on_fork: EventHandler<()>,
) -> Element {
    let close = use_sheet_close();
    rsx! {
        div { class: "group",
            MenuRow { icon: Glyph(SquarePen), title: t!("Rename"), on_click: on_rename }
            if running {
                MenuRow { icon: Glyph(Undo2), title: t!("Rewind"), detail: t!("Roll the conversation and code back to before a sent message"), on_click: on_rewind }
            }
            if running {
                MenuRow {
                    icon: Glyph(GitFork), title: t!("Fork into a new session"), detail: t!("Keeps this conversation and continues in a copy"),
                    on_click: move |()| {
                        on_fork.call(());
                        close.call(());
                    },
                }
            }
            if can_archive {
                MenuRow {
                    icon: Glyph(Archive), title: t!("Archive"),
                    detail: t!("Ends the session and moves it to the archive. The conversation history is kept"),
                    on_click: move |()| {
                        on_archive.call(());
                        close.call(());
                    },
                }
            }
            MenuRow {
                icon: Glyph(CopyIcon), title: t!("Copy folder path"),
                on_click: move |()| {
                    copy_path(&cwd);
                    close.call(());
                },
            }
        }
    }
}

#[component]
fn RenameSheet(session_id: String, title: String, on_close: EventHandler<()>) -> Element {
    rsx! {
        Sheet { title: t!("Rename"), on_close, RenameForm { session_id: session_id.clone(), title: title.clone() } }
    }
}

#[component]
fn RenameForm(session_id: String, title: String) -> Element {
    let intent = use_session_intent();
    let close = use_sheet_close();
    let mut value = use_signal(|| title);
    let mut error = use_signal(|| None::<String>);
    let input = use_element();
    let live = use_live_text();
    let save = move |event: FormEvent| {
        event.prevent_default();
        let title = jskit::text::trim(&value.peek()).to_owned();
        if title.is_empty() {
            error.set(Some(t!("Enter a name of at least one character.")));
            input.focus();
            return;
        }
        then(intent.call::<intents::SessionRename>(SessionRenameArgs { id: session_id.clone(), title }), move |renamed| match renamed {
            Ok(()) => close.call(()),
            Err(cause) => error.set(Some(t!("Couldn't save: {cause}", cause = error_message(cause)))),
        });
    };
    let invalid = error.read().is_some();
    rsx! {
        form { class: "sheet-form", onsubmit: save,
            label { class: "field-label", r#for: "rename-input", {t!("Session name")} }
            input {
                onmounted: input.mount(), id: "rename-input", class: "field-input", value: live.shown(&value.read()), maxlength: "200", "data-autofocus": "",
                "autocomplete": "off", "enterkeyhint": "done", "aria-invalid": invalid.then_some("true"), "aria-describedby": invalid.then_some("rename-error"),
                oncompositionstart: move |event| live.start(&event),
                oncompositionend: move |_| live.end(),
                oninput: move |event| {
                    let text = event.value();
                    live.typed(&text);
                    value.set(text);
                    error.set(None);
                },
            }
            if let Some(error) = error() {
                p { id: "rename-error", class: "field-error", "{error}" }
            }
            div { class: "sheet-actions inline",
                button { r#type: "button", class: "btn btn-secondary", onclick: move |_| close.call(()), {t!("Cancel")} }
                button { r#type: "submit", class: "btn btn-primary", {t!("Save")} }
            }
        }
    }
}

fn point_time(at: i64) -> String {
    let options = DateOptions { date_style: Some(Style::Medium), time_style: Some(Style::Short), ..DateOptions::default() };
    jskit::intl::date(&intl_locale(), &options, at)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RewindOption {
    pub value: RewindScope,
    pub label: String,
    pub detail: String,
    pub enabled: bool,
}

pub fn rewind_options(preview: &RewindPreview) -> Vec<RewindOption> {
    let files = preview.changes.as_ref().map(Vec::len);
    let stat = preview.stat.as_ref().map(|stat| format!(" · +{} −{}", stat.insertions, stat.deletions)).unwrap_or_default();
    let code = match files {
        None => t!("No code state to restore at this point"),
        Some(0) => t!("The code matches that point"),
        Some(count) => t!("Restores {filesCount, plural, one {# file} other {# files}}{stat}", filesCount = count, stat = stat),
    };
    let turns = preview.turns;
    let conversation = if preview.native {
        t!("Removes {turns, plural, one {# message} other {# messages}} from the conversation", turns = turns)
    } else {
        t!(
            "Removes {turns, plural, one {# message} other {# messages}} from the conversation · the earlier conversation continues in a new session that receives it as text",
            turns = turns
        )
    };
    let both = format!("{conversation} · {code}");
    vec![
        RewindOption { value: RewindScope::Conversation, label: t!("Conversation only"), detail: conversation, enabled: true },
        RewindOption { value: RewindScope::Both, label: t!("Conversation and code"), detail: both, enabled: files.is_some() },
        RewindOption { value: RewindScope::Code, label: t!("Code only"), detail: code, enabled: files.is_some_and(|count| count > 0) },
    ]
}

#[component]
fn RewindSheet(session_id: String, on_close: EventHandler<()>) -> Element {
    let intent = use_session_intent();
    let points = use_query::<Vec<RewindPoint>>(intents::SessionRewindPoints::NAME, Some(IDArgs { id: session_id.clone() }));
    let mut point = use_signal(|| None::<RewindPoint>);
    let args = point.read().as_ref().map(|point| SessionRewindPreviewArgs { id: session_id.clone(), item_id: point.item_id.clone() });
    let preview = use_query::<RewindPreview>(intents::SessionRewindPreview::NAME, args);
    let mut scope = use_signal(|| RewindScope::Conversation);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let close = use_hook(|| CopyValue::new(on_close));

    let options = preview.with(|preview| preview.map(rewind_options)).unwrap_or_default();
    let ready = options.iter().any(|option| option.value == scope() && option.enabled);
    let run = move |_| {
        let Some(item_id) = point.peek().as_ref().map(|point| point.item_id.clone()).filter(|_| ready && !*busy.peek()) else { return };
        busy.set(true);
        error.set(None);
        let chosen = *scope.peek();
        if chosen != RewindScope::Code {
            expect_session_switch();
        }
        let rewinding = intent.call::<intents::SessionRewind>(SessionRewindArgs { id: session_id.clone(), item_id, scope: chosen });
        let work = async move {
            rewinding.await.inspect(|()| {
                toast(if chosen == RewindScope::Code { t!("Rewound the code.") } else { t!("Rewound. Edit the message and send it again.") });
            })
        };
        then(work, move |rewound| {
            busy.set(false);
            match rewound {
                Ok(()) => close.peek().call(()),
                Err(cause) => error.set(Some(t!("Couldn't rewind: {cause}", cause = error_message(cause)))),
            }
        });
    };

    let picked = point.read().clone();
    let title = if picked.is_none() { t!("Rewind to before which message?") } else { t!("What do you want to rewind?") };
    let body = match picked {
        None => rewind_points(points, move |candidate| {
            point.set(Some(candidate));
            scope.set(RewindScope::Conversation);
        }),
        Some(picked) => {
            let failure = preview.error();
            let counting = options.is_empty() && failure.is_none();
            rsx! {
                blockquote { class: "rewind-quote", "{picked.text}" }
                if let Some(error) = failure {
                    p { class: "field-error", role: "alert", {t!("Couldn't count what will change: {error}", error = error)} }
                }
                if counting {
                    {busy_note(t!("Counting what will change…"))}
                }
                if !options.is_empty() {
                    div { class: "group", role: "radiogroup", "aria-label": t!("What to rewind"),
                        for option in options {
                            label { key: "{option.value.as_str()}", class: if option.enabled { "group-row " } else { "group-row disabled" },
                                span { class: "row-text",
                                    span { class: "row-title", "{option.label}" }
                                    span { class: "row-sub", "{option.detail}" }
                                }
                                input {
                                    r#type: "radio", class: "check", name: "rewind-scope", value: option.value.as_str(), checked: scope() == option.value,
                                    disabled: !option.enabled, onchange: move |_| scope.set(option.value),
                                }
                            }
                        }
                    }
                }
                div { class: "sheet-actions inline",
                    button { r#type: "button", class: "btn btn-secondary", onclick: move |_| point.set(None), {t!("Another message")} }
                    button { r#type: "button", class: "btn btn-danger", "aria-disabled": (busy() || !ready).then_some("true"), onclick: run,
                        if busy() {
                            span { class: "spinner", "aria-hidden": "true" }
                        }
                        {t!("Rewind")}
                    }
                }
            }
        }
    };
    rsx! {
        Sheet { title, on_close,
            SheetCloser { close }
            if let Some(error) = error() {
                p { class: "field-error", role: "alert", "{error}" }
            }
            {body}
        }
    }
}

fn rewind_points(points: Query<Vec<RewindPoint>>, pick: impl FnMut(RewindPoint) + Clone + 'static) -> Element {
    if let Some(error) = points.error() {
        return rsx! { p { class: "field-error", role: "alert", {t!("Couldn't read the history: {error}", error = error)} } };
    }
    let Some(points) = points.data() else { return busy_note(t!("Reading history…")) };
    if points.is_empty() {
        return rsx! { p { class: "sheet-note", {t!("No messages to rewind to.")} } };
    }
    rsx! {
        div { class: "group rewind-points",
            for candidate in points {
                button {
                    key: "{candidate.item_id}", r#type: "button", class: "group-row",
                    onclick: {
                        let (candidate, mut pick) = (candidate.clone(), pick.clone());
                        move |_| pick(candidate.clone())
                    },
                    span { class: "row-text",
                        span { class: "row-title clamp-2", "{candidate.text}" }
                        span { class: "row-sub", {point_facts(&candidate)} }
                    }
                }
            }
        }
    }
}

fn point_facts(point: &RewindPoint) -> String {
    let checkpoint = if point.code { t!("Code checkpoint") } else { String::new() };
    let time = point.at.map(point_time).unwrap_or_default();
    joined([checkpoint.as_str(), time.as_str()])
}

#[component]
fn SheetCloser(close: CopyValue<EventHandler<()>>) -> Element {
    let current = use_sheet_close();
    let mut close = close;
    close.set(current);
    rsx! {}
}

#[component]
fn PastChat(past: Past) -> Element {
    let intent = use_session_intent();
    let mut busy = use_signal(|| false);
    let Past { hit, archived } = past;
    let args = hit.cwd.clone().map(|cwd| SessionsTranscriptArgs { session_id: hit.session_id.clone(), cwd, agent: hit.agent });
    let transcript = use_query::<SessionTranscript>(intents::SessionsTranscript::NAME, args);

    let resumed = hit.clone();
    let resume = move |_| {
        let Some(cwd) = resumed.cwd.clone().filter(|_| !*busy.peek()) else { return };
        busy.set(true);
        let key = format!("sessions.resumePast:{}", resumed.session_id);
        let args = SessionsResumePastArgs { session_id: resumed.session_id.clone(), cwd, title: Some(resumed.title.clone()), agent: resumed.agent };
        let resuming = intent.call_keyed::<intents::SessionsResumePast>(args, &key);
        let work = async move {
            match resuming.await {
                Ok(opened) => navigate(&Route::session(opened.id), true),
                Err(error) => toast_error(&error, t!("Couldn't resume the session. Make sure the Mac is awake and tap again.")),
            }
        };
        then(work, move |()| busy.set(false));
    };
    let session_id = hit.session_id.clone();
    let unarchive = move |_| {
        let key = format!("sessions.unarchive:{session_id}");
        let unarchiving = intent.call_keyed::<intents::SessionsUnarchive>(SessionsUnarchiveArgs { session_id: session_id.clone() }, &key);
        let work = async move {
            match unarchiving.await {
                Ok(_) => toast(t!("Unarchived.")),
                Err(error) => toast_error(&error, t!("Couldn't unarchive. Tap again.")),
            }
        };
        then(work, |()| {});
    };

    let resumable = hit.cwd.is_some();
    let dock = rsx! {
        div { class: "composer-wrap",
            section { class: "resume-card", "aria-labelledby": "resume-title",
                div { class: "resume-head",
                    Icon { icon: Glyph(History), class_name: "resume-icon" }
                    div { class: "resume-text-box",
                        h2 { id: "resume-title", class: "resume-title", if archived { {t!("Archived session")} } else { {t!("Past session")} } }
                        p { class: "resume-text",
                            if resumable {
                                {t!("Read only. Continue to reopen the conversation in this folder.")}
                            } else {
                                {t!("Can't resume because the folder this session ran in is unknown.")}
                            }
                        }
                    }
                }
                div { class: "resume-actions",
                    if archived {
                        button { r#type: "button", class: "btn has-leading-icon", onclick: unarchive, Icon { icon: Glyph(ArchiveRestore) } {t!("Unarchive")} }
                    }
                    span { class: "spacer" }
                    if resumable {
                        button { r#type: "button", class: "btn btn-primary", "aria-disabled": busy().then_some("true"), onclick: resume,
                            if busy() {
                                span { class: "spinner", "aria-hidden": "true" }
                                {t!("Opening…")}
                            } else {
                                {t!("Continue")}
                            }
                        }
                    }
                }
            }
        }
    };
    let state = if archived { tc!("pwa", "Archive") } else { t!("Past session") };
    let sub = joined([state.as_str(), hit.directory_label.as_str()]);
    let items = use_derived(transcript.version(), |_| transcript.with(|transcript| transcript.map(|transcript| Same::from(transcript.items.clone()))));
    rsx! {
        div { class: "page chat-page",
            PageHeader { title: rsx! { "{hit.title}" }, sub: rsx! { span { class: "page-sub-text", "{sub}" } } }
            if let Some(items) = (*items).clone() {
                Transcript { items, dock }
            } else {
                div { class: "chat-body",
                    div { class: "chat-loading", role: "status",
                        if let Some(error) = transcript.error() {
                            {t!("Couldn't read the past conversation: {error}", error = error)}
                        } else if resumable {
                            span { class: "spinner" }
                            {t!("Reading the past conversation…")}
                        } else {
                            {t!("The folder this session ran in is unknown.")}
                        }
                    }
                    div { class: "dock chrome", div { class: "dock-column", {dock} } }
                }
            }
        }
    }
}
