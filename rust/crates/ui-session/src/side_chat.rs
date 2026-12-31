use std::rc::Rc;

use shared_protocol::{IDArgs, SessionAsideArgs, SessionHead, intents};
use shared_session::SideExchange;
use ui_base::prelude::*;
use ui_kit::icons::{MessageCircleQuestion, Trash2, X};
use ui_kit::ui::{Text, TextColor, TextType, TextWeight, use_undo_steps};
use ui_kit::{CopyButton, Empty, IconButton, InlineError, Markdown, Size, Spinner};
use wasm_bindgen::JsCast;
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::local::time_label;
use crate::panels::{PanelSnapshot, PanelState, PanelToggleButton, PerSession, use_panel_state};
use crate::use_session::use_session_intent;

const COMPOSING_KEY_CODE: u32 = 229;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SideChatSnapshot {
    pub open: bool,
}

impl PanelSnapshot for SideChatSnapshot {
    fn is_open(&self) -> bool {
        self.open
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }
}

pub type SideChatState = PanelState<SideChatSnapshot>;

thread_local! {
    static SIDE_CHATS: PerSession<Rc<SideChatState>> = PerSession::new(|session_id| PanelState::new(session_id, "side-chat", SideChatSnapshot::default()));
}

pub fn side_chat(session_id: &str) -> Rc<SideChatState> {
    SIDE_CHATS.with(|states| states.get(session_id))
}

pub fn use_side_chat(session_id: &str) -> SideChatSnapshot {
    use_panel_state(&side_chat(session_id))
}

#[component]
pub fn SideChatToggle(session_id: String, head: Option<Rc<SessionHead>>) -> Element {
    let panel = use_side_chat(&session_id);
    let asides = head.as_ref().and_then(|head| head.asides.as_deref()).unwrap_or_default();
    if asides.is_empty() && !panel.open {
        return VNode::empty();
    }
    let waiting = asides.iter().any(|exchange| exchange.answer.is_none() && exchange.failed.is_none());
    let icon = if waiting {
        rsx! { Spinner { size: 14 } }
    } else {
        rsx! { MessageCircleQuestion { size: 16 } }
    };
    let count = asides.len();
    rsx! {
        PanelToggleButton {
            label: t!("Side chat"), pressed: panel.open, icon,
            on_toggle: move |()| side_chat(&session_id).toggle(),
            extra: (count > 0).then(|| rsx! {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{count}" }
            }),
        }
    }
}

#[component]
pub fn SideChatPanel(session_id: String, head: Rc<SessionHead>, is_running: bool, active: bool) -> Element {
    let intent = use_session_intent();
    let mut draft = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let (input, end) = (use_element(), use_element());
    use_undo_steps(input, &draft.read());
    let asides = head.asides.clone().unwrap_or_default();
    let last = asides.last().map(|last| (last.answer.clone(), last.failed.clone()));

    use_layout((asides.len(), last), move || {
        let options = ScrollIntoViewOptions::new();
        options.set_block(ScrollLogicalPosition::End);
        if let Some(end) = end.element() {
            end.scroll_into_view_with_scroll_into_view_options(&options);
        }
    });
    use_layout((active, is_running), move || {
        let focus = (active && is_running).then(|| frame(move || input.focus()));
        move || focus.into_iter().for_each(Frame::cancel)
    });

    let id = session_id.clone();
    let ask = use_callback(move |()| {
        let question = jskit::text::trim(&draft.peek()).to_owned();
        if question.is_empty() || !is_running {
            return;
        }
        draft.set(String::new());
        error.set(None);
        let call = intent.call::<intents::SessionAside>(SessionAsideArgs { id: id.clone(), question: question.clone() });
        spawn(async move {
            if let Err(failure) = call.await {
                error.set(Some(error_message(&failure)));
                draft.set(question);
            }
        });
    });
    let (closed, state, cleared) = (side_chat(&session_id), side_chat(&session_id), IDArgs { id: session_id });
    let press = move |event: KeyboardEvent| {
        let native = event.native().and_then(|native| native.dyn_into::<web_sys::KeyboardEvent>().ok());
        if event.is_composing() || native.is_some_and(|native| native.key_code() == COMPOSING_KEY_CODE) {
            return;
        }
        if event.key() == Key::Enter && !event.modifiers().shift() {
            event.prevent_default();
            ask.call(());
        } else if event.key() == Key::Escape {
            event.prevent_default();
            state.close();
        }
    };
    let placeholder = match (is_running, asides.is_empty()) {
        (false, _) => t!("The session has ended."),
        (true, true) => t!("Ask a quick question…"),
        (true, false) => t!("Ask a follow-up…"),
    };
    rsx! {
        aside { class: "ss-review ss-side-chat", aria_label: t!("Side chat"),
            div { class: "ss-review-head",
                Text { r#type: TextType::Label, weight: TextWeight::Semibold, {t!("Side chat")} }
                span { class: "spacer" }
                if !asides.is_empty() {
                    IconButton {
                        size: Size::Sm, label: t!("Clear side chat"), on_click: move |_| intent.send::<intents::SessionAsideClear>(cleared.clone()),
                        Trash2 { size: 16 }
                    }
                }
                IconButton { size: Size::Sm, label: t!("Close panel"), on_click: move |_| closed.close(), X { size: 16 } }
            }
            div { class: "scroll ss-side-body",
                if asides.is_empty() {
                    Empty {
                        title: t!("Ask a side question."),
                        hint: t!("Answers use this session's conversation, but what you ask and get here isn't added to the main conversation."),
                    }
                }
                for exchange in asides {
                    Exchange { key: "{exchange.id}", exchange }
                }
                div { onmounted: end.mount() }
            }
            if let Some(message) = error() {
                div { class: "ss-side-error", InlineError { message, on_dismiss: move |()| error.set(None) } }
            }
            div { class: "ss-side-input",
                textarea {
                    onmounted: input.mount(), class: "ui-input ss-side-editor", rows: "2", dir: "auto", value: draft(), disabled: !is_running,
                    aria_label: t!("Side question"), placeholder, oninput: move |event| draft.set(event.value()), onkeydown: press,
                }
                Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary,
                    {t!("⏎ ask · ⇧⏎ new line · not added to the main conversation")}
                }
            }
        }
    }
}

#[component]
fn Exchange(exchange: SideExchange) -> Element {
    rsx! {
        article { class: "ss-side-exchange",
            div { class: "ss-side-question",
                span { class: "ss-side-bubble selectable", dir: "auto", "{exchange.question}" }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, {time_label(Some(exchange.asked_at))} }
            }
            if let Some(answer) = exchange.answer {
                div { class: "ss-side-answer",
                    div { class: "selectable", dir: "auto", Markdown { source: answer.clone() } }
                    span { class: "ss-side-tools", CopyButton { text: answer } }
                }
            } else if let Some(failed) = exchange.failed {
                InlineError { message: t!("Couldn't answer · {failed}", failed = failed) }
            } else {
                div { class: "ss-side-waiting", role: "status", Spinner { size: 12 } span { {t!("Answering…")} } }
            }
        }
    }
}
