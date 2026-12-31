use ui_base::icons::{Bell, BellOff, BellRing, Smartphone};
use ui_base::prelude::*;

use super::icons::Icon;
use super::page_header::PageHeader;
use crate::device::{device_id, is_standalone};
use crate::hooks::{PushSetup, use_push_setup};
use crate::push::{PushSupport, use_push_error};

struct SupportNote {
    title: String,
    detail: String,
    icon: LucideIcon,
    tone: &'static str,
}

fn support_note(support: PushSupport) -> SupportNote {
    match support {
        PushSupport::Unsupported => SupportNote {
            title: t!("This browser can't receive web push"),
            detail: t!("Open the soguem you added to the Home Screen from Safari on iPhone or iPad."),
            icon: BellOff,
            tone: "",
        },
        PushSupport::NeedsInstall => SupportNote {
            title: t!("Add it to the Home Screen to get notifications"),
            detail: t!("Install it with “Add to Home Screen” in Safari's Share menu, then open it from that icon (iOS 16.4 or later)."),
            icon: Smartphone,
            tone: "warning",
        },
        PushSupport::Default => {
            SupportNote { title: t!("Notifications are off"), detail: t!("Turn them on to get approval requests on the Lock Screen."), icon: Bell, tone: "" }
        }
        PushSupport::Granted => SupportNote {
            title: t!("Notifications are on"),
            detail: t!("Approval requests, questions and finished turns come to this device."),
            icon: BellRing,
            tone: "success",
        },
        PushSupport::Denied => SupportNote {
            title: t!("You denied notifications"),
            detail: t!("Turn on soguem under Notifications in the Settings app to get them again."),
            icon: BellOff,
            tone: "danger",
        },
    }
}

fn unsubscribed_note() -> SupportNote {
    SupportNote {
        title: t!("Notifications aren't arriving"),
        detail: t!("Permission is granted, but this device's subscription isn't registered."),
        icon: BellOff,
        tone: "danger",
    }
}

fn problem_text(problem: &str, enable_label: &str, unsubscribed: bool) -> String {
    if unsubscribed {
        t!(
            "Couldn't turn on notifications: {problem}. Tap “{enableLabel}”, and if that doesn't work, close the app and open it again.",
            problem = problem,
            enableLabel = enable_label
        )
    } else {
        tc!(
            "pwa",
            "Couldn't turn on notifications: {problem}. Tap “{enableLabel}”, and if that doesn't work, close the app and open it again.",
            problem = problem,
            enableLabel = enable_label
        )
    }
}

#[component]
pub fn Settings() -> Element {
    let push_error = use_push_error();
    let PushSetup { support, busy, failure, ready, enable, test } = use_push_setup();
    let problem = failure.or_else(&*push_error);
    let unsubscribed = support == PushSupport::Granted && problem.is_some();
    let SupportNote { title, detail, icon, tone } = if unsubscribed { unsubscribed_note() } else { support_note(support) };
    let enable_label = if unsubscribed { t!("Register again") } else { t!("Turn on notifications") };
    let enable_text = match (busy, unsubscribed) {
        (true, true) => t!("Registering…"),
        (true, false) => t!("Turning on…"),
        (false, _) => enable_label.clone(),
    };
    let problem = problem.map(|problem| problem_text(&problem, &enable_label, unsubscribed));
    let short_id = jskit::text::slice(&device_id(), 0, 12).to_owned();
    let host = window().location().host().unwrap_or_default();

    rsx! {
        div { class: "page settings-page",
            PageHeader { bare: true }
            div { class: "settings-scroll",
                div { class: "settings-column",
                    div { class: "settings-head",
                        h1 { class: "settings-title", {t!("Settings")} }
                        p { class: "settings-lead",
                            {t!("These apply to this device only. Choose which tailnet logins to let in and remove devices in soguem settings on the Mac.")}
                        }
                    }

                    section { class: "settings-group", "aria-labelledby": "push-head",
                        h2 { id: "push-head", class: "settings-group-title", {t!("Notifications")} }
                        div { class: "settings-rows",
                            div { class: "setting-row",
                                div { class: "setting-text",
                                    span { class: "setting-name {tone}",
                                        Icon { icon, class_name: "small" }
                                        "{title}"
                                    }
                                    span { class: "setting-desc", "{detail}" }
                                }
                                if (support == PushSupport::Default || unsubscribed) && ready {
                                    button { r#type: "button", class: "btn btn-primary", "aria-disabled": busy.then_some("true"), onclick: move |_| enable.call(()),
                                        if busy {
                                            span { class: "spinner", "aria-hidden": "true" }
                                        }
                                        "{enable_text}"
                                    }
                                }
                                if support == PushSupport::Granted && !unsubscribed {
                                    button { r#type: "button", class: "btn", "aria-disabled": busy.then_some("true"), onclick: move |_| test.call(()),
                                        if busy {
                                            span { class: "spinner", "aria-hidden": "true" }
                                        }
                                        {t!("Test notification")}
                                    }
                                }
                            }
                        }
                        if let Some(problem) = problem {
                            p { class: "field-error", role: "alert", "{problem}" }
                        }
                        p { class: "settings-note", {t!("Notifications for the session you're viewing don't come to this device.")} }
                    }

                    section { class: "settings-group", "aria-labelledby": "device-head",
                        h2 { id: "device-head", class: "settings-group-title", {t!("This device")} }
                        dl { class: "settings-rows",
                            div { class: "setting-row",
                                dt { class: "setting-name", {t!("Installed as")} }
                                dd { class: "setting-value",
                                    if is_standalone() { {t!("Home Screen app")} } else { {t!("Browser tab")} }
                                }
                            }
                            div { class: "setting-row",
                                dt { class: "setting-name", {t!("Device ID")} }
                                dd { class: "setting-value mono", "{short_id}" }
                            }
                            div { class: "setting-row",
                                dt { class: "setting-name", "Mac" }
                                dd { class: "setting-value mono", bdi { "{host}" } }
                            }
                        }
                    }

                    section { class: "settings-group", "aria-labelledby": "keys-head",
                        h2 { id: "keys-head", class: "settings-group-title", {t!("Keyboard shortcuts")} }
                        p { class: "settings-group-desc", {t!("For iPad with a hardware keyboard.")} }
                        dl { class: "settings-rows",
                            div { class: "setting-row",
                                dt { class: "setting-name", {t!("Send")} }
                                dd { class: "setting-value", kbd { "⌘" } kbd { "↩" } }
                            }
                            div { class: "setting-row",
                                dt { class: "setting-name", {t!("Stop the running turn")} }
                                dd { class: "setting-value", kbd { "Esc" } }
                            }
                            div { class: "setting-row",
                                dt { class: "setting-name", {t!("Previous or next session")} }
                                dd { class: "setting-value",
                                    kbd { "⌘" }
                                    kbd { "[" }
                                    " "
                                    kbd { "⌘" }
                                    kbd { "]" }
                                }
                            }
                            div { class: "setting-row",
                                dt { class: "setting-name", {t!("New session")} }
                                dd { class: "setting-value", kbd { "⌥" } kbd { "N" } }
                            }
                        }
                    }
                }
            }
        }
    }
}
