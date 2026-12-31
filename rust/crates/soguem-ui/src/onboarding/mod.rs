pub mod catalog;
pub mod chat;
pub mod chat_fixture;
pub mod dev_fixture;
pub mod draft;
pub mod fixture_route;
pub mod form;
pub mod mark;
pub mod start;
pub mod summary;
pub mod welcome;

use dioxus::prelude::*;
use serde_json::json;
use shared_base::{ModuleID, current_locale, t};
use shared_protocol::protocol::app::AppStateValue;
use shared_protocol::protocol::onboarding::{
    ONBOARDING_CHAT_TOPIC, ONBOARDING_INTENTS, OnboardingChatAvailability, OnboardingChatItem, OnboardingChatStatus, OnboardingChatValue,
};
use ui_base::{Theme, ThemeMode, apply_theme, classes, use_core, use_layout, use_mount, use_topic};
use ui_kit::ui::{
    CrossAlign, EntryAnimationPreset, Heading, MainAlign, Text, TextColor, TextJustify, TextType, ToastLayer, VStack, use_entry_animation, watch_first_paint,
};

use chat::OnboardingChatView;
use draft::{DraftPatch, use_draft};
use fixture_route::{OnboardingStage, onboarding_fixture_stage};
use form::{FormStepID, OnboardingForm};
use mark::{AppMark, MarkMotion};
use start::{StarterProvider, use_starter_value};
use summary::ModuleChips;
use welcome::{StyleScreen, WelcomeScreen};

jskit::string_enum! {
    pub enum OnboardingMode { Chat = "chat", Form = "form" }
}

fn show_theme(mode: shared_protocol::models::ThemeMode) {
    if let Some(mode) = ThemeMode::parse(mode.as_str()) {
        apply_theme(Theme { mode });
    }
}

fn place_of(starting: bool, stage: OnboardingStage, shown: OnboardingMode) -> String {
    match stage {
        _ if starting => "opening".to_owned(),
        OnboardingStage::Setup => format!("setup:{shown}"),
        stage => stage.to_string(),
    }
}

fn resumes(chat: &OnboardingChatValue) -> bool {
    chat.items.iter().any(|item| matches!(item, OnboardingChatItem::Human { .. } | OnboardingChatItem::Action { .. }))
}

#[component]
fn Place(children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::FadeIn);
    rsx! {
        div { class: classes!("ob-root", entry), {children} }
    }
}

#[component]
fn Opening(app: AppStateValue, modules: Vec<ModuleID>) -> Element {
    let count = modules.len();
    rsx! {
        VStack {
            gap: 3,
            h_align: CrossAlign::Center,
            v_align: MainAlign::Center,
            height: "100%",
            padding: 6,
            class: "ob-page ob-opening",
            AppMark { size: 72, motion: MarkMotion::Working }
            VStack { gap: 1, h_align: CrossAlign::Center,
                Heading { level: 1, {t!("You're all set")} }
                Text { r#type: TextType::Body, color: TextColor::Secondary, r#as: "p", justify: TextJustify::Center,
                    {t!("Opening soguem with {modulesCount, plural, one {# feature} other {# features}} turned on. One moment.", modulesCount = count)}
                }
            }
            ModuleChips { app, modules }
        }
    }
}

#[component]
pub fn OnboardingView(app: AppStateValue) -> Element {
    use_hook(watch_first_paint);
    let core = use_core();
    let chat = use_topic::<OnboardingChatValue>(ONBOARDING_CHAT_TOPIC);
    let drafted = use_draft();
    let starter = use_starter_value();
    let mut stage = use_signal(|| onboarding_fixture_stage().unwrap_or(OnboardingStage::Welcome));
    let mut mode = use_signal(|| None::<OnboardingMode>);
    let mut form_step = use_signal(|| None::<FormStepID>);
    let mut resumed = use_hook(|| CopyValue::new(false));
    let mut prewarmed = use_hook(|| CopyValue::new(false));

    use_mount(move || {
        drop(core.intent(ONBOARDING_INTENTS.open, json!({}), None));
    });

    let theme_mode = drafted.draft.as_ref().map(|draft| draft.theme.mode);
    use_layout(theme_mode, move || {
        if let Some(mode) = theme_mode {
            show_theme(mode);
        }
    });

    use_layout((chat.read().is_some(), stage()), move || {
        if *resumed.peek() {
            return;
        }
        let Some(answered) = chat.peek().as_ref().map(resumes) else { return };
        resumed.set(true);
        if answered && *stage.peek() == OnboardingStage::Welcome {
            stage.set(OnboardingStage::Setup);
        }
    });

    let availability = chat.read().as_ref().map(|chat| chat.availability.clone());
    let status = chat.read().as_ref().map(|chat| chat.status);
    let ready = matches!(availability, Some(OnboardingChatAvailability::Ready { .. }));
    use_layout((core, stage(), ready, status, mode()), move || {
        if *prewarmed.peek()
            || *stage.peek() == OnboardingStage::Welcome
            || !ready
            || status != Some(OnboardingChatStatus::Idle)
            || *mode.peek() == Some(OnboardingMode::Form)
        {
            return;
        }
        prewarmed.set(true);
        drop(core.intent(ONBOARDING_INTENTS.chat_start, json!({}), None));
    });

    let change = drafted.change;
    let to_form = use_callback(move |step: Option<FormStepID>| {
        form_step.set(step);
        mode.set(Some(OnboardingMode::Form));
    });
    let to_chat = use_callback(move |()| mode.set(Some(OnboardingMode::Chat)));
    let to_style = use_callback(move |()| stage.set(OnboardingStage::Style));
    let to_welcome = use_callback(move |()| stage.set(OnboardingStage::Welcome));
    let to_setup = use_callback(move |chosen: OnboardingMode| {
        mode.set(Some(chosen));
        stage.set(OnboardingStage::Setup);
    });

    let shown = mode().unwrap_or(if ready { OnboardingMode::Chat } else { OnboardingMode::Form });
    let place = place_of(starter.starting, stage(), shown);
    let note = match &availability {
        Some(OnboardingChatAvailability::Unavailable { reason }) => Some(reason.clone()),
        _ => None,
    };
    let body = match (stage(), drafted.draft, chat()) {
        (_, Some(draft), _) if starter.starting => rsx! { Opening { app, modules: draft.modules } },
        (OnboardingStage::Welcome, draft, _) => rsx! {
            WelcomeScreen {
                availability,
                locale: draft.map_or_else(current_locale, |draft| draft.locale),
                on_locale: move |locale| change.call(DraftPatch { locale: Some(locale), ..DraftPatch::default() }),
                on_next: to_style,
            }
        },
        (OnboardingStage::Style, Some(draft), _) => rsx! {
            StyleScreen {
                theme: draft.theme,
                availability,
                on_theme: move |theme| change.call(DraftPatch { theme: Some(theme), ..DraftPatch::default() }),
                on_back: to_welcome,
                on_setup: to_setup,
            }
        },
        (_, _, Some(chat)) if shown == OnboardingMode::Chat && ready => rsx! { OnboardingChatView { app, chat, on_form: to_form } },
        _ => rsx! {
            OnboardingForm { app, initial_step: form_step(), on_chat: ready.then_some(to_chat), chat_note: note }
        },
    };
    rsx! {
        StarterProvider { value: starter,
            for (place, body) in [(place, body)] {
                Place { key: "{place}", {body} }
            }
        }
        ToastLayer {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 자리의_열쇠는_여는_중이_먼저고_setup_은_방식까지_가른다() {
        assert_eq!(place_of(true, OnboardingStage::Setup, OnboardingMode::Chat), "opening");
        assert_eq!(place_of(false, OnboardingStage::Setup, OnboardingMode::Chat), "setup:chat");
        assert_eq!(place_of(false, OnboardingStage::Setup, OnboardingMode::Form), "setup:form");
        assert_eq!(place_of(false, OnboardingStage::Style, OnboardingMode::Form), "style");
    }

    #[test]
    fn 사람이_말했거나_단추를_누른_대화만_이어서_연다() {
        let chat = |items: serde_json::Value| -> OnboardingChatValue {
            serde_json::from_value(json!({
                "availability": { "state": "checking" }, "status": "idle", "items": items,
                "progress": { "modules": 0, "filled": 0, "fields": 0, "steps": [] },
            }))
            .unwrap()
        };
        assert!(!resumes(&chat(json!([]))));
        assert!(!resumes(&chat(json!([{ "kind": "agent", "id": "1", "text": "안녕하세요" }]))));
        assert!(resumes(&chat(json!([{ "kind": "agent", "id": "1", "text": "안녕하세요" }, { "kind": "human", "id": "2", "text": "네" }]))));
    }
}
