use dioxus::prelude::*;
use shared_base::{LOCALES, Locale, t, tc};
use shared_protocol::models::{ThemeMode, ThemeSettings};
use shared_protocol::protocol::onboarding::OnboardingChatAvailability;
use ui_base::{ElementExt, LucideIcon, Target, classes, section_info, use_listener};
use ui_kit::icons::{ArrowRight, CircleCheck, Info, ListChecks, MessagesSquare, Search, ShieldCheck};
use ui_kit::ui::{
    CrossAlign, Grid, GridColumns, HStack, Heading, Item, ItemAlign, Layout, LayoutContent, LayoutFooter, LayoutHeader, LayoutHeight, MainAlign,
    SelectableCard, StackItem, StackItemSize, Step, Stepper, StepperDensity, StepperIndicatorPosition, Text, TextColor, TextJustify, TextType, TextWrap,
    VStack,
};
use ui_kit::{Button, ButtonVariant, Select, SelectOption, Spinner};
use wasm_bindgen::JsCast;

use super::OnboardingMode;
use super::mark::{AppMark, MarkMotion};
use crate::settings::pickers::ThemePreview;

struct Highlight {
    icon: LucideIcon,
    title: String,
    body: String,
}

fn section_icon(id: &str) -> LucideIcon {
    section_info(id).map_or(Search, |section| section.icon)
}

fn highlights() -> [Highlight; 4] {
    [
        Highlight {
            icon: section_icon("session"),
            title: t!("Agent sessions in the app"),
            body: t!("Open Claude Code and Antigravity sessions in the app and switch between them from the model list."),
        },
        Highlight {
            icon: section_icon("meetings"),
            title: t!("Meeting notes from recordings"),
            body: t!("Record calls, transcribe them and make summary notes."),
        },
        Highlight {
            icon: section_icon("git"),
            title: t!("Line-by-line commits"),
            body: t!("Pick changes line by line in local repositories to commit, and work with branches and history."),
        },
        Highlight { icon: Search, title: t!("Context in one search"), body: t!("Search wiki, meetings and past sessions by meaning from one index.") },
    ]
}

#[component]
fn Rise(order: i32, class: Option<String>, children: Element) -> Element {
    rsx! {
        div { class: classes!("ob-rise", class), style: "--ob-order:{order}", {children} }
    }
}

fn status_text(availability: Option<&OnboardingChatAvailability>) -> String {
    match availability {
        None | Some(OnboardingChatAvailability::Checking) => t!("Checking the agents on this Mac"),
        Some(OnboardingChatAvailability::Ready { account, agent }) => {
            t!("You'll set up in a conversation with {agent} ({account})", agent = agent.as_deref().unwrap_or("Claude Code"), account = account)
        }
        Some(OnboardingChatAvailability::Unavailable { reason }) => t!("{reason} This time you'll set up with a form.", reason = reason),
    }
}

#[component]
pub fn AgentStatus(availability: Option<OnboardingChatAvailability>) -> Element {
    let text = status_text(availability.as_ref());
    rsx! {
        HStack { gap: 2, v_align: CrossAlign::Center, class: "ob-status",
            match availability {
                None | Some(OnboardingChatAvailability::Checking) => rsx! { Spinner { size: 12 } },
                Some(OnboardingChatAvailability::Ready { .. }) => rsx! { CircleCheck { size: 16, class: "ob-state-mark", "data-state": "filled", "aria-hidden": "true" } },
                Some(OnboardingChatAvailability::Unavailable { .. }) => rsx! { Info { size: 16, class: "ob-state-mark", "data-state": "idle", "aria-hidden": "true" } },
            }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 2, class: "ob-keep", "{text}" }
        }
    }
}

fn stage_steps() -> [String; 3] {
    [t!("Welcome"), t!("Appearance"), tc!("onboarding", "Setup")]
}

#[component]
fn Stage(step: i64, width: i32, availability: Option<OnboardingChatAvailability>, actions: Element, children: Element) -> Element {
    rsx! {
        Layout {
            height: LayoutHeight::Fill,
            content_width: width,
            padding: 5,
            class: "ob-page",
            header: rsx! {
                LayoutHeader { has_divider: false, class: "ob-head",
                    Stepper {
                        active_step: step,
                        label: t!("First-time setup steps"),
                        density: StepperDensity::Compact,
                        indicator_position: StepperIndicatorPosition::OnTrack,
                        class: "ob-stage-steps",
                        for (index, title) in stage_steps().into_iter().enumerate() {
                            Step { key: "{title}", step: index as i64, label: title }
                        }
                    }
                }
            },
            content: rsx! {
                LayoutContent {
                    VStack { gap: 8, class: "ob-stage", {children} }
                }
            },
            footer: rsx! {
                LayoutFooter { has_divider: true,
                    HStack { gap: 3, v_align: CrossAlign::Center,
                        StackItem { size: StackItemSize::Fill, class: "ob-status-slot",
                            AgentStatus { availability }
                        }
                        HStack { gap: 2, v_align: CrossAlign::Center, class: "ob-actions", {actions} }
                    }
                }
            },
        }
    }
}

#[component]
fn Hero(eyebrow: String, title: String, children: Element) -> Element {
    rsx! {
        VStack { gap: 3, h_align: CrossAlign::Center, class: "ob-hero",
            Text { r#type: TextType::Label, color: TextColor::Secondary, "{eyebrow}" }
            Heading { level: 1, justify: TextJustify::Center, text_wrap: TextWrap::Balance, class: "ob-keep", "{title}" }
            Text {
                r#type: TextType::Body,
                color: TextColor::Secondary,
                r#as: "p",
                justify: TextJustify::Center,
                text_wrap: TextWrap::Pretty,
                class: "ob-keep ob-hero-lead",
                {children}
            }
        }
    }
}

fn picks_option(event: &web_sys::KeyboardEvent) -> bool {
    event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|element| element.closest_html("[role=combobox], [role=listbox], [role=option]").is_some())
}

#[component]
pub fn WelcomeScreen(availability: Option<OnboardingChatAvailability>, locale: Locale, on_locale: EventHandler<Locale>, on_next: EventHandler<()>) -> Element {
    use_listener(Target::Window, "keydown", false, move |event| {
        let Some(event) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if event.key() == "Enter" && !event.is_composing() && !picks_option(event) {
            on_next.call(());
        }
    });
    let options: Vec<SelectOption<Locale>> = LOCALES.iter().map(|locale| SelectOption::new(*locale, locale.name())).collect();
    rsx! {
        Stage {
            step: 0,
            width: 720,
            availability,
            actions: rsx! {
                Select { value: locale, options, on_change: on_locale, label: t!("App language") }
                Button { variant: ButtonVariant::Primary, on_click: move |_| on_next.call(()),
                    {t!("Get started")}
                    ArrowRight { size: 16 }
                }
            },
            VStack { gap: 5, h_align: CrossAlign::Center,
                AppMark { size: 88, motion: MarkMotion::Drop }
                Rise { order: 0,
                    Hero { eyebrow: t!("Welcome to soguem"), title: t!("The app does the work, you make the calls"),
                        {t!("A macOS app that automates your work. It brings agent sessions, meeting records and the wiki into one place, and anything going out is always approved by a person.")}
                    }
                }
            }
            Grid { columns: GridColumns::min_width(300.0), column_gap: 6, row_gap: 2,
                for (index, highlight) in highlights().into_iter().enumerate() {
                    {
                        let Highlight { icon: Icon, title, body } = highlight;
                        rsx! {
                            Rise { key: "{title}", order: index as i32 + 1,
                                Item {
                                    align: ItemAlign::FirstLine,
                                    start_content: rsx! {
                                        span { class: "ob-feature-icon",
                                            Icon { size: 16, "aria-hidden": "true" }
                                        }
                                    },
                                    label: rsx! { "{title}" },
                                    description: rsx! {
                                        span { class: "ob-keep", "{body}" }
                                    },
                                }
                            }
                        }
                    }
                }
            }
            Rise { order: 5,
                HStack { gap: 2, v_align: CrossAlign::Center, h_align: MainAlign::Center,
                    ShieldCheck { size: 16, class: "ob-state-mark", "data-state": "idle", "aria-hidden": "true" }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ob-keep",
                        {t!("Anything going out, like comments, messages and approvals, leaves only after a person approves it. Only the features you turn on run in the background.")}
                    }
                }
            }
        }
    }
}

fn modes() -> [(ThemeMode, String, String); 3] {
    [
        (ThemeMode::System, t!("System"), t!("Follows the Mac's appearance")),
        (ThemeMode::Light, t!("Light"), t!("Light background")),
        (ThemeMode::Dark, t!("Dark"), t!("Dark background")),
    ]
}

#[component]
fn Choice(label: String, hint: Option<String>, children: Element) -> Element {
    rsx! {
        VStack { gap: 3,
            VStack { gap: 0.5,
                Text { r#type: TextType::Label, "{label}" }
                if let Some(hint) = hint {
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{hint}" }
                }
            }
            {children}
        }
    }
}

#[component]
pub fn StyleScreen(
    theme: ThemeSettings,
    availability: Option<OnboardingChatAvailability>,
    on_theme: EventHandler<ThemeSettings>,
    on_back: EventHandler<()>,
    on_setup: EventHandler<OnboardingMode>,
) -> Element {
    let ready = matches!(availability, Some(OnboardingChatAvailability::Ready { .. }));
    let checking = matches!(availability, None | Some(OnboardingChatAvailability::Checking));
    rsx! {
        Stage {
            step: 1,
            width: 720,
            availability,
            actions: rsx! {
                Button { on_click: move |_| on_back.call(()), {t!("Back")} }
                if ready || checking {
                    Button { variant: ButtonVariant::Ghost, on_click: move |_| on_setup.call(OnboardingMode::Form),
                        ListChecks { size: 16 }
                        {t!("Choose with a form")}
                    }
                    Button { variant: ButtonVariant::Primary, disabled: checking, pending: checking, on_click: move |_| on_setup.call(OnboardingMode::Chat),
                        MessagesSquare { size: 16 }
                        {t!("Set up by chat")}
                    }
                } else {
                    Button { variant: ButtonVariant::Primary, on_click: move |_| on_setup.call(OnboardingMode::Form),
                        {t!("Next")}
                        ArrowRight { size: 16 }
                    }
                }
            },
            Rise { order: -4,
                Hero { eyebrow: t!("Appearance"), title: t!("Which look do you prefer?"),
                    {t!("Your choice applies to the window right away. You can change it in Settings after you start.")}
                }
            }
            Rise { order: -3,
                Choice { label: t!("Mode"),
                    Grid { columns: 3, gap: 3, role: "group", "aria-label": t!("Appearance mode"),
                        for (value, title, caption) in modes() {
                            SelectableCard {
                                key: "{value}",
                                label: title.clone(),
                                is_selected: theme.mode == value,
                                padding: 2,
                                on_change: move |_| on_theme.call(ThemeSettings { mode: value }),
                                VStack { gap: 2,
                                    ThemePreview { mode: value.as_str() }
                                    VStack { gap: 0.5, padding_inline: 1, padding_block_end: 1,
                                        Text { r#type: TextType::Label, "{title}" }
                                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ob-keep", "{caption}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 상태_글은_에이전트를_확인한_결과를_말한다() {
        assert_eq!(status_text(None), "Checking the agents on this Mac");
        assert_eq!(status_text(Some(&OnboardingChatAvailability::Checking)), "Checking the agents on this Mac");
        let ready = OnboardingChatAvailability::Ready { account: "계정".to_owned(), agent: None };
        assert_eq!(status_text(Some(&ready)), "You'll set up in a conversation with Claude Code (계정)");
        let other = OnboardingChatAvailability::Ready { account: "계정".to_owned(), agent: Some("Antigravity".to_owned()) };
        assert_eq!(status_text(Some(&other)), "You'll set up in a conversation with Antigravity (계정)");
        let without = OnboardingChatAvailability::Unavailable { reason: "로그인이 없습니다.".to_owned() };
        assert_eq!(status_text(Some(&without)), "로그인이 없습니다. This time you'll set up with a form.");
    }
}
