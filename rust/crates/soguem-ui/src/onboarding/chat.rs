use dioxus::prelude::*;
use serde_json::json;
use shared_base::{error_message, t};
use shared_content::A2UISurface;
use shared_protocol::models::ThemeSettings;
use shared_protocol::protocol::app::AppStateValue;
use shared_protocol::protocol::onboarding::{
    ONBOARDING_CHAT_STREAM_EVENT, ONBOARDING_INTENTS, OnboardingChatActionArgs, OnboardingChatAvailability, OnboardingChatItem, OnboardingChatSendArgs,
    OnboardingChatStatus, OnboardingChatStreamEvent, OnboardingChatValue, OnboardingNoticeTone, OnboardingStep, OnboardingStepState, OnboardingSurfaceState,
};
use ui_base::{use_core, use_core_event, use_layout};
use ui_kit::genui::a2ui::{A2UIActionReply, A2UIPress, A2UISurfaceView};
use ui_kit::icons::{CircleAlert, ListChecks, Minus, PanelRight};
use ui_kit::ui::{
    Card, CardVariant, ChatBubbleVariant, ChatComposer, ChatComposerStatus, ChatDensity, ChatLayout, ChatMessage, ChatMessageBubble, ChatMessageList,
    ChatMessageSender, ChatStatusPosition, ChatStatusType, ChatSystemMessage, CrossAlign, Drawer, DrawerSide, EntryAnimationPreset, HStack, Heading, Layout,
    LayoutContent, LayoutHeader, LayoutHeight, LayoutPanel, StackItem, StackItemSize, Step, StepIndicator, Stepper, StepperCollapsedVariant, StepperDensity,
    StepperHorizontalOptions, Text, TextColor, TextType, VStack, use_entry_animation, use_media_query,
};
use ui_kit::{Button, IconButton, InlineError, Markdown, Size, Spinner};

use super::catalog::{ONBOARDING_RENDERERS, OnboardingCatalogProvider, OnboardingCatalogValue};
use super::draft::{DraftPatch, use_draft};
use super::form::FormStepID;
use super::mark::{AppMark, MarkMotion};
use super::summary::SetupSummary;

const SUMMARY_BESIDE: &str = "(min-width: 1081px)";

type Press = Callback<OnboardingChatActionArgs, A2UIActionReply>;

jskit::string_enum! {
    enum CardState { Open = "open", Answered = "answered", Closed = "closed", Streaming = "streaming" }
}

impl From<OnboardingSurfaceState> for CardState {
    fn from(state: OnboardingSurfaceState) -> Self {
        match state {
            OnboardingSurfaceState::Open => Self::Open,
            OnboardingSurfaceState::Answered => Self::Answered,
            OnboardingSurfaceState::Closed => Self::Closed,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Turn {
    Agent { id: String, parts: Vec<OnboardingChatItem> },
    Other(OnboardingChatItem),
}

impl Turn {
    fn id(&self) -> &str {
        match self {
            Self::Agent { id, .. } => id,
            Self::Other(item) => item.id(),
        }
    }
}

fn turns_of(items: Vec<OnboardingChatItem>) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    for item in items {
        if !matches!(item, OnboardingChatItem::Agent { .. } | OnboardingChatItem::Surface { .. }) {
            turns.push(Turn::Other(item));
        } else if let Some(Turn::Agent { parts, .. }) = turns.last_mut() {
            parts.push(item);
        } else {
            turns.push(Turn::Agent { id: item.id().to_owned(), parts: vec![item] });
        }
    }
    turns
}

fn active_step(steps: &[OnboardingStep]) -> usize {
    let first = |state| steps.iter().position(|step| step.state == state);
    first(OnboardingStepState::Current).or_else(|| first(OnboardingStepState::Todo)).unwrap_or(steps.len())
}

#[component]
fn SurfaceCard(surface: A2UISurface, state: CardState, on_action: Option<Press>) -> Element {
    let surface_id = surface.surface_id.clone();
    let press = use_callback(move |A2UIPress { component_id, data_model }: A2UIPress| -> A2UIActionReply {
        match on_action {
            Some(on_action) => on_action.call(OnboardingChatActionArgs { surface_id: surface_id.clone(), component_id, data_model }),
            None => Box::pin(async { Ok(()) }),
        }
    });
    rsx! {
        Card { variant: CardVariant::Transparent, padding: 4, class: "ob-surface", "data-state": state.as_str(),
            A2UISurfaceView {
                surface,
                registry: &*ONBOARDING_RENDERERS,
                locked: matches!(state, CardState::Answered | CardState::Closed),
                streaming: state == CardState::Streaming,
                on_action: on_action.map(|_| press),
            }
            if state == CardState::Closed {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, r#as: "div", class: "ob-surface-note",
                    {t!("Closed because the conversation moved on.")}
                }
            }
        }
    }
}

#[component]
fn AgentTurn(children: Element) -> Element {
    let avatar = rsx! { span { class: "ob-avatar", "aria-hidden": "true", AppMark { size: 16 } } };
    rsx! { ChatMessage { sender: ChatMessageSender::Assistant, avatar, {children} } }
}

#[component]
fn UserTurn(metadata: Option<Element>, children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::SlideUp);
    rsx! {
        ChatMessage { sender: ChatMessageSender::User, class: entry.map(str::to_owned),
            ChatMessageBubble { metadata, {children} }
        }
    }
}

#[component]
fn Notice(icon: Option<Element>, children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::FadeIn);
    rsx! { ChatSystemMessage { icon, class: entry.map(str::to_owned), {children} } }
}

#[component]
fn AgentText(source: String, #[props(default)] fade_in: bool) -> Element {
    rsx! {
        ChatMessageBubble { variant: ChatBubbleVariant::Ghost,
            div { class: "selectable ob-agent", Markdown { source, fade_in } }
        }
    }
}

#[component]
fn AgentSurface(surface: A2UISurface, state: CardState, on_action: Option<Press>) -> Element {
    rsx! {
        ChatMessageBubble { variant: ChatBubbleVariant::Ghost, width: "100%", SurfaceCard { surface, state, on_action } }
    }
}

#[component]
fn AgentPartView(part: OnboardingChatItem, on_action: Press) -> Element {
    match part {
        OnboardingChatItem::Agent { text, .. } => rsx! { AgentText { source: text } },
        OnboardingChatItem::Surface { surface, state, .. } => rsx! { AgentSurface { surface, state: CardState::from(state), on_action } },
        _ => VNode::empty(),
    }
}

#[component]
fn OtherTurn(item: OnboardingChatItem) -> Element {
    match item {
        OnboardingChatItem::Human { text, .. } => rsx! { UserTurn { span { class: "selectable", "{text}" } } },
        OnboardingChatItem::Action { label, changes, .. } => {
            let metadata = (!changes.is_empty()).then(|| {
                let changes = changes.join(" · ");
                rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{changes}" } }
            });
            rsx! { UserTurn { metadata, "{label}" } }
        }
        OnboardingChatItem::Notice { text, tone, .. } => {
            let icon = (tone == OnboardingNoticeTone::Error).then(|| {
                rsx! { CircleAlert { size: 14, class: "ob-state-mark", "data-state": "error", "aria-hidden": "true" } }
            });
            rsx! { Notice { icon, "{text}" } }
        }
        _ => VNode::empty(),
    }
}

#[component]
fn TurnView(turn: Turn, live: Option<Element>, on_action: Press) -> Element {
    match turn {
        Turn::Agent { parts, .. } => rsx! {
            AgentTurn {
                for part in parts {
                    AgentPartView { key: "{part.id()}", part, on_action }
                }
                {live}
            }
        },
        Turn::Other(item) => rsx! { OtherTurn { item } },
    }
}

#[component]
fn Steps(steps: Vec<OnboardingStep>) -> Element {
    rsx! {
        Stepper {
            active_step: active_step(&steps) as i64,
            label: t!("Setup steps"),
            density: StepperDensity::Compact,
            class: "ob-steps",
            horizontal_options: StepperHorizontalOptions { minimum_step_width: 88.0, collapsed_variant: StepperCollapsedVariant::WithLabel },
            for (index, step) in steps.into_iter().enumerate() {
                Step {
                    key: "{step.id}",
                    step: index as i64,
                    label: step.title,
                    is_disabled: step.state == OnboardingStepState::Skipped,
                    indicator: if step.state == OnboardingStepState::Skipped {
                        StepIndicator::Node(rsx! { Minus { size: 12, "aria-label": t!("Skipped") } })
                    } else {
                        StepIndicator::Auto
                    },
                }
            }
        }
    }
}

#[component]
fn Landing() -> Element {
    rsx! {
        VStack { gap: 2, class: "ob-chat-landing",
            AppMark { size: 40, motion: MarkMotion::Drop }
            Heading { level: 2, {t!("Set up through a conversation")} }
            Text { r#type: TextType::Body, color: TextColor::Secondary, r#as: "p", class: "ob-keep ob-chat-landing-lead",
                {t!("It looks over this Mac, then asks one thing at a time. What you choose collects in the setup summary, and you can switch to the form at any time.")}
            }
        }
    }
}

#[component]
fn Live(stream: OnboardingChatStreamEvent, waiting: Option<String>) -> Element {
    rsx! {
        if let Some(text) = stream.text {
            AgentText { source: text.text, fade_in: true }
        }
        if let Some(surface) = stream.surface {
            AgentSurface { surface: surface.surface, state: CardState::Streaming }
        }
        if let Some(waiting) = waiting {
            ChatMessageBubble { variant: ChatBubbleVariant::Ghost,
                HStack { gap: 2, v_align: CrossAlign::Center,
                    Spinner { size: 12 }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{waiting}" }
                }
            }
        }
    }
}

#[component]
pub fn OnboardingChatView(app: AppStateValue, chat: OnboardingChatValue, on_form: EventHandler<Option<FormStepID>>) -> Element {
    let core = use_core();
    let drafted = use_draft();
    let mut stream = use_signal(OnboardingChatStreamEvent::default);
    let mut text = use_signal(String::new);
    let mut send_error = use_signal(|| None::<String>);
    let mut starting = use_signal(|| false);
    let mut summary_open = use_signal(|| false);
    let beside = use_media_query(SUMMARY_BESIDE);
    use_core_event::<Option<OnboardingChatStreamEvent>>(ONBOARDING_CHAT_STREAM_EVENT, move |value| stream.set(value.unwrap_or_default()));

    let begin = use_callback(move |()| {
        let reply = core.intent(ONBOARDING_INTENTS.chat_start, json!({}), None);
        spawn(async move {
            if let Err(error) = reply.await {
                send_error.set(Some(error_message(error)));
            }
            starting.set(false);
        });
    });
    let mut opened = use_hook(|| CopyValue::new(false));
    let opens = matches!(chat.availability, OnboardingChatAvailability::Ready { .. }) && chat.status == OnboardingChatStatus::Idle;
    use_layout((core, opens), move || {
        if opens && !*opened.peek() {
            opened.set(true);
            begin.call(());
        }
    });

    let send = use_callback(move |value: String| {
        send_error.set(None);
        let reply = core.intent(ONBOARDING_INTENTS.chat_send, OnboardingChatSendArgs { text: value.clone() }, None);
        spawn(async move {
            if let Err(error) = reply.await {
                if text.peek().is_empty() {
                    text.set(value);
                }
                send_error.set(Some(error_message(error)));
            }
        });
    });
    let action: Press = use_callback(move |args: OnboardingChatActionArgs| -> A2UIActionReply {
        let reply = core.intent(ONBOARDING_INTENTS.chat_action, args, None);
        Box::pin(async move { reply.await.map(drop) })
    });
    let retry = use_callback(move |()| {
        starting.set(true);
        send_error.set(None);
        begin.call(());
    });
    let change = drafted.change;
    let to_theme = use_callback(move |theme: ThemeSettings| change.call(DraftPatch { theme: Some(theme), ..DraftPatch::default() }));
    let to_step = use_callback(move |step: FormStepID| {
        summary_open.set(false);
        on_form.call(Some(step));
    });
    let fill = use_callback(move |step: FormStepID| on_form.call(Some(step)));

    let thinking = chat.status == OnboardingChatStatus::Thinking;
    let failed = chat.status == OnboardingChatStatus::Failed;
    let fresh = chat.items.is_empty();
    let turns = turns_of(chat.items);
    let streaming = stream.read().text.is_some() || stream.read().surface.is_some();
    let waiting = (chat.status == OnboardingChatStatus::Idle || thinking) && !streaming;
    let waiting_text = waiting.then(|| if fresh { t!("Looking over this Mac and preparing the first question…") } else { t!("Thinking…") });
    let live = (streaming || waiting).then(|| rsx! { Live { stream: stream(), waiting: waiting_text } });
    let last = turns.len().saturating_sub(1);
    let ends_with_agent = matches!(turns.last(), Some(Turn::Agent { .. }));
    let failure = failed.then(|| chat.failure.unwrap_or_else(|| t!("The conversation stopped.")));
    let progress = chat.progress;
    let open = summary_open();

    let summary = drafted.draft.clone().map(|draft| {
        rsx! {
            SetupSummary { app: app.clone(), draft, checklist: drafted.checklist.clone(), on_form: to_step, on_theme: to_theme }
        }
    });
    let panel = summary.clone().filter(|_| beside).map(|summary| {
        rsx! {
            LayoutPanel { width: 320, padding: 0, has_divider: true, role: "complementary", label: t!("Setup summary"), {summary} }
        }
    });
    let composer = rsx! {
        ChatComposer {
            value: text(),
            on_change: move |next| text.set(next),
            on_submit: send,
            is_disabled: failed,
            is_stop_shown: thinking,
            on_stop: move |()| core.intents().send(ONBOARDING_INTENTS.chat_stop, json!({})),
            placeholder: if failed {
                t!("The conversation stopped. Click Try again or continue with the form.")
            } else {
                t!("Ask or answer here. You can also say “use the defaults”.")
            },
            status: send_error().map(|message| ChatComposerStatus { r#type: ChatStatusType::Error, message: Some(message) }),
            status_position: ChatStatusPosition::Top,
        }
    };
    rsx! {
        Layout {
            height: LayoutHeight::Fill,
            class: "ob-page",
            header: rsx! {
                LayoutHeader { has_divider: true, padding: 3, class: "ob-chat-head",
                    HStack { gap: 3, v_align: CrossAlign::Center,
                        HStack { gap: 2, v_align: CrossAlign::Center, class: "ob-chat-brand",
                            AppMark { size: 20 }
                            Text { r#type: TextType::Label, {t!("First-time setup")} }
                        }
                        StackItem { size: StackItemSize::Fill, class: "ob-steps-slot", Steps { steps: progress.steps } }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "ob-progress",
                            {t!("Fields filled {filled}/{fields}", filled = progress.filled, fields = progress.fields)}
                        }
                        if !beside {
                            IconButton {
                                label: if open { t!("Close summary") } else { t!("Setup summary") },
                                aria_pressed: open,
                                on_click: move |_| summary_open.toggle(),
                                PanelRight { size: 16 }
                            }
                        }
                        Button { size: Size::Sm, on_click: move |_| on_form.call(None),
                            ListChecks { size: 16 }
                            {t!("View as form")}
                        }
                    }
                }
            },
            content: rsx! {
                LayoutContent { padding: 0, is_scrollable: false, class: "ob-chat-main",
                    if let Some(draft) = drafted.draft {
                        OnboardingCatalogProvider { value: OnboardingCatalogValue { app, draft, checklist: drafted.checklist, on_form: fill },
                            ChatLayout { density: ChatDensity::Spacious, class: "ob-chat-layout", composer,
                                ChatMessageList { is_streaming: streaming,
                                    if fresh {
                                        Landing {}
                                    }
                                    for (index, turn) in turns.into_iter().enumerate() {
                                        TurnView { key: "{turn.id()}", live: live.clone().filter(|_| index == last), turn, on_action: action }
                                    }
                                    if let Some(live) = live.filter(|_| !ends_with_agent) {
                                        AgentTurn { {live} }
                                    }
                                    if let Some(message) = failure {
                                        InlineError { message, on_retry: (!starting()).then_some(retry) }
                                    }
                                }
                            }
                        }
                    } else {
                        div { class: "ob-loading", Spinner {} }
                    }
                }
            },
            end: panel,
        }
        if let Some(summary) = summary.filter(|_| !beside) {
            Drawer {
                is_open: open,
                on_open_change: move |next| summary_open.set(next),
                side: DrawerSide::End,
                width: 340,
                padding: 0,
                label: t!("Setup summary"),
                {summary}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(value: serde_json::Value) -> Vec<OnboardingChatItem> {
        serde_json::from_value(value).unwrap()
    }

    fn surface(id: &str) -> serde_json::Value {
        json!({ "kind": "surface", "id": id, "state": "open", "surface": { "surfaceId": id, "catalogId": "c", "components": {}, "dataModel": {} } })
    }

    fn step(id: &str, state: &str) -> OnboardingStep {
        serde_json::from_value(json!({ "id": id, "title": id, "state": state })).unwrap()
    }

    #[test]
    fn 이어진_말과_화면은_한_차례로_묶고_첫_항목의_id_를_쓴다() {
        let turns = turns_of(items(json!([
            { "kind": "agent", "id": "1", "text": "안녕하세요" }, surface("2"),
            { "kind": "action", "id": "3", "label": "다음", "changes": [] },
            surface("4"), { "kind": "agent", "id": "5", "text": "이어 갑니다" },
            { "kind": "notice", "id": "6", "text": "끊겼습니다", "tone": "error" },
            { "kind": "human", "id": "7", "text": "네" },
        ])));
        let shape: Vec<(&str, usize)> = turns.iter().map(|turn| (turn.id(), if let Turn::Agent { parts, .. } = turn { parts.len() } else { 0 })).collect();
        assert_eq!(shape, [("1", 2), ("3", 0), ("4", 2), ("6", 0), ("7", 0)]);
        assert_eq!(turns_of(Vec::new()), []);
    }

    #[test]
    fn 지금_단계는_current_다음_첫_todo_다음_끝이다() {
        assert_eq!(active_step(&[step("work", "done"), step("modules", "todo"), step("values", "current")]), 2);
        assert_eq!(active_step(&[step("work", "done"), step("modules", "skipped"), step("values", "todo"), step("ready", "todo")]), 2);
        assert_eq!(active_step(&[step("work", "done"), step("modules", "done")]), 2);
        assert_eq!(active_step(&[]), 0);
    }
}
