use std::cell::RefCell;
use std::fmt::Display;
use std::rc::Rc;

use dioxus::core::use_drop;
use ui_base::prelude::*;

use super::button::Size;
use super::label::Label;
use crate::ui::layout::{attribute, is_renderable, is_text, rendered, text_of};
use crate::ui::{
    self, ControlSize, HourFormat, Length, Selector, SelectorOption, SliderValueDisplay, StatusVariant, Switch, Text, TextColor, TextInput, TextInputType,
    TimeInput,
};

impl From<Size> for ControlSize {
    fn from(size: Size) -> Self {
        match size {
            Size::Md => ControlSize::Md,
            Size::Sm | Size::Xs => ControlSize::Sm,
        }
    }
}

#[derive(Clone)]
struct FieldClaim {
    id: String,
    owner: Rc<RefCell<Option<String>>>,
}

pub(super) fn use_field_id() -> Option<String> {
    let own = use_id();
    let claim = use_hook(try_consume_context::<FieldClaim>);
    use_drop({
        let (claim, own) = (claim.clone(), own.clone());
        move || {
            if let Some(claim) = claim {
                claim.owner.borrow_mut().take_if(|owner| *owner == own);
            }
        }
    });
    let claim = claim?;
    let mut owner = claim.owner.borrow_mut();
    (*owner.get_or_insert_with(|| own.clone()) == own).then(|| claim.id.clone())
}

#[component]
pub fn FieldScope(id: String, children: Element) -> Element {
    use_context_provider(|| FieldClaim { id, owner: Rc::default() });
    children
}

#[component]
pub fn Field(#[props(into)] label: String, hint: Option<Element>, children: Element) -> Element {
    let id = use_id();
    let hint = rendered(hint);
    let (description, note) = match hint {
        Some(hint) if is_text(&hint) => (Some(hint), None),
        hint => (None, hint),
    };
    rsx! {
        ui::Field { class: "field", label, input_id: id.clone(), description,
            FieldScope { id, {children} }
            if let Some(note) = note {
                Text { r#as: "div", r#type: ui::TextType::Supporting, color: TextColor::Secondary, {note} }
            }
        }
    }
}

fn field_name(aria_label: Option<String>, placeholder: Option<&str>) -> String {
    aria_label.or_else(|| placeholder.map(str::to_owned)).unwrap_or_else(|| t!("Input"))
}

#[component]
pub fn TextField(
    #[props(into)] value: String,
    on_change: EventHandler<String>,
    placeholder: Option<String>,
    #[props(default)] auto_focus: bool,
    #[props(default)] disabled: bool,
    #[props(default)] read_only: bool,
    r#type: Option<String>,
    class: Option<String>,
    #[props(default = Size::Md)] size: Size,
    #[props(default)] pending: bool,
    #[props(default)] spell_check: bool,
    id: Option<String>,
    aria_label: Option<String>,
    input_mode: Option<String>,
    max_length: Option<i64>,
    auto_complete: Option<String>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_blur: Option<EventHandler<FocusEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes, extends = input)] attributes: Vec<Attribute>,
) -> Element {
    let field_id = use_field_id();
    let mut attributes = attributes;
    attributes.extend(input_mode.map(|mode| attribute("inputmode", mode)));
    attributes.extend(max_length.map(|length| attribute("maxlength", length.to_string())));
    attributes.extend(auto_complete.map(|complete| attribute("autocomplete", complete)));
    let label = field_name(aria_label, placeholder.as_deref());
    attributes.extend(placeholder.map(|placeholder| attribute("placeholder", placeholder)));
    rsx! {
        TextInput {
            id: id.or(field_id),
            label,
            is_label_hidden: true,
            width: Length::Css("100%".to_owned()),
            size: ControlSize::from(size),
            r#type: r#type.as_deref().and_then(TextInputType::parse).unwrap_or(TextInputType::Text),
            value,
            on_change,
            on_key_down,
            on_focus,
            on_blur,
            has_auto_focus: auto_focus,
            is_disabled: disabled,
            is_read_only: read_only,
            is_loading: pending,
            has_spell_check: spell_check,
            container_class_name: "kit-field input",
            control_class_name: classes!("input", class),
            status_variant: StatusVariant::Detached,
            reference,
            attributes,
        }
    }
}

#[component]
pub fn SearchField(props: TextFieldProps) -> Element {
    rsx! { TextField { ..props } }
}

#[component]
pub fn TextArea(
    #[props(into)] value: String,
    on_change: EventHandler<String>,
    placeholder: Option<String>,
    #[props(default)] auto_focus: bool,
    #[props(default)] disabled: bool,
    #[props(default)] read_only: bool,
    #[props(default = 3)] rows: i64,
    class: Option<String>,
    #[props(default)] spell_check: bool,
    id: Option<String>,
    aria_label: Option<String>,
    max_length: Option<i64>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_blur: Option<EventHandler<FocusEvent>>,
    on_paste: Option<EventHandler<ClipboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes, extends = textarea)] attributes: Vec<Attribute>,
) -> Element {
    let field_id = use_field_id();
    let own = use_element();
    let area = reference.unwrap_or(own);
    let added = classes!("input", class);
    use_after_every_render(move || {
        if let Some(area) = area.get() {
            for name in added.split_whitespace() {
                let _ = area.class_list().add_1(name);
            }
        }
    });
    let mut attributes = attributes;
    attributes.extend(max_length.map(|length| attribute("maxlength", length.to_string())));
    attributes.extend(on_paste.map(onpaste));
    let label = field_name(aria_label, placeholder.as_deref());
    attributes.extend(placeholder.map(|placeholder| attribute("placeholder", placeholder)));
    rsx! {
        ui::TextArea {
            id: id.or(field_id),
            label,
            is_label_hidden: true,
            width: Length::Css("100%".to_owned()),
            value,
            on_change,
            on_key_down,
            on_focus,
            on_blur,
            rows,
            has_auto_focus: auto_focus,
            is_disabled: disabled,
            is_read_only: read_only,
            has_spell_check: spell_check,
            container_class_name: "kit-field",
            control_class_name: "input",
            status_variant: StatusVariant::Detached,
            reference: area,
            attributes,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectOption<T> {
    pub value: T,
    pub label: String,
}

impl<T> SelectOption<T> {
    pub fn new(value: T, label: impl Into<String>) -> Self {
        SelectOption { value, label: label.into() }
    }
}

#[component]
pub fn Select<T: Clone + PartialEq + Display + 'static>(
    value: T,
    options: Vec<SelectOption<T>>,
    on_change: EventHandler<T>,
    #[props(default)] disabled: bool,
    label: Option<String>,
    #[props(default = Size::Md)] size: Size,
) -> Element {
    let field_id = use_field_id();
    let rows: Vec<SelectorOption> =
        options.iter().map(|option| SelectorOption { value: option.value.to_string(), label: option.label.clone(), is_disabled: false }).collect();
    rsx! {
        Selector {
            id: field_id,
            label: label.unwrap_or_else(|| t!("Choose")),
            is_label_hidden: true,
            size: ControlSize::from(size),
            container_class_name: "kit-field",
            control_class_name: "input select",
            value: value.to_string(),
            options: rows,
            on_change: move |next: String| {
                if let Some(option) = options.iter().find(|option| option.value.to_string() == next) {
                    on_change.call(option.value.clone());
                }
            },
            is_disabled: disabled,
        }
    }
}

#[component]
pub fn Toggle(checked: bool, on_change: EventHandler<bool>, label: Option<Label>, #[props(default)] disabled: bool) -> Element {
    let label = label.map(|label| label.0).filter(is_renderable);
    let text = label.as_ref().map(text_of).unwrap_or_default();
    let text = jskit::text::trim(&text);
    let name = if text.is_empty() { t!("Turn on") } else { text.to_owned() };
    let control = |hidden: bool| {
        rsx! {
            Switch {
                class: if hidden { "toggle-switch" } else { "toggle" },
                size: ControlSize::Sm,
                label: name.clone(),
                is_label_hidden: hidden,
                value: checked,
                on_change,
                is_disabled: disabled,
            }
        }
    };
    match label {
        None => control(true),
        Some(label) if is_text(&label) => control(false),
        Some(label) => rsx! { label { class: "toggle", {control(true)} span { {label} } } },
    }
}

#[component]
pub fn Slider(
    #[props(into)] value: f64,
    #[props(into)] min: f64,
    #[props(into)] max: f64,
    #[props(into)] step: Option<f64>,
    #[props(into)] label: String,
    on_change: EventHandler<f64>,
    #[props(default)] disabled: bool,
) -> Element {
    let fine = Some((max - min) / 200.0).filter(|step| *step != 0.0 && !step.is_nan()).unwrap_or(1.0);
    rsx! {
        ui::Slider {
            container_class_name: "slider",
            label,
            is_label_hidden: true,
            width: Length::Css("100%".to_owned()),
            value_display: if step.is_none() { SliderValueDisplay::None } else { SliderValueDisplay::Tooltip },
            min,
            max,
            step: step.unwrap_or(fine),
            value,
            on_change,
            is_disabled: disabled,
        }
    }
}

#[component]
pub fn TimePicker(
    #[props(into)] value: String,
    on_change: EventHandler<String>,
    #[props(default = 5)] minute_step: i64,
    label: Option<String>,
    #[props(default)] disabled: bool,
) -> Element {
    rsx! {
        TimeInput {
            container_class_name: "time-picker",
            label: label.unwrap_or_else(|| t!("Time")),
            is_label_hidden: true,
            hour_format: HourFormat::H12,
            increment: minute_step,
            value,
            on_change: move |value: Option<String>| {
                if let Some(value) = value {
                    on_change.call(value.chars().take(5).collect());
                }
            },
            is_disabled: disabled,
        }
    }
}
