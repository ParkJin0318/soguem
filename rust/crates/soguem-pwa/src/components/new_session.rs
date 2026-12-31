use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::spawn_forever;
use shared_protocol::intents::{SessionsClose, SessionsOpen};
use shared_protocol::{Intent, LiveSessionsState, SESSIONS_LIVE_TOPIC, SessionOpened, SessionsCloseArgs, SessionsOpenArgs};
use shared_session::TerminalLaunchTarget;
use ui_base::icons::{Folder, Search, X};
use ui_base::prelude::*;
use ui_session::{tilde_path, use_session};

use super::app_mark::AppMark;
use super::composer::{ComposerCard, SendButton, SessionComposer};
use super::icons::{Glyph, Icon};
use super::page_header::PageHeader;
use super::toast::toast_error;
use crate::hooks::{Route, navigate, route_href, use_height_var};
use crate::presence::use_viewing;

const SHOWN_FOLDERS: usize = 80;

#[derive(Clone, PartialEq)]
struct Opened {
    id: String,
    target: TerminalLaunchTarget,
}

#[derive(Clone, Default)]
struct Draft {
    opened: Rc<RefCell<Option<String>>>,
    sent: Rc<Cell<bool>>,
}

impl Draft {
    fn hold(&self, id: Option<String>) {
        self.opened.replace(id);
    }

    fn discard(&self, core: Core) {
        let Some(id) = self.opened.take().filter(|_| !self.sent.get()) else { return };
        if window().location().hash().is_ok_and(|hash| hash == route_href(&Route::session(&id))) {
            return;
        }
        drop(core.intent(SessionsClose::NAME, SessionsCloseArgs { id, discard_worktree: None }, None));
    }
}

pub fn matching_targets(targets: &[TerminalLaunchTarget], needle: &str) -> Vec<TerminalLaunchTarget> {
    let matches =
        |target: &&TerminalLaunchTarget| needle.is_empty() || [&target.label, &target.directory].iter().any(|text| text.to_lowercase().contains(needle));
    targets.iter().filter(matches).cloned().collect()
}

pub fn cursor_at(cursor: i64, length: usize) -> i64 {
    cursor.min((length as i64 - 1).max(0))
}

pub fn cursor_down(at: i64, length: usize) -> i64 {
    (length as i64 - 1).min(at + 1)
}

fn isolated(path: &str) -> String {
    format!("\u{200e}{}\u{200e}", tilde_path(path))
}

#[component]
pub fn NewSession() -> Element {
    let core = use_core();
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let mut query = use_signal(String::new);
    let mut cursor = use_signal(|| 0i64);
    let mut opening = use_signal(|| None::<String>);
    let mut opened = use_signal(|| None::<Opened>);
    let field = use_element();
    let draft = use_hook(Draft::default);
    let needle = use_memo(move || jskit::text::trim(&query.read()).to_lowercase());
    let filtered = use_memo(move || live.read().as_ref().map(|live| matching_targets(&live.launch_targets, &needle.read())).unwrap_or_default());

    let left = draft.clone();
    use_drop(move || left.discard(core));

    let opening_draft = draft.clone();
    let pick = use_callback(move |target: TerminalLaunchTarget| {
        if opening.peek().is_some() {
            return;
        }
        opening.set(Some(target.directory.clone()));
        let draft = opening_draft.clone();
        let args = SessionsOpenArgs { directory: target.directory.clone(), worktree: None };
        let answer = core.intents().call_keyed::<SessionOpened>(SessionsOpen::NAME, args, &format!("sessions.open:{}", target.directory));
        spawn_forever(async move {
            let answer = answer.await;
            let shown = opened.try_peek().is_ok();
            match answer {
                Ok(SessionOpened { id }) if shown => {
                    draft.sent.set(false);
                    draft.hold(Some(id.clone()));
                    opened.set(Some(Opened { id, target }));
                }
                Ok(_) => {}
                Err(error) => toast_error(&error, t!("Couldn't open the session. Make sure the Mac is awake and choose again.")),
            }
            if shown {
                opening.set(None);
            }
        });
    });

    if let Some(Opened { id, target }) = opened() {
        let back = draft.clone();
        let sent = id.clone();
        return rsx! {
            Landing {
                id,
                target,
                on_back: move |()| {
                    back.discard(core);
                    opened.set(None);
                },
                on_sent: move |()| {
                    draft.sent.set(true);
                    navigate(&Route::session(&sent), true);
                },
            }
        };
    }

    let on_search_key = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        let shown = filtered.peek();
        let at = cursor_at(*cursor.peek(), shown.len());
        match event.key() {
            Key::ArrowDown => {
                event.prevent_default();
                cursor.set(cursor_down(at, shown.len()));
            }
            Key::ArrowUp => {
                event.prevent_default();
                cursor.set((at - 1).max(0));
            }
            Key::Enter => {
                let Some(target) = usize::try_from(at).ok().and_then(|at| shown.get(at).cloned()) else { return };
                event.prevent_default();
                pick.call(target);
            }
            Key::Escape if !query.peek().is_empty() => {
                event.halt();
                query.set(String::new());
            }
            _ => {}
        }
    };

    let live = live.read();
    let known = live.as_ref().is_some_and(|live| !live.launch_targets.is_empty());
    let shown = filtered.read();
    let at = cursor_at(cursor(), shown.len());
    let searching = !needle.read().is_empty();
    let root = live.as_ref().and_then(|live| live.launch_targets_title.as_deref()).filter(|_| !shown.is_empty()).map(tilde_path);
    let trimmed = jskit::text::trim(&query.read()).to_owned();
    let busy_with = opening.read();
    rsx! {
        div { class: "page home-page",
            PageHeader { bare: true }
            div { class: "home-scroll",
                div { class: "home-column",
                    div { class: "home-greeting",
                        span { class: "home-mark", AppMark {} }
                        p { class: "home-kicker", {t!("New session")} }
                        h1 { class: "home-title", {t!("Where do you want to start?")} }
                    }

                    if known {
                        div { class: "search home-search",
                            Icon { icon: Glyph(Search) }
                            input {
                                onmounted: field.mount(),
                                r#type: "search",
                                placeholder: t!("Search folders"),
                                value: "{query}",
                                "aria-label": t!("Search folders"),
                                "enterkeyhint": "go",
                                "spellcheck": "false",
                                oninput: move |event| {
                                    query.set(event.value());
                                    cursor.set(0);
                                },
                                onkeydown: on_search_key,
                            }
                            if !query.read().is_empty() {
                                button {
                                    r#type: "button",
                                    class: "icon-btn",
                                    onclick: move |_| {
                                        query.set(String::new());
                                        field.focus();
                                    },
                                    "aria-label": t!("Clear search"),
                                    Icon { icon: Glyph(X) }
                                }
                            }
                        }
                    }

                    if live.is_none() {
                        p { class: "home-note", role: "status",
                            span { class: "spinner", "aria-hidden": "true" }
                            " "
                            {t!("Loading folders…")}
                        }
                    }
                    if live.is_some() && !known {
                        p { class: "home-note",
                            {t!("No folders to choose from. Set a workspace root in soguem settings on the Mac, and the folders under it appear here.")}
                        }
                    }
                    if known && shown.is_empty() {
                        p { class: "home-note", {t!("No folders match “{query}”.", query = trimmed)} }
                    }
                    if let Some(root) = root {
                        p { class: "home-note", "{root}" }
                    }
                    if !shown.is_empty() {
                        ul { class: "home-folders", "aria-label": t!("Folders"),
                            for (index , target) in shown.iter().take(SHOWN_FOLDERS).enumerate() {
                                FolderRow {
                                    key: "{target.directory}",
                                    marked: index as i64 == at && searching,
                                    busy: busy_with.as_ref() == Some(&target.directory),
                                    disabled: busy_with.as_ref().is_some_and(|busy| *busy != target.directory),
                                    on_pick: pick,
                                    target: target.clone(),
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
fn FolderRow(target: TerminalLaunchTarget, marked: bool, busy: bool, disabled: bool, on_pick: EventHandler<TerminalLaunchTarget>) -> Element {
    let tone = if marked { "marked" } else { "" };
    let (label, path) = (target.label.clone(), isolated(&target.directory));
    rsx! {
        li {
            button {
                r#type: "button",
                class: "home-folder {tone}",
                onclick: move |_| on_pick.call(target.clone()),
                "aria-disabled": disabled.then_some("true"),
                "aria-busy": busy.then_some("true"),
                Icon { icon: Glyph(Folder) }
                span { class: "home-folder-text",
                    span { class: "home-folder-name", "{label}" }
                    span { class: "home-folder-path", "{path}" }
                }
                span { class: "home-folder-meta",
                    if busy {
                        span { class: "spinner", "aria-label": t!("Opening") }
                    } else if marked {
                        kbd { "⏎" }
                    }
                }
            }
        }
    }
}

#[component]
fn Landing(id: String, target: TerminalLaunchTarget, on_back: EventHandler<()>, on_sent: EventHandler<()>) -> Element {
    let session = use_session(&id);
    let dock = use_height_var("--dock-h", |_, _| {});
    use_viewing(Some(id.clone()));
    let path = isolated(&target.directory);
    rsx! {
        div { class: "page home-page",
            PageHeader { bare: true }
            div { class: "home-scroll",
                div { class: "home-column landing",
                    div { class: "home-greeting",
                        span { class: "home-mark", AppMark {} }
                        p { class: "home-where",
                            Icon { icon: Glyph(Folder) }
                            span { class: "home-where-name", "{target.label}" }
                            span { class: "home-where-path", "{path}" }
                        }
                        h1 { class: "home-title", {t!("What should it work on?")} }
                        div {
                            button { r#type: "button", class: "btn btn-ghost small home-back", onclick: move |_| on_back.call(()), {t!("Choose another folder")} }
                        }
                    }
                }
            }
            div { class: "dock chrome", onmounted: dock,
                div { class: "dock-column",
                    if let Some(head) = session.head.clone() {
                        SessionComposer { session_id: id, head: (*head).clone(), is_running: session.is_running, on_sent, placeholder: t!("What should it work on?") }
                    } else {
                        ComposerCard {
                            action: rsx! {
                                SendButton { busy: true, disabled: true, label: t!("Starting the session"), on_click: |()| {} }
                            },
                            textarea { class: "composer-input", rows: "1", disabled: true, placeholder: t!("Starting the session…"), "aria-label": t!("First prompt") }
                        }
                    }
                }
            }
        }
    }
}
