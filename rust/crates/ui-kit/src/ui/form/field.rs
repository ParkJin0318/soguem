use ui_base::icons::{CircleAlert, CircleCheck, Info, TriangleAlert};
use ui_base::prelude::*;

use crate::ui::display::glyph;
use crate::ui::layer::Placement;
use crate::ui::layout::{rendered, use_provided};
use crate::ui::overlay::Tooltip;

jskit::string_enum! {
    pub enum FieldStatusType { Error = "error", Warning = "warning", Success = "success" }
    pub enum StatusVariant { Attached = "attached", Detached = "detached", Tooltip = "tooltip" }
    pub enum FormDensity { Compact = "compact", Balanced = "balanced", Spacious = "spacious" }
    pub enum FormDirection { Vertical = "vertical", Horizontal = "horizontal", HorizontalLabels = "horizontal-labels" }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldStatus {
    pub r#type: FieldStatusType,
    pub message: Option<String>,
}

pub(super) fn is_error(status: Option<&FieldStatus>) -> bool {
    status.is_some_and(|status| status.r#type == FieldStatusType::Error)
}

pub(super) fn status_below(status: Option<&FieldStatus>, variant: StatusVariant) -> Option<FieldStatus> {
    let has_message = status.and_then(|status| status.message.as_ref()).is_some_and(|message| !message.is_empty());
    status.filter(|_| has_message && variant != StatusVariant::Tooltip).cloned()
}

pub(super) fn status_tip(status: Option<&FieldStatus>, variant: StatusVariant) -> Option<String> {
    status.filter(|_| variant == StatusVariant::Tooltip).and_then(|status| status.message.clone())
}

#[component]
pub(super) fn LabelTip(label: String, text: String) -> Element {
    rsx! {
        Tooltip { content: rsx! { "{text}" }, placement: Placement::Above,
            span {
                tabindex: "0",
                role: "img",
                "aria-label": t!("{label} help", label = label),
                class: "inline-flex shrink-0 rounded-full text-ink-tertiary",
                onclick: move |event| event.prevent_default(),
                Info { size: 14 }
            }
        }
    }
}

#[component]
pub(super) fn FieldLabel(html_for: Option<String>, label: String, tooltip: Option<String>, #[props(default = false)] hidden: bool) -> Element {
    rsx! {
        div { class: classes!("flex min-w-0 items-center gap-1", hidden.then_some("sr-only")),
            label { r#for: html_for, class: "min-w-0 truncate text-body font-medium text-ink", "{label}" }
            if let Some(text) = tooltip.filter(|text| !text.is_empty()) {
                LabelTip { label, text }
            }
        }
    }
}

fn status_icon(kind: FieldStatusType) -> LucideIcon {
    match kind {
        FieldStatusType::Error => CircleAlert,
        FieldStatusType::Warning => TriangleAlert,
        FieldStatusType::Success => CircleCheck,
    }
}

fn status_color(kind: FieldStatusType) -> &'static str {
    match kind {
        FieldStatusType::Error => "text-danger",
        FieldStatusType::Warning => "text-warning",
        FieldStatusType::Success => "text-success",
    }
}

#[component]
pub(super) fn StatusLine(id: String, status: FieldStatus) -> Element {
    rsx! {
        div {
            id: "{id}",
            role: (status.r#type == FieldStatusType::Error).then_some("alert"),
            class: classes!("flex items-start gap-1.5 text-meta", status_color(status.r#type)),
            {glyph(status_icon(status.r#type), 14.0, "mt-px shrink-0".to_owned(), Vec::new())}
            span { class: "min-w-0", {status.message} }
        }
    }
}

#[component]
pub(super) fn Description(id: Option<String>, content: Element) -> Element {
    rsx! {
        div { id, class: "text-meta text-ink-secondary", {content} }
    }
}

pub(super) fn density_gap(density: FormDensity) -> &'static str {
    match density {
        FormDensity::Compact => "gap-1.5",
        FormDensity::Balanced => "gap-2.5",
        FormDensity::Spacious => "gap-4",
    }
}

#[component]
pub(super) fn GroupHead(id: String, description_id: String, label: String, hidden: bool, description: Option<Element>, tooltip: Option<String>) -> Element {
    rsx! {
        div { class: classes!("flex min-w-0 items-center gap-1", hidden.then_some("sr-only")),
            span { id: "{id}", class: "text-body font-medium text-ink", "{label}" }
            if let Some(text) = tooltip.filter(|text| !text.is_empty()) {
                LabelTip { label, text }
            }
        }
        if let Some(content) = rendered(description) {
            Description { id: description_id, content }
        }
    }
}

#[derive(Clone, Copy)]
struct FormDirectionScope(Signal<FormDirection>);

fn direction_class(direction: FormDirection) -> &'static str {
    match direction {
        FormDirection::HorizontalLabels => "grid grid-cols-[minmax(0,max-content)_minmax(0,1fr)] items-center gap-x-4 gap-y-3",
        FormDirection::Horizontal => "grid auto-cols-fr grid-flow-col gap-3",
        FormDirection::Vertical => "flex flex-col gap-4",
    }
}

#[component]
pub fn FormLayout(#[props(default = FormDirection::Vertical)] direction: FormDirection, class: Option<String>, children: Element) -> Element {
    use_provided(direction, FormDirectionScope);
    rsx! {
        div { class: classes!("min-w-0", direction_class(direction), class), {children} }
    }
}

#[component]
pub fn Field(
    label: String,
    input_id: Option<String>,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    class: Option<String>,
    children: Element,
) -> Element {
    let outer = use_hook(try_consume_context::<FormDirectionScope>);
    use_provided(FormDirection::Vertical, FormDirectionScope);
    let direction = outer.map_or(FormDirection::Vertical, |scope| scope.0.cloned());
    let label = rsx! {
        FieldLabel { html_for: input_id, label, tooltip: label_tooltip, hidden: is_label_hidden }
    };
    let description = rendered(description).map(|content| rsx! { Description { content } });
    if direction == FormDirection::HorizontalLabels {
        return rsx! {
            div { class: classes!("contents", class),
                {label}
                div { class: "flex min-w-0 flex-col gap-1",
                    {children}
                    {description}
                }
            }
        };
    }
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1.5", class),
            {label}
            {description}
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 상태_글은_풍선이_아닐_때만_아래에_선다() {
        let status = FieldStatus { r#type: FieldStatusType::Error, message: Some("틀림".to_owned()) };
        let silent = FieldStatus { r#type: FieldStatusType::Error, message: Some(String::new()) };
        assert_eq!(status_below(Some(&status), StatusVariant::Attached), Some(status.clone()));
        assert_eq!(status_below(Some(&status), StatusVariant::Tooltip), None);
        assert_eq!(status_below(Some(&silent), StatusVariant::Detached), None);
        assert_eq!(status_tip(Some(&status), StatusVariant::Tooltip).as_deref(), Some("틀림"));
        assert_eq!(status_tip(Some(&status), StatusVariant::Attached), None);
        assert!(is_error(Some(&silent)));
        assert!(!is_error(None));
    }
}
