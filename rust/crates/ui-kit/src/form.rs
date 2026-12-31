use ui_base::prelude::*;

use crate::icons::Info;
use crate::kit::FieldScope;
use crate::ui::{Banner, BannerStatus};

#[component]
fn HelpMark(help: String) -> Element {
    rsx! {
        span { class: "inline-flex size-4 items-center justify-center text-ink-tertiary", title: "{help}", "aria-label": "{help}", role: "img",
            Info { size: 14, "aria-hidden": "true" }
        }
    }
}

#[component]
pub fn FormRow(#[props(into)] label: String, hint: Option<String>, help: Option<String>, children: Element) -> Element {
    let id = use_id();
    rsx! {
        div { class: "form-row",
            div { class: "flex min-w-0 flex-col gap-0.5",
                label { r#for: "{id}", class: "flex items-center gap-1 text-body font-medium text-ink",
                    span { class: "truncate", "{label}" }
                    if let Some(help) = help {
                        HelpMark { help }
                    }
                }
                if let Some(hint) = hint {
                    span { class: "text-meta text-ink-secondary", "{hint}" }
                }
            }
            div { class: "form-control flex min-w-0", FieldScope { id: id.clone(), {children} } }
        }
    }
}

#[component]
pub fn ToggleRow(#[props(into)] label: String, hint: Option<String>, help: Option<String>, checked: bool, on_change: EventHandler<bool>) -> Element {
    let id = use_id();
    rsx! {
        div { class: "flex min-h-11 items-center gap-3 py-1.5", "data-toggle": "true",
            div { class: "flex min-w-0 flex-1 flex-col gap-0.5",
                label { r#for: "{id}", class: "flex items-center gap-1 text-item text-ink",
                    span { "{label}" }
                    if let Some(help) = help {
                        HelpMark { help }
                    }
                }
                if let Some(hint) = hint {
                    span { class: "text-body text-ink-secondary", "{hint}" }
                }
            }
            button {
                id: "{id}",
                r#type: "button",
                role: "switch",
                "aria-checked": "{checked}",
                "data-size": "sm",
                class: "ui-switch",
                onclick: move |_| on_change.call(!checked),
            }
        }
    }
}

#[component]
pub fn NoticeBar(children: Element) -> Element {
    rsx! { Banner { class: "notice-bar", status: BannerStatus::Info, title: rsx! { span { class: "selectable", {children} } } } }
}

#[component]
pub fn ProblemRow(label: Option<String>, children: Element) -> Element {
    let body = rsx! { span { class: "selectable", {children} } };
    match label {
        None => rsx! { Banner { class: "status-row", status: BannerStatus::Error, title: body } },
        Some(label) => rsx! { Banner { class: "status-row", status: BannerStatus::Error, title: rsx! { "{label}" }, description: body } },
    }
}
