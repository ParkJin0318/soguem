use shared_protocol::{SessionFilesArgs, SessionMentionCandidate, SessionPeersArgs, intents};
use shared_session::{CommandCatalog, CommandEntry};
use ui_base::prelude::*;
use ui_kit::icons::{File as FileIcon, MessagesSquare};
use ui_kit::ui::{Item, ItemDensity, ItemLayout, Text, TextColor, TextType, TextWeight};

use crate::composer_panels::{SlidePanel, show_index};
use crate::local::{file_name, mention_at};
use crate::use_session::use_session_intent;

#[derive(Clone, Debug, PartialEq)]
pub enum Suggestion {
    Command { entry: CommandEntry, alias: Option<String> },
    File { path: String },
    Session { session: SessionMentionCandidate },
}

impl Suggestion {
    fn id(&self) -> String {
        match self {
            Suggestion::Command { entry, .. } => format!("c:{}", entry.name),
            Suggestion::File { path } => format!("f:{path}"),
            Suggestion::Session { session } => format!("s:{}", session.id),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Suggestions {
    pub items: Vec<Suggestion>,
    pub selected_index: Option<usize>,
    draft: String,
    index: Signal<usize>,
    dismissed: Signal<Option<String>>,
}

impl Suggestions {
    pub fn selected(&self) -> Option<&Suggestion> {
        self.items.get(self.selected_index?)
    }

    pub fn hover(&self, index: usize) {
        let mut own = self.index;
        if *own.peek() != index {
            own.set(index);
        }
    }

    pub fn step(&self, delta: i64) {
        let Some(selected) = self.selected_index else { return };
        self.hover((selected as i64 + delta).rem_euclid(self.items.len() as i64) as usize);
    }

    pub fn dismiss(&self) {
        let mut dismissed = self.dismissed;
        dismissed.set(Some(self.draft.clone()));
    }

    pub fn restore(&self) {
        let mut dismissed = self.dismissed;
        if dismissed.peek().is_some() {
            dismissed.set(None);
        }
    }
}

/// Commands for a draft that begins with `/`, files and sessions for an `@` before the caret.
/// `caret` counts UTF-16 units; `None` stands for the end of the draft.
pub fn use_suggestions(session_id: &str, draft: &str, caret: Option<i64>, picking: bool, commands: &[CommandEntry]) -> Suggestions {
    let intent = use_session_intent();
    let mut index = use_signal(|| 0usize);
    let mut files = use_signal(Vec::<String>::new);
    let mut sessions = use_signal(Vec::<SessionMentionCandidate>::new);
    let mut dismissed = use_signal(|| None::<String>);

    use_layout(draft.to_owned(), {
        let draft = draft.to_owned();
        move || {
            if *index.peek() != 0 {
                index.set(0);
            }
            if dismissed.peek().as_ref().is_some_and(|known| *known != draft) {
                dismissed.set(None);
            }
        }
    });

    let caret = caret.unwrap_or_else(|| jskit::text::len(draft) as i64);
    let mention = if picking { None } else { mention_at(draft, caret).map(|mention| mention.query) };
    use_layout((intent, session_id.to_owned(), mention.clone()), {
        let (id, mention) = (session_id.to_owned(), mention.clone());
        move || {
            let query = mention?;
            let found = intent.call::<intents::SessionFiles>(SessionFilesArgs { id: id.clone(), query: query.clone() });
            let peers = intent.call::<intents::SessionPeers>(SessionPeersArgs { id, query });
            let tasks = [spawn(async move { files.set(found.await.unwrap_or_default()) }), spawn(async move { sessions.set(peers.await.unwrap_or_default()) })];
            Some(move || tasks.into_iter().for_each(|task| task.cancel()))
        }
    });

    let items = if picking || dismissed.read().as_deref() == Some(draft) {
        Vec::new()
    } else {
        let commands = CommandCatalog::completions(draft, commands);
        if !commands.is_empty() {
            commands.into_iter().map(|found| Suggestion::Command { entry: found.entry, alias: found.alias }).collect()
        } else if mention.is_some() {
            let sessions = sessions.read().iter().cloned().map(|session| Suggestion::Session { session }).collect::<Vec<_>>();
            sessions.into_iter().chain(files.read().iter().cloned().map(|path| Suggestion::File { path })).collect()
        } else {
            Vec::new()
        }
    };
    let selected_index = items.len().checked_sub(1).map(|last| index().min(last));
    Suggestions { items, selected_index, draft: draft.to_owned(), index, dismissed }
}

#[component]
pub fn SuggestionPanel(suggestions: Suggestions, on_accept: EventHandler<Suggestion>) -> Element {
    let list = use_element();
    let selected = suggestions.selected_index;
    let shown = selected.map_or(-1, |index| index as i64);
    use_layout(shown, move || show_index(list, shown));
    let commands = matches!(suggestions.items.first(), Some(Suggestion::Command { .. }));
    let hovered = suggestions.clone();
    let on_hover = use_callback(move |index: usize| hovered.hover(index));
    rsx! {
        SlidePanel {
            if commands {
                div { class: "ss-panel-head",
                    Text { r#type: TextType::Label, weight: TextWeight::Semibold, max_lines: 1, {t!("Commands")} }
                    span { class: "spacer" }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ss-panel-keys", {t!("Type to filter · ↑↓ choose · ⏎ fill · esc close")} }
                }
            }
            div { onmounted: list.mount(), class: "ss-panel-list", role: "listbox",
                for (index, (key, item)) in with_keys(suggestions.items, Suggestion::id).into_iter().enumerate() {
                    SuggestionRow { key: "{key}", item, index, highlighted: selected == Some(index), on_hover, on_accept }
                }
            }
        }
    }
}

#[component]
fn SuggestionRow(item: Suggestion, index: usize, highlighted: bool, on_hover: EventHandler<usize>, on_accept: EventHandler<Suggestion>) -> Element {
    let (start_content, label, description) = match &item {
        Suggestion::Command { entry, alias } => (
            None,
            rsx! {
                span { class: "ss-suggest-name",
                    "/"
                    "{entry.name}"
                    if let Some(alias) = alias {
                        span { class: "ss-suggest-hint", " (" "{alias}" ")" }
                    }
                    if !entry.argument_hint.is_empty() {
                        span { class: "ss-suggest-hint", " " "{entry.argument_hint}" }
                    }
                }
            },
            rsx! { "{entry.description}" },
        ),
        Suggestion::Session { session } => (
            Some(rsx! { MessagesSquare { size: 14 } }),
            rsx! { span { class: "ss-suggest-name", "{session.title}" } },
            rsx! { {t!("Session · {detail}", detail = &session.detail)} },
        ),
        Suggestion::File { path } => (
            Some(rsx! { FileIcon { size: 14 } }),
            rsx! { span { class: "ss-suggest-name", {file_name(path)} } },
            rsx! { span { class: "ss-truncate-head", bdi { "{path}" } } },
        ),
    };
    rsx! {
        Item {
            role: "option", "aria-selected": highlighted.to_string(), density: ItemDensity::Compact, layout: ItemLayout::Inline, "data-index": index.to_string(),
            is_highlighted: highlighted, label_lines: 1, description_lines: 1,
            on_mouse_down: move |event: MouseEvent| event.prevent_default(),
            on_mouse_enter: move |_| on_hover.call(index),
            on_click: move |_| on_accept.call(item.clone()),
            start_content, label, description,
        }
    }
}
