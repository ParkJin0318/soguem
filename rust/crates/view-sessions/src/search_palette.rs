use shared_protocol::{Intent, SessionsSearchArgs, intents::SessionsSearch};
use shared_session::{LEGACY_AGENT_KIND, SessionSearchHit, SessionSearchResult, agent_label};
use ui_base::prelude::*;
use ui_kit::ui::{
    CommandPaletteEmpty, CommandPaletteFooter, CommandPaletteInput, CommandPaletteItem, CommandPaletteList, Dialog, DialogPosition, DialogPurpose, Kbd, Layout,
    LayoutContent, LayoutFooter, LayoutHeader, SpacingStep, Text, TextColor, TextType,
};
use ui_kit::{Chip, Spinner};
use ui_session::picker_time;

use crate::session_actions::put;

const DEBOUNCE_MS: u32 = 180;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionSearchStart {
    pub query: Option<String>,
    pub directory: Option<String>,
    pub directory_label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down,
    Up,
}

pub fn moved(index: usize, step: Step, count: usize) -> usize {
    match step {
        Step::Down => (index + 1).min(count.saturating_sub(1)),
        Step::Up => index.saturating_sub(1),
    }
}

pub fn hit_key(hit: &SessionSearchHit) -> String {
    format!("{}:{}", hit.agent.unwrap_or(LEGACY_AGENT_KIND).as_str(), hit.session_id)
}

pub fn joined_facts(parts: [Option<&str>; 3]) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

pub fn empty_text(query: &str, scoped: bool) -> String {
    if !query.trim().is_empty() {
        t!("No sessions match “{query}”.", query = query)
    } else if scoped {
        t!("No past sessions ran in this folder.")
    } else {
        t!("No past sessions.")
    }
}

#[component]
pub fn SessionSearchPalette(open: bool, start: Option<SessionSearchStart>, on_close: EventHandler<()>, on_pick: EventHandler<SessionSearchHit>) -> Element {
    let draft = use_signal(String::new);
    let query = use_signal(String::new);
    let index = use_signal(|| 0usize);
    let scoped = use_signal(|| false);
    let timer = use_timer();
    let start = start.unwrap_or_default();

    let first = start.clone();
    use_layout(open, move || {
        if open {
            let text = first.query.unwrap_or_default();
            put(draft, text.clone());
            put(query, text);
            put(scoped, first.directory.is_some());
        }
    });
    use_layout((draft(), open), move || {
        open.then(|| {
            timer.set(DEBOUNCE_MS, move || {
                let text = draft.peek().clone();
                put(query, text);
            });
            move || timer.clear()
        })
    });
    use_layout(open, move || {
        if !open {
            put(draft, String::new());
            put(query, String::new());
            put(index, 0);
        }
    });

    let directory = start.directory.clone().filter(|_| scoped());
    let args = open.then(|| SessionsSearchArgs { query: query(), directory });
    let result = use_query::<SessionSearchResult>(SessionsSearch::NAME, args);
    let version = result.version();
    use_layout(version, move || put(index, 0));
    let loading = result.loading();
    let (hits, partial) = result.with(|data| match data {
        Some(data) => (data.hits.clone(), data.partial == Some(true)),
        None => (Vec::new(), false),
    });

    let pick = use_callback(move |hit: SessionSearchHit| {
        on_pick.call(hit);
        on_close.call(());
    });
    let known = hits.clone();
    let on_key_down = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        let at = *index.peek();
        match event.key() {
            Key::ArrowDown => {
                event.prevent_default();
                put(index, moved(at, Step::Down, known.len()));
            }
            Key::ArrowUp => {
                event.prevent_default();
                put(index, moved(at, Step::Up, known.len()));
            }
            Key::Enter => {
                event.prevent_default();
                if let Some(hit) = known.get(at) {
                    pick.call(hit.clone());
                }
            }
            Key::Escape if !draft.peek().is_empty() => {
                event.prevent_default();
                event.halt();
                put(draft, String::new());
            }
            _ => {}
        }
    };

    let scope_name = start.directory_label.as_ref().map(|label| format!(" · {label}"));
    let header = rsx! {
        LayoutHeader { has_divider: true, padding: SpacingStep::S0,
            CommandPaletteInput {
                value: draft(),
                on_value_change: move |value| put(draft, value),
                on_key_down,
                label: t!("Search past sessions"),
                "data-autofocus": "",
                placeholder: t!("Search past session titles and conversations"),
                end_content: loading.then(|| rsx! { Spinner { size: 12 } }),
            }
            if start.directory.is_some() {
                div { class: "flex items-center gap-1 px-3 pb-2", role: "group", "aria-label": t!("Search scope"),
                    button {
                        r#type: "button",
                        class: classes!("ui-pill", scoped().then_some("bg-raised text-ink")),
                        "aria-pressed": scoped().to_string(),
                        onclick: move |_| put(scoped, true),
                        {t!("This folder")}
                        {scope_name}
                    }
                    button {
                        r#type: "button",
                        class: classes!("ui-pill", (!scoped()).then_some("bg-raised text-ink")),
                        "aria-pressed": (!scoped()).to_string(),
                        onclick: move |_| put(scoped, false),
                        {t!("All folders")}
                    }
                }
            }
        }
    };
    let content = rsx! {
        LayoutContent { padding: SpacingStep::S0, is_scrollable: false,
            CommandPaletteList { label: t!("Past sessions"), class: "max-h-[420px]",
                if hits.is_empty() {
                    CommandPaletteEmpty {
                        if loading {
                            Spinner { size: 16 }
                        } else {
                            {empty_text(&query(), scoped())}
                        }
                    }
                } else {
                    for (at, hit) in hits.into_iter().enumerate() {
                        SearchHit { key: "{hit_key(&hit)}", hit, selected: at == index(), on_point: move |()| put(index, at), on_pick: pick }
                    }
                }
            }
        }
    };
    let footer = rsx! {
        LayoutFooter { has_divider: true, padding: SpacingStep::S0,
            CommandPaletteFooter {
                span { class: "min-w-0 flex-1 truncate",
                    if partial {
                        {t!("Only part of the recent history was scanned.")}
                    } else {
                        {t!("Past Claude and Antigravity sessions")}
                    }
                }
                span { class: "flex items-center gap-1", Kbd { keys: "↑" } Kbd { keys: "↓" } {t!("Move")} }
                span { class: "flex items-center gap-1", Kbd { keys: "↩" } {t!("Open")} }
                span { class: "flex items-center gap-1", Kbd { keys: "esc" }
                    if draft.read().is_empty() {
                        {t!("Close")}
                    } else {
                        {t!("Clear")}
                    }
                }
            }
        }
    };

    rsx! {
        Dialog {
            is_open: open,
            on_open_change: move |next: bool| {
                if !next {
                    on_close.call(());
                }
            },
            purpose: DialogPurpose::Info,
            width: 600,
            padding: SpacingStep::S0,
            position: DialogPosition { top: Some("max(48px, 14vh)".into()), ..Default::default() },
            aria_label: t!("Search past sessions"),
            Layout { header, content, footer }
        }
    }
}

#[component]
fn SearchHit(hit: SessionSearchHit, selected: bool, on_point: EventHandler<()>, on_pick: EventHandler<SessionSearchHit>) -> Element {
    let time = picker_time(Some(hit.modified_at.0 as i64), jskit::time::now_ms());
    let facts = joined_facts([Some(&hit.directory_label), Some(&time), hit.snippet.as_deref()]);
    let (title, agent, session_id) = (hit.title.clone(), hit.agent, hit.session_id.clone());
    rsx! {
        CommandPaletteItem {
            value: session_id,
            is_selected: selected,
            on_mouse_move: move |_| on_point.call(()),
            on_select: move |_: String| on_pick.call(hit.clone()),
            div { class: "flex min-w-0 flex-1 flex-col gap-0.5",
                div { class: "flex min-w-0 items-center gap-2",
                    Text { r#type: TextType::Label, max_lines: 1, class: "min-w-0 flex-1", {title} }
                    if let Some(agent) = agent {
                        Chip { {agent_label(agent)} }
                    }
                }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, {facts} }
            }
        }
    }
}
