use ui_base::NativeEvent;
use ui_base::icons::X;
use ui_base::prelude::*;
use wasm_bindgen::JsCast;

use super::field::{Description, FieldLabel, FieldStatus, StatusLine, StatusVariant, is_error, status_below, status_tip};
use super::{ControlSize, described_by, use_live_text, use_undo_steps, width_style};
use crate::ui::hooks::{emit, merged};
use crate::ui::layout::{Length, attribute, rendered, taken};

jskit::string_enum! {
    pub enum TextInputType { Text = "text", Password = "password", Email = "email", Search = "search", Tel = "tel", Url = "url" }
}

pub fn focus_at_start(area: ElementRef) {
    if let Some(area) = area.get().and_then(|area| area.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) {
        let _ = area.set_selection_range(0, 0);
        let _ = area.focus();
    }
}

struct Naming {
    label: Option<String>,
    described_by: Option<String>,
    invalid: Option<String>,
}

fn named(attributes: &mut Vec<Attribute>, label: &str, is_label_hidden: bool, invalid: bool, ids: [Option<String>; 2]) -> Naming {
    let own_label = taken(attributes, "aria-label");
    let own_description = taken(attributes, "aria-describedby");
    let own_invalid = taken(attributes, "aria-invalid");
    let [description, status] = ids;
    Naming {
        label: if is_label_hidden { own_label.or_else(|| Some(label.to_owned())) } else { own_label },
        described_by: described_by([own_description, description, status]),
        invalid: if invalid { Some("true".to_owned()) } else { own_invalid },
    }
}

fn spell_check(on: Option<bool>) -> Option<&'static str> {
    on.map(|on| if on { "true" } else { "false" })
}

#[component]
pub fn TextInput(
    reference: Option<ElementRef>,
    id: Option<String>,
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    value: String,
    on_change: Option<EventHandler<String>>,
    #[props(default = TextInputType::Text)] r#type: TextInputType,
    #[props(default = ControlSize::Md)] size: ControlSize,
    width: Option<Length>,
    #[props(default = false)] has_auto_focus: bool,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_read_only: bool,
    #[props(default = false)] is_required: bool,
    #[props(default = false)] is_loading: bool,
    has_spell_check: Option<bool>,
    start_icon: Option<Element>,
    end_content: Option<Element>,
    #[props(default = false)] has_clear: bool,
    status: Option<FieldStatus>,
    #[props(default = StatusVariant::Attached)] status_variant: StatusVariant,
    container_class_name: Option<String>,
    control_class_name: Option<String>,
    class: Option<String>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_blur: Option<EventHandler<FocusEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_pointer_down: Option<EventHandler<PointerEvent>>,
    #[props(extends = GlobalAttributes, extends = input)] attributes: Vec<Attribute>,
) -> Element {
    let own_id = use_id();
    let description_id = use_id();
    let status_id = use_id();
    let own_ref = use_element();
    let frame = use_element();
    let live = use_live_text();
    let input = reference.unwrap_or(own_ref);
    use_mount(move || {
        if has_auto_focus {
            input.focus();
        }
    });

    let input_id = id.unwrap_or(own_id);
    let description = rendered(description);
    let invalid = is_error(status.as_ref());
    let below = status_below(status.as_ref(), status_variant);
    let clearable = has_clear && !value.is_empty() && !is_disabled && !is_read_only;
    let mut attributes = attributes;
    let naming = named(
        &mut attributes,
        &label,
        is_label_hidden,
        invalid,
        [description.is_some().then(|| description_id.clone()), below.is_some().then(|| status_id.clone())],
    );
    let own = [attribute("aria-label", naming.label), attribute("aria-describedby", naming.described_by), attribute("aria-invalid", naming.invalid)];
    let control = merged(attributes, own);
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1.5", container_class_name, class), ..width_style(width.as_ref()),
            if !is_label_hidden {
                FieldLabel { html_for: input_id.clone(), label, tooltip: label_tooltip }
            }
            if let Some(content) = description {
                Description { id: description_id, content }
            }
            div {
                onmounted: frame.mount(),
                class: classes!("ui-input", (size == ControlSize::Lg).then_some("min-h-9"), control_class_name),
                "data-size": (size == ControlSize::Sm).then_some("sm"),
                "data-invalid": invalid.then_some("true"),
                "data-disabled": is_disabled.then_some("true"),
                title: status_tip(status.as_ref(), status_variant),
                onpointerdown: move |event| {
                    if event.native_target() == frame.element() {
                        event.prevent_default();
                        input.focus();
                    }
                },
                {start_icon}
                input {
                    onmounted: input.mount(),
                    id: "{input_id}",
                    r#type: r#type.as_str(),
                    value: live.shown(&value),
                    class: "ui-input-control",
                    "aria-busy": is_loading.then_some("true"),
                    "data-autofocus": has_auto_focus.then_some(""),
                    disabled: is_disabled,
                    readonly: is_read_only,
                    required: is_required,
                    spellcheck: spell_check(has_spell_check),
                    oncompositionstart: move |event| live.start(&event),
                    oncompositionend: move |_| live.end(),
                    oninput: move |event| {
                        let text = event.value();
                        live.typed(&text);
                        emit(on_change, text);
                    },
                    onfocus: move |event| emit(on_focus, event),
                    onblur: move |event| emit(on_blur, event),
                    onkeydown: move |event| emit(on_key_down, event),
                    onclick: move |event| emit(on_click, event),
                    onpointerdown: move |event| emit(on_pointer_down, event),
                    ..control,
                }
                if is_loading {
                    span { "aria-hidden": "true", class: "ui-spinner size-3.5" }
                }
                if clearable {
                    button {
                        r#type: "button",
                        "aria-label": t!("Clear"),
                        title: t!("Clear"),
                        class: "ui-icon-button -me-1.5",
                        "data-size": "sm",
                        onclick: move |_| {
                            emit(on_change, String::new());
                            input.focus();
                        },
                        X { size: 14 }
                    }
                }
                {end_content}
            }
            if let Some(status) = below {
                StatusLine { id: status_id, status }
            }
        }
    }
}

#[component]
pub fn TextArea(
    reference: Option<ElementRef>,
    id: Option<String>,
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    value: String,
    on_change: Option<EventHandler<String>>,
    #[props(default = ControlSize::Md)] size: ControlSize,
    width: Option<Length>,
    #[props(default = 3)] rows: i64,
    #[props(default = false)] has_auto_focus: bool,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_read_only: bool,
    has_spell_check: Option<bool>,
    status: Option<FieldStatus>,
    #[props(default = StatusVariant::Attached)] status_variant: StatusVariant,
    container_class_name: Option<String>,
    control_class_name: Option<String>,
    class: Option<String>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_blur: Option<EventHandler<FocusEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_click: Option<EventHandler<MouseEvent>>,
    #[props(extends = GlobalAttributes, extends = textarea)] attributes: Vec<Attribute>,
) -> Element {
    let own_id = use_id();
    let description_id = use_id();
    let status_id = use_id();
    let own_ref = use_element();
    let live = use_live_text();
    let area = reference.unwrap_or(own_ref);
    use_undo_steps(area, &value);
    use_mount(move || {
        if has_auto_focus {
            focus_at_start(area);
        }
    });

    let area_id = id.unwrap_or(own_id);
    let description = rendered(description);
    let invalid = is_error(status.as_ref());
    let below = status_below(status.as_ref(), status_variant);
    let mut attributes = attributes;
    let naming = named(
        &mut attributes,
        &label,
        is_label_hidden,
        invalid,
        [description.is_some().then(|| description_id.clone()), below.is_some().then(|| status_id.clone())],
    );
    let mut own = vec![attribute("aria-label", naming.label), attribute("aria-describedby", naming.described_by), attribute("aria-invalid", naming.invalid)];
    if status_variant == StatusVariant::Tooltip {
        own.push(attribute("title", status_tip(status.as_ref(), status_variant)));
    }
    let control = merged(attributes, own);
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1.5", container_class_name, class), ..width_style(width.as_ref()),
            if !is_label_hidden {
                FieldLabel { html_for: area_id.clone(), label, tooltip: label_tooltip }
            }
            if let Some(content) = description {
                Description { id: description_id, content }
            }
            textarea {
                onmounted: area.mount(),
                id: "{area_id}",
                value: live.shown(&value),
                rows,
                class: classes!("ui-input", (size == ControlSize::Sm).then_some("px-2 py-1.5"), control_class_name),
                "data-invalid": invalid.then_some("true"),
                "data-disabled": is_disabled.then_some("true"),
                "data-autofocus": has_auto_focus.then_some(""),
                disabled: is_disabled,
                readonly: is_read_only,
                spellcheck: spell_check(has_spell_check),
                oncompositionstart: move |event| live.start(&event),
                oncompositionend: move |_| live.end(),
                oninput: move |event| {
                    let text = event.value();
                    live.typed(&text);
                    emit(on_change, text);
                },
                onfocus: move |event| emit(on_focus, event),
                onblur: move |event| emit(on_blur, event),
                onkeydown: move |event| emit(on_key_down, event),
                onclick: move |event| emit(on_click, event),
                ..control,
            }
            if let Some(status) = below {
                StatusLine { id: status_id, status }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 바깥에서_준_이름과_설명을_합친다() {
        let mut given =
            vec![attribute("aria-label", "바깥".to_owned()), attribute("aria-describedby", "x".to_owned()), attribute("role", "combobox".to_owned())];
        let naming = named(&mut given, "안", true, true, [Some("d".to_owned()), None]);
        assert_eq!(naming.label.as_deref(), Some("바깥"));
        assert_eq!(naming.described_by.as_deref(), Some("x d"));
        assert_eq!(naming.invalid.as_deref(), Some("true"));
        assert_eq!(given.len(), 1);
        let bare = named(&mut Vec::new(), "안", true, false, [None, None]);
        assert_eq!((bare.label.as_deref(), bare.described_by, bare.invalid), (Some("안"), None, None));
        assert_eq!(named(&mut Vec::new(), "안", false, false, [None, None]).label, None);
    }
}
