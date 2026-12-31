use shared_protocol::{LiveSessionsState, SESSIONS_LIVE_TOPIC};
use shared_session::TerminalLaunchTarget;
use ui_base::prelude::*;
use ui_kit::icons::{Folder, FolderOpen, GitBranch, History};
use ui_kit::ui::{ButtonSize, ItemDensity, Kbd, List, ListItem, Text, TextColor, TextType, ToggleButton};
use ui_kit::{Button, Rise, RiseScope, Size, Spinner, TextField};
use ui_session::{SessionMascot, tilde_path};

use crate::session_actions::put;
use crate::sessions_context::use_sessions;

pub fn found_targets(targets: &[TerminalLaunchTarget], query: &str) -> Vec<TerminalLaunchTarget> {
    let needle = query.trim().to_lowercase();
    targets.iter().filter(|target| target.label.to_lowercase().contains(&needle)).cloned().collect()
}

pub fn cursor_at(cursor: i64, count: usize) -> i64 {
    cursor.min((count as i64 - 1).max(0))
}

pub fn cursor_down(at: i64, count: usize) -> i64 {
    (count as i64 - 1).min(at + 1)
}

pub fn cursor_up(at: i64) -> i64 {
    (at - 1).max(0)
}

#[component]
pub fn SessionHome(active: bool) -> Element {
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let actions = use_sessions().actions;
    let starting = actions.starting();
    let query = use_signal(String::new);
    let cursor = use_signal(|| 0i64);
    let opening = use_signal(|| None::<String>);
    let field = use_element();
    let focused = use_pane_focused();

    let live = live.read();
    let known = live.is_some();
    let targets: &[TerminalLaunchTarget] = live.as_ref().map(|live| live.launch_targets.as_slice()).unwrap_or_default();
    let title = live.as_ref().and_then(|live| live.launch_targets_title.clone());
    let filtering = !query.read().trim().is_empty();
    let shown = found_targets(targets, &query.read());
    let at = cursor_at(cursor(), shown.len());

    use_layout((active, focused), move || {
        if active && focused {
            field.focus();
        }
    });
    use_layout(starting, move || {
        if !starting {
            put(opening, None);
        }
    });

    let open = use_callback(move |directory: String| {
        if actions.starting() {
            return;
        }
        put(opening, Some(directory.clone()));
        actions.start(&directory, actions.worktree(), actions.continue_latest());
    });

    let count = shown.len();
    let picked = usize::try_from(at).ok().and_then(|at| shown.get(at)).map(|target| target.directory.clone());
    let on_key_down = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        match event.key() {
            Key::ArrowDown => {
                event.prevent_default();
                put(cursor, cursor_down(at, count));
            }
            Key::ArrowUp => {
                event.prevent_default();
                put(cursor, cursor_up(at));
            }
            Key::Enter => {
                if let Some(directory) = picked.clone() {
                    event.prevent_default();
                    open.call(directory);
                }
            }
            _ => {}
        }
    };
    let current = opening();
    let has_shell = shell::bridge().is_some();

    rsx! {
        div { class: "ss-home",
            div { class: "ss-home-drag" }
            div { class: "ss-home-scroll",
                div { class: "ss-home-column",
                    Rise { index: 0, class: "ss-home-greeting",
                        SessionMascot { active }
                        div { class: "ss-home-where",
                            Text { r#type: TextType::Large, r#as: "h2", max_lines: 1, {t!("New session")} }
                        }
                        Text { r#type: TextType::Display2, r#as: "h1", {t!("Where do you want to start?")} }
                    }
                    if !targets.is_empty() {
                        Rise { index: 1,
                            TextField {
                                reference: field,
                                value: query(),
                                placeholder: t!("Find a folder"),
                                aria_label: t!("Find a folder"),
                                spell_check: false,
                                on_change: move |value| {
                                    put(query, value);
                                    put(cursor, 0);
                                },
                                on_key_down,
                            }
                        }
                    }
                    if targets.is_empty() {
                        Text { r#as: "p", r#type: TextType::Body, color: TextColor::Secondary, class: "ss-home-note",
                            if known {
                                {t!("No folders were found in the workspace root. Choose a folder yourself.")}
                            } else {
                                {t!("Looking for folders…")}
                            }
                        }
                    } else if shown.is_empty() {
                        Text { r#as: "p", r#type: TextType::Body, color: TextColor::Secondary, class: "ss-home-note",
                            {tc!("sessions", "No folders match “{query}”.", query = query.read().trim())}
                        }
                    } else {
                        RiseScope { from: 2,
                            List {
                                density: ItemDensity::Compact,
                                class: "ss-home-folders",
                                header: title.map(|title| rsx! {
                                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "ss-home-root", {tilde_path(&title)} }
                                }),
                                for (index, target) in shown.into_iter().enumerate() {
                                    FolderItem {
                                        key: "{target.directory}",
                                        disabled: starting && current.as_ref() != Some(&target.directory),
                                        marked: index as i64 == at && filtering,
                                        opening: current.as_ref() == Some(&target.directory),
                                        target,
                                        on_open: open,
                                    }
                                }
                            }
                        }
                    }
                    Rise { index: 3, class: "ss-home-options",
                        if has_shell {
                            Button {
                                size: Size::Sm,
                                pending: starting && opening.read().is_none(),
                                disabled: starting,
                                on_click: move |_| actions.choose_folder(),
                                FolderOpen { size: 16 }
                                {t!("Choose folder…")}
                            }
                        }
                        span { class: "spacer" }
                        ToggleButton {
                            size: ButtonSize::Sm,
                            label: t!("Start in worktree"),
                            icon: rsx! { GitBranch { size: 16 } },
                            is_pressed: actions.worktree(),
                            on_pressed_change: move |_| actions.toggle_worktree(),
                        }
                        ToggleButton {
                            size: ButtonSize::Sm,
                            label: t!("Continue latest conversation"),
                            icon: rsx! { History { size: 16 } },
                            is_pressed: actions.continue_latest(),
                            on_pressed_change: move |_| actions.toggle_continue_latest(),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn FolderItem(target: TerminalLaunchTarget, disabled: bool, marked: bool, opening: bool, on_open: EventHandler<String>) -> Element {
    let end_content = if opening { Some(rsx! { Spinner { size: 12 } }) } else { marked.then(|| rsx! { Kbd { keys: "⏎" } }) };
    let directory = target.directory.clone();
    rsx! {
        ListItem {
            item_key: target.directory,
            class: "ss-home-folder",
            is_disabled: disabled,
            is_selected: marked,
            on_click: move |_| on_open.call(directory.clone()),
            start_content: rsx! { Folder { size: 16 } },
            label: rsx! { {target.label} },
            end_content,
        }
    }
}
