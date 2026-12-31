use ui_base::prelude::*;

use super::hooks::{emit, merged};
use super::layout::{attribute, rendered};

jskit::string_enum! {
    pub enum ButtonVariant { Primary = "primary", Secondary = "secondary", Ghost = "ghost", Destructive = "destructive" }
    pub enum ButtonSize { Xs = "xs", Sm = "sm", Md = "md", Lg = "lg" }
    pub enum ButtonType { Button = "button", Submit = "submit", Reset = "reset" }
}

fn button_size(size: ButtonSize) -> Option<&'static str> {
    match size {
        ButtonSize::Xs => Some("ui-button-sm"),
        ButtonSize::Sm => Some("ui-button-md"),
        ButtonSize::Md => None,
        ButtonSize::Lg => Some("ui-button-lg"),
    }
}

fn button_variant(variant: ButtonVariant) -> Option<&'static str> {
    match variant {
        ButtonVariant::Primary => Some("ui-button-primary"),
        ButtonVariant::Secondary => None,
        ButtonVariant::Ghost => Some("ui-button-ghost"),
        ButtonVariant::Destructive => Some("ui-button-danger"),
    }
}

fn icon_size(size: ButtonSize) -> Option<&'static str> {
    match size {
        ButtonSize::Xs => Some("sm"),
        ButtonSize::Sm => Some("md"),
        ButtonSize::Md => None,
        ButtonSize::Lg => Some("lg"),
    }
}

#[component]
fn ButtonSpinner() -> Element {
    rsx! { span { "aria-hidden": "true", class: "ui-spinner size-3.5" } }
}

#[derive(Clone, Copy)]
struct ButtonEvents {
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
}

impl ButtonEvents {
    fn over(self, attributes: Vec<Attribute>) -> Vec<Attribute> {
        let mut own = Vec::new();
        own.extend(self.on_click.map(onclick));
        own.extend(self.on_mouse_down.map(onmousedown));
        own.extend(self.on_key_down.map(onkeydown));
        own.extend(self.reference.map(|reference| onmounted(reference.mount())));
        merged(attributes, own)
    }
}

#[component]
pub fn Button(
    label: String,
    #[props(default = ButtonVariant::Secondary)] variant: ButtonVariant,
    #[props(default = ButtonSize::Md)] size: ButtonSize,
    icon: Option<Element>,
    end_content: Option<Element>,
    children: Option<Element>,
    tooltip: Option<String>,
    title: Option<String>,
    aria_label: Option<String>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_loading: bool,
    #[props(default = false)] disabled: bool,
    #[props(default = ButtonType::Button)] r#type: ButtonType,
    class: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let all = ButtonEvents { on_click, on_mouse_down, on_key_down, reference }.over(attributes);
    let named = children.is_some().then(|| aria_label.unwrap_or_else(|| label.clone()));
    rsx! {
        button {
            r#type: r#type.as_str(),
            "aria-label": named,
            title: tooltip.or(title),
            disabled: is_disabled || disabled,
            "aria-busy": is_loading.then_some("true"),
            "data-pending": is_loading.then_some("true"),
            class: classes!("ui-button", button_size(size), button_variant(variant), class),
            ..all,
            if is_loading {
                ButtonSpinner {}
            } else {
                {icon}
            }
            if let Some(children) = children {
                {children}
            } else {
                span { class: "truncate", "{label}" }
            }
            {rendered(end_content)}
        }
    }
}

#[component]
pub fn IconButton(
    label: String,
    icon: Element,
    #[props(default = ButtonVariant::Ghost)] variant: ButtonVariant,
    #[props(default = ButtonSize::Md)] size: ButtonSize,
    tooltip: Option<String>,
    title: Option<String>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_loading: bool,
    #[props(default = false)] disabled: bool,
    is_pressed: Option<bool>,
    #[props(default = ButtonType::Button)] r#type: ButtonType,
    class: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let mut attributes = attributes;
    attributes.retain(|attribute| attribute.name != "aria-label" && attribute.name != "aria-pressed");
    let all = ButtonEvents { on_click, on_mouse_down, on_key_down, reference }.over(attributes);
    rsx! {
        button {
            r#type: r#type.as_str(),
            "aria-label": "{label}",
            title: tooltip.or(title).unwrap_or_else(|| label.clone()),
            "aria-pressed": is_pressed.map(|pressed| pressed.to_string()),
            disabled: is_disabled || disabled,
            "aria-busy": is_loading.then_some("true"),
            "data-pending": is_loading.then_some("true"),
            "data-size": icon_size(size),
            class: classes!(
                "ui-icon-button",
                (variant == ButtonVariant::Secondary).then_some("bg-control text-ink"),
                (variant == ButtonVariant::Primary).then_some("bg-ink text-app hover:bg-ink"),
                class,
            ),
            ..all,
            if is_loading {
                ButtonSpinner {}
            } else {
                {icon}
            }
        }
    }
}

#[component]
pub fn ToggleButton(
    is_pressed: bool,
    label: String,
    #[props(default = ButtonSize::Md)] size: ButtonSize,
    #[props(default = false)] is_icon_only: bool,
    icon: Option<Element>,
    end_content: Option<Element>,
    children: Option<Element>,
    tooltip: Option<String>,
    title: Option<String>,
    aria_label: Option<String>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_loading: bool,
    #[props(default = false)] disabled: bool,
    #[props(default = ButtonType::Button)] r#type: ButtonType,
    class: Option<String>,
    on_pressed_change: Option<EventHandler<bool>>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let pressed = move |event: MouseEvent| {
        emit(on_click, event);
        emit(on_pressed_change, !is_pressed);
    };
    if is_icon_only {
        return rsx! {
            IconButton {
                label, icon: icon.unwrap_or_else(VNode::empty), size, is_pressed, class, tooltip, title, is_disabled, is_loading, disabled, r#type,
                on_click: pressed, on_mouse_down, on_key_down, reference, attributes,
            }
        };
    }
    let attributes = merged(attributes, [attribute("aria-pressed", is_pressed.to_string())]);
    rsx! {
        Button {
            label, icon, size, variant: ButtonVariant::Ghost, class, end_content, tooltip, title, aria_label, is_disabled, is_loading, disabled, r#type,
            on_click: pressed, on_mouse_down, on_key_down, reference, attributes, children,
        }
    }
}

#[component]
pub fn ButtonGroup(label: String, size: Option<ButtonSize>, class: Option<String>, children: Element) -> Element {
    let _ = size;
    rsx! {
        div { role: "group", "aria-label": "{label}", class: classes!("inline-flex items-center gap-1", class), {children} }
    }
}
