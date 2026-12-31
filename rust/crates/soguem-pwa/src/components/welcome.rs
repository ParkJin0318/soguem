use ui_base::icons::{BellRing, Menu, Send, Smartphone, SquarePlus};
use ui_base::prelude::*;

use super::icons::{Glyph, Icon};
use super::sheet::{Sheet, use_sheet_close};
use crate::device::is_standalone;
use crate::hooks::{PushSetup, use_push_setup};
use crate::push::{PushSupport, push_support};
use crate::storage::storage_key;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guide {
    Install,
    Push,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuideFacts {
    pub support: PushSupport,
    pub standalone: bool,
    pub install_dismissed: bool,
    pub push_prompted: bool,
}

pub fn guide_of(facts: GuideFacts) -> Option<Guide> {
    if facts.support == PushSupport::NeedsInstall && !facts.install_dismissed {
        Some(Guide::Install)
    } else if facts.standalone && facts.support == PushSupport::Default && !facts.push_prompted {
        Some(Guide::Push)
    } else {
        None
    }
}

fn install_dismissed_key() -> String {
    storage_key("installGuideDismissed")
}

fn push_prompted_key() -> String {
    storage_key("pushPrompted")
}

fn first_guide() -> Option<Guide> {
    guide_of(GuideFacts {
        support: push_support(),
        standalone: is_standalone(),
        install_dismissed: storage::session::get(&install_dismissed_key()).is_some(),
        push_prompted: storage::get(&push_prompted_key()).is_some(),
    })
}

#[component]
pub fn Welcome() -> Element {
    let mut guide = use_signal(first_guide);
    match guide() {
        Some(Guide::Install) => rsx! {
            InstallSheet {
                on_close: move |()| {
                    storage::session::set(&install_dismissed_key(), "1");
                    guide.set(None);
                },
            }
        },
        Some(Guide::Push) => rsx! {
            PushSheet {
                on_close: move |()| {
                    storage::set(&push_prompted_key(), "1");
                    guide.set(None);
                },
            }
        },
        None => VNode::empty(),
    }
}

fn install_steps() -> [(LucideIcon, String, String); 3] {
    [
        (Menu, t!("≡ in the bottom bar → Share"), t!("On iPad and iOS 18 or earlier, tap the Share button directly.")),
        (SquarePlus, t!("Add to Home Screen → Add"), t!("If it isn't in the list, scroll down to find it.")),
        (Smartphone, t!("Open soguem from the Home Screen"), t!("The first time you open it, a guide to turning on notifications follows.")),
    ]
}

#[component]
fn InstallSheet(on_close: EventHandler<()>) -> Element {
    rsx! {
        Sheet { title: t!("Add it to the Home Screen"), on_close, actions: rsx! { CloseAction { label: t!("Keep using Safari") } },
            p { class: "sheet-note",
                {t!("Approval notifications and full screen work only in the soguem you add to the Home Screen. Requires iOS or iPadOS 16.4 or later.")}
            }
            ol { class: "group guide-steps",
                for (index , (icon , title , detail)) in install_steps().into_iter().enumerate() {
                    li { key: "{index}", class: "group-row static",
                        span { class: "row-tile", Icon { icon } }
                        span { class: "row-text",
                            span { class: "row-title",
                                span { class: "guide-index", "{index + 1}" "." }
                                "{title}"
                            }
                            span { class: "row-sub wrap", "{detail}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PushSheet(on_close: EventHandler<()>) -> Element {
    let PushSetup { support, busy, failure, ready, enable, test } = use_push_setup();
    let granted = support == PushSupport::Granted && failure.is_none();
    let body = if granted {
        t!("Approval requests, questions and finished turns now come to this device. Send a test notification to check that it arrives.")
    } else if support == PushSupport::Denied {
        t!("You denied notifications. Turn them on in Settings → Notifications → soguem to get them.")
    } else {
        t!(
            "Approval requests and questions reach your Lock Screen, so sessions don't stall when you put your phone down. You won't get notifications for the session you're viewing."
        )
    };
    let disabled = (busy || !ready).then_some("true");
    let actions = if granted {
        rsx! {
            CloseAction { label: t!("Close") }
            button {
                r#type: "button",
                class: "btn btn-primary has-leading-icon",
                "aria-disabled": disabled,
                onclick: move |_| {
                    if ready {
                        test.call(());
                    }
                },
                if busy {
                    span { class: "spinner", "aria-hidden": "true" }
                } else {
                    Icon { icon: Glyph(Send) }
                }
                {t!("Send test notification")}
            }
        }
    } else if support == PushSupport::Default || failure.is_some() {
        let label = if busy {
            t!("Turning on…")
        } else if failure.is_some() {
            tc!("pwa", "Try again")
        } else {
            t!("Turn on notifications")
        };
        rsx! {
            CloseAction { label: t!("Later") }
            button { r#type: "button", class: "btn btn-primary has-leading-icon", "aria-disabled": disabled, onclick: move |_| enable.call(()),
                if busy {
                    span { class: "spinner", "aria-hidden": "true" }
                } else {
                    Icon { icon: Glyph(BellRing) }
                }
                "{label}"
            }
        }
    } else {
        rsx! { CloseAction { label: t!("Close") } }
    };
    let title = if granted { tc!("pwa", "Notifications are on") } else { tc!("pwa", "Turn on notifications") };
    let problem = failure.map(|failure| {
        t!("Couldn't turn on notifications: {failure}. Tap “Try again”, and if that doesn't work, close the app and open it again.", failure = failure)
    });
    rsx! {
        Sheet { title, on_close, actions,
            div { class: "sheet-prose",
                p { "{body}" }
            }
            if let Some(problem) = problem {
                p { class: "field-error", role: "alert", "{problem}" }
            }
        }
    }
}

#[component]
fn CloseAction(label: String) -> Element {
    let close = use_sheet_close();
    rsx! {
        button { r#type: "button", class: "btn btn-secondary", onclick: move |_| close.call(()), "data-autofocus": "", "{label}" }
    }
}
