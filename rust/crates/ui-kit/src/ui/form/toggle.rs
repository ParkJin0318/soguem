use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

use super::field::{FormDensity, GroupHead, LabelTip, density_gap};
use super::{ControlSize, use_checked};
use crate::ui::hooks::{emit, merged, use_latest};
use crate::ui::layout::{Length, rendered, styled, use_provided};

jskit::string_enum! {
    pub enum LabelPosition { Start = "start", End = "end" }
    pub enum LabelSpacing { Hug = "hug", Spread = "spread" }
}

#[component]
pub fn Switch(
    reference: Option<ElementRef>,
    id: Option<String>,
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    #[props(default = LabelPosition::End)] label_position: LabelPosition,
    #[props(default = LabelSpacing::Hug)] label_spacing: LabelSpacing,
    #[props(default = ControlSize::Md)] size: ControlSize,
    width: Option<Length>,
    value: bool,
    on_change: Option<EventHandler<bool>>,
    #[props(default = false)] is_disabled: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let label_id = use_id();
    let description_id = use_id();
    let own_ref = use_element();
    let button = reference.unwrap_or(own_ref);
    let description = rendered(description);
    let spread = label_spacing == LabelSpacing::Spread;
    let mut own = styled([], style.as_deref());
    if let Some(width) = &width {
        own.retain(|attribute| attribute.name != "width");
        own.extend(styled([("width", Some(width.css()))], None));
    }
    let outer = merged(attributes, own);
    let (on_button, on_label) = if is_label_hidden { (outer, Vec::new()) } else { (Vec::new(), outer) };
    let control = rsx! {
        button {
            onmounted: button.mount(),
            id,
            r#type: "button",
            role: "switch",
            "aria-checked": value,
            disabled: is_disabled,
            "aria-label": is_label_hidden.then(|| label.clone()),
            "aria-labelledby": (!is_label_hidden).then(|| label_id.clone()),
            "aria-describedby": description.is_some().then(|| description_id.clone()),
            "data-size": (size == ControlSize::Sm).then_some("sm"),
            class: classes!(
                "ui-switch",
                class.clone().filter(|_| is_label_hidden),
                (spread && !is_label_hidden).then_some("ms-auto justify-self-end"),
            ),
            onclick: move |_| emit(on_change, !value),
            ..on_button,
        }
    };
    if is_label_hidden {
        return control;
    }
    let text = rsx! {
        span { class: classes!("flex min-w-0 flex-col", spread.then_some("flex-1")),
            span { class: "flex min-w-0 items-center gap-1",
                span { id: "{label_id}", class: "min-w-0 text-body text-ink", "{label}" }
                if let Some(text) = label_tooltip.filter(|text| !text.is_empty()) {
                    LabelTip { label, text }
                }
            }
            if let Some(description) = description {
                span { id: "{description_id}", class: "text-meta text-ink-secondary", {description} }
            }
        }
    };
    let (before, after) = if label_position == LabelPosition::Start { (Some(text), None) } else { (None, Some(text)) };
    rsx! {
        label {
            class: classes!(
                if spread { "flex w-full" } else { "inline-flex" },
                "min-w-0 items-center gap-3",
                is_disabled.then_some("opacity-50"),
                class,
            ),
            ..on_label,
            {before}
            {control}
            {after}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckboxValue {
    Off,
    On,
    Indeterminate,
}

impl From<bool> for CheckboxValue {
    fn from(on: bool) -> Self {
        if on { CheckboxValue::On } else { CheckboxValue::Off }
    }
}

fn input_of(element: ElementRef) -> Option<HtmlInputElement> {
    element.get()?.dyn_into().ok()
}

#[component]
pub fn CheckboxInput(
    reference: Option<ElementRef>,
    id: Option<String>,
    name: Option<String>,
    label: String,
    #[props(into)] value: CheckboxValue,
    on_change: Option<EventHandler<bool>>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = ControlSize::Md)] size: ControlSize,
    description: Option<Element>,
    #[props(default = false)] is_label_hidden: bool,
    class: Option<String>,
) -> Element {
    let _ = size;
    let own_ref = use_element();
    let input = reference.unwrap_or(own_ref);
    let description_id = use_id();
    let checked = value == CheckboxValue::On;
    let indeterminate = value == CheckboxValue::Indeterminate;
    let rerender = use_checked(input, checked);
    use_layout(indeterminate, move || {
        if let Some(input) = input_of(input) {
            input.set_indeterminate(indeterminate);
        }
    });
    let description = rendered(description);
    let check = rsx! {
        input {
            onmounted: input.mount(),
            id,
            name,
            r#type: "checkbox",
            checked,
            disabled: is_disabled,
            "aria-label": is_label_hidden.then(|| label.clone()),
            "aria-describedby": description.is_some().then(|| description_id.clone()),
            class: classes!("ui-check", if is_label_hidden { class.clone() } else { Some("mt-px".to_owned()) }),
            onchange: move |_| {
                if let Some(on) = input_of(input).map(|input| input.checked()) {
                    emit(on_change, on);
                }
                rerender.now();
            },
        }
    };
    if is_label_hidden {
        return check;
    }
    rsx! {
        label { class: classes!("inline-flex min-w-0 items-start gap-2", is_disabled.then_some("opacity-50"), class),
            {check}
            span { class: "flex min-w-0 flex-col",
                span { class: "text-body text-ink", "{label}" }
                if let Some(description) = description {
                    span { id: "{description_id}", class: "text-meta text-ink-secondary", {description} }
                }
            }
        }
    }
}

fn toggled(values: &[String], item: &str, on: bool) -> Vec<String> {
    if !on {
        return values.iter().filter(|value| *value != item).cloned().collect();
    }
    let mut next = values.to_vec();
    if !next.iter().any(|value| value == item) {
        next.push(item.to_owned());
    }
    next
}

#[derive(Clone, PartialEq)]
struct CheckboxState {
    values: Vec<String>,
    is_disabled: bool,
    toggle: Callback<(String, bool)>,
}

#[derive(Clone, Copy)]
struct CheckboxScope(Signal<CheckboxState>);

#[component]
pub fn CheckboxList(
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    #[props(default = FormDensity::Balanced)] density: FormDensity,
    #[props(default = false)] is_disabled: bool,
    value: Vec<String>,
    on_change: EventHandler<Vec<String>>,
    class: Option<String>,
    children: Element,
) -> Element {
    let label_id = use_id();
    let description_id = use_id();
    let known = use_latest(value.clone());
    let toggle = use_callback(move |(item, on): (String, bool)| {
        let next = toggled(&known.peek(), &item, on);
        on_change.call(next);
    });
    use_provided(CheckboxState { values: value, is_disabled, toggle }, CheckboxScope);
    rsx! {
        div {
            role: "group",
            "aria-labelledby": "{label_id}",
            "aria-describedby": description.is_some().then(|| description_id.clone()),
            class: classes!("flex min-w-0 flex-col gap-1.5", class),
            GroupHead { id: label_id.clone(), description_id: description_id.clone(), label, hidden: is_label_hidden, description: description.clone(), tooltip: label_tooltip }
            div { class: classes!("flex flex-col", density_gap(density)), {children} }
        }
    }
}

#[component]
pub fn CheckboxListItem(value: String, label: String, description: Option<Element>, #[props(default = false)] is_disabled: bool) -> Element {
    let scope = use_hook(try_consume_context::<CheckboxScope>).map(|scope| scope.0.cloned());
    let checked = scope.as_ref().is_some_and(|scope| scope.values.contains(&value));
    let is_disabled = is_disabled || scope.as_ref().is_some_and(|scope| scope.is_disabled);
    rsx! {
        CheckboxInput {
            label,
            value: checked,
            is_disabled,
            description,
            on_change: move |on| {
                if let Some(scope) = &scope {
                    scope.toggle.call((value.clone(), on));
                }
            },
        }
    }
}

#[derive(Clone, PartialEq)]
struct RadioState {
    name: String,
    value: String,
    is_disabled: bool,
    select: Callback<String>,
    turns: Signal<u32>,
}

#[derive(Clone, Copy)]
struct RadioScope(Signal<RadioState>);

#[component]
pub fn RadioList(
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    #[props(default = FormDensity::Balanced)] density: FormDensity,
    #[props(default = false)] is_disabled: bool,
    value: String,
    on_change: EventHandler<String>,
    class: Option<String>,
    children: Element,
) -> Element {
    let label_id = use_id();
    let description_id = use_id();
    let name = use_id();
    let mut turns = use_signal(|| 0u32);
    let select = use_callback(move |value: String| {
        on_change.call(value);
        let next = turns.peek().wrapping_add(1);
        turns.set(next);
    });
    use_provided(RadioState { name, value, is_disabled, select, turns }, RadioScope);
    rsx! {
        div {
            role: "radiogroup",
            "aria-labelledby": "{label_id}",
            "aria-describedby": description.is_some().then(|| description_id.clone()),
            class: classes!("flex min-w-0 flex-col gap-1.5", class),
            GroupHead { id: label_id.clone(), description_id: description_id.clone(), label, hidden: is_label_hidden, description: description.clone(), tooltip: label_tooltip }
            div { class: classes!("flex flex-col", density_gap(density)), {children} }
        }
    }
}

#[component]
pub fn RadioListItem(value: String, label: String, description: Option<Element>, #[props(default = false)] is_disabled: bool) -> Element {
    let scope = use_hook(try_consume_context::<RadioScope>).map(|scope| scope.0.cloned());
    if let Some(scope) = &scope {
        scope.turns.read();
    }
    let description_id = use_id();
    let input = use_element();
    let checked = scope.as_ref().is_some_and(|scope| scope.value == value);
    let is_disabled = is_disabled || scope.as_ref().is_some_and(|scope| scope.is_disabled);
    let rerender = use_checked(input, checked);
    let description = rendered(description);
    rsx! {
        label { class: classes!("inline-flex min-w-0 items-start gap-2", is_disabled.then_some("opacity-50")),
            input {
                onmounted: input.mount(),
                r#type: "radio",
                class: "ui-check mt-px",
                name: scope.as_ref().map(|scope| scope.name.clone()),
                value: "{value}",
                checked,
                disabled: is_disabled,
                "aria-describedby": description.is_some().then(|| description_id.clone()),
                onchange: move |_| {
                    if let Some(scope) = &scope {
                        scope.select.call(value.clone());
                    }
                    rerender.now();
                },
            }
            span { class: "flex min-w-0 flex-col",
                span { class: "text-body text-ink", "{label}" }
                if let Some(description) = description.clone() {
                    span { id: "{description_id}", class: "text-meta text-ink-secondary", {description} }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 고른_값을_한_번만_더하고_모두_뺀다() {
        let values = ["a".to_owned(), "b".to_owned()];
        assert_eq!(toggled(&values, "c", true), ["a", "b", "c"]);
        assert_eq!(toggled(&values, "a", true), ["a", "b"]);
        assert_eq!(toggled(&values, "a", false), ["b"]);
        assert_eq!(toggled(&values, "z", false), ["a", "b"]);
    }
}
