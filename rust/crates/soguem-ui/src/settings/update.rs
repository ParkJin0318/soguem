use shared_protocol::intents::{AppUpdateCheck, AppUpdateRestart};
use shared_protocol::{AppUpdateStateValue, AppUpdateStatus, Intent, Topic, topics};
use ui_base::prelude::*;
use ui_kit::ui::{Banner, BannerStatus, Card, Heading, SpacingStep, Text, TextColor, TextType, Token, TokenColor, TokenSize};
use ui_kit::{Button, ButtonVariant, InlineError, Spinner};

const RESTART_KEY: &str = "app.update.restart";

#[component]
pub fn UpdateCard() -> Element {
    let update = use_topic::<AppUpdateStateValue>(topics::AppUpdate::NAME);
    let check = use_keyed_intent(AppUpdateCheck::NAME, "app.update.check");
    let core = use_core();
    let restarting = use_pending(RESTART_KEY);
    let mut error = use_signal(|| None::<String>);
    let Some(update) = update() else { return VNode::empty() };
    let failed = update.status == AppUpdateStatus::Failed;
    let working = matches!(update.status, AppUpdateStatus::Checking | AppUpdateStatus::Downloading);
    let checking = check.pending;
    let on_check = move |_| {
        error.set(None);
        let reply = check.run::<Value>(json!({}));
        spawn(async move {
            if let Err(reason) = reply.await {
                error.set(Some(error_message(reason)));
            }
        });
    };
    let on_restart = move |_| {
        error.set(None);
        let reply = core.intent(AppUpdateRestart::NAME, json!({}), Some(RESTART_KEY));
        reply.on_settle(|answer| {
            if let (Ok(_), Some(bridge)) = (answer, shell::bridge()) {
                bridge.quit_app();
            }
        });
        spawn(async move {
            if let Err(reason) = reply.await {
                error.set(Some(error_message(reason)));
            }
        });
    };
    rsx! {
        Card { class: "settings-update", padding: SpacingStep::S4, "aria-label": t!("Updates"),
            div { class: "settings-update-row",
                div { class: "settings-update-text",
                    span { class: "settings-update-title",
                        Heading { level: 4, accessibility_level: 3, {t!("Updates")} }
                        if update.can_restart {
                            Token { size: TokenSize::Sm, color: TokenColor::Blue, label: t!("Downloaded") }
                        }
                    }
                    Text { r#as: "div", r#type: TextType::Body, color: TextColor::Secondary, has_tabular_numbers: true, class: "selectable", "{update.current}" }
                    if !failed && !update.detail.is_empty() {
                        Text { r#as: "div", r#type: TextType::Body, class: "selectable", "{update.detail}" }
                    }
                }
                div { class: "settings-update-actions",
                    if working {
                        Spinner { size: 14.0 }
                    }
                    if update.can_check {
                        Button {
                            variant: if update.can_restart { ButtonVariant::Ghost } else { ButtonVariant::Default },
                            pending: checking,
                            on_click: on_check,
                            {t!("Check now")}
                        }
                    }
                    if update.can_restart {
                        Button { variant: ButtonVariant::Primary, pending: restarting, on_click: on_restart, {t!("Restart to update")} }
                    }
                }
            }
            if failed {
                Banner { status: BannerStatus::Error, title: rsx! { span { class: "selectable", "{update.detail}" } } }
            }
            if let Some(message) = error() {
                InlineError { message }
            }
        }
    }
}
