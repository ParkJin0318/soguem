use ui_base::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::icons::{Check, Copy};
use crate::ui::layout::{is_text, rendered, taken, text_of};
use crate::ui::{self, ButtonSize, ButtonType, Link, ToggleButton};

jskit::string_enum! {
    pub enum ButtonVariant { Default = "default", Primary = "primary", Brand = "brand", Ghost = "ghost", Danger = "danger", Link = "link" }
    pub enum Size { Md = "md", Sm = "sm", Xs = "xs" }
}

impl From<Size> for ButtonSize {
    fn from(size: Size) -> Self {
        match size {
            Size::Md => ButtonSize::Md,
            Size::Sm => ButtonSize::Sm,
            Size::Xs => ButtonSize::Xs,
        }
    }
}

fn ui_variant(variant: ButtonVariant) -> ui::ButtonVariant {
    match variant {
        ButtonVariant::Default | ButtonVariant::Link => ui::ButtonVariant::Secondary,
        ButtonVariant::Primary | ButtonVariant::Brand => ui::ButtonVariant::Primary,
        ButtonVariant::Ghost => ui::ButtonVariant::Ghost,
        ButtonVariant::Danger => ui::ButtonVariant::Destructive,
    }
}

fn pressed_of(pressed: Option<bool>, attributes: &mut Vec<Attribute>) -> Option<bool> {
    let given = taken(attributes, "aria-pressed").map(|value| value == "true");
    pressed.or(given)
}

#[component]
pub fn Button(
    #[props(default = ButtonVariant::Default)] variant: ButtonVariant,
    #[props(default = Size::Md)] size: Size,
    #[props(default)] pending: bool,
    #[props(default)] disabled: bool,
    title: Option<String>,
    class: Option<String>,
    #[props(default = ButtonType::Button)] r#type: ButtonType,
    aria_label: Option<String>,
    aria_pressed: Option<bool>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut attributes = attributes;
    let pressed = pressed_of(aria_pressed, &mut attributes);
    let named = taken(&mut attributes, "aria-label");
    let label = aria_label.or(named).unwrap_or_else(|| {
        let text = text_of(&children);
        let text = jskit::text::trim(&text);
        if text.is_empty() { title.clone().unwrap_or_default() } else { text.to_owned() }
    });
    let tooltip = title.filter(|title| *title != label);
    let class = classes!("button", class);
    if variant == ButtonVariant::Link {
        attributes.extend(on_mouse_down.map(onmousedown));
        attributes.extend(on_key_down.map(onkeydown));
        attributes.extend(reference.map(|reference| onmounted(reference.mount())));
        return rsx! {
            Link {
                label, class, "data-kit-variant": variant.as_str(), "data-kit-size": size.as_str(), tooltip, is_disabled: disabled || pending, is_standalone: true,
                on_click, attributes, {children}
            }
        };
    }
    let content = rendered(Some(children)).filter(|children| !is_text(children)).map(|children| rsx! { span { class: "button-content", {children} } });
    if let Some(is_pressed) = pressed {
        return rsx! {
            ToggleButton {
                label, class, "data-kit-variant": variant.as_str(), "data-kit-size": size.as_str(), tooltip, size: ButtonSize::from(size), is_disabled: disabled,
                is_loading: pending, r#type, is_pressed, on_click, on_mouse_down, on_key_down, reference, attributes, children: content,
            }
        };
    }
    rsx! {
        ui::Button {
            label, class, "data-kit-variant": variant.as_str(), "data-kit-size": size.as_str(), tooltip, size: ButtonSize::from(size), is_disabled: disabled,
            is_loading: pending, r#type, variant: ui_variant(variant), on_click, on_mouse_down, on_key_down, reference, attributes, children: content,
        }
    }
}

#[component]
pub fn IconButton(
    label: String,
    #[props(default = Size::Sm)] size: Size,
    #[props(default)] pending: bool,
    #[props(default)] disabled: bool,
    class: Option<String>,
    aria_pressed: Option<bool>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut attributes = attributes;
    let pressed = pressed_of(aria_pressed, &mut attributes);
    let class = classes!("icon-button", class);
    if let Some(is_pressed) = pressed {
        return rsx! {
            ToggleButton {
                tooltip: label.clone(), label, icon: children, class, "data-kit-size": size.as_str(), size: ButtonSize::from(size), is_disabled: disabled,
                is_loading: pending, is_icon_only: true, is_pressed, on_click, on_mouse_down, on_key_down, reference, attributes,
            }
        };
    }
    rsx! {
        ui::IconButton {
            tooltip: label.clone(), label, icon: children, class, "data-kit-size": size.as_str(), size: ButtonSize::from(size), is_disabled: disabled,
            is_loading: pending, variant: ui::ButtonVariant::Ghost, on_click, on_mouse_down, on_key_down, reference, attributes,
        }
    }
}

pub fn write_clipboard(text: &str) {
    let navigator = window().navigator();
    if !js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|clipboard| clipboard.is_object()) {
        return;
    }
    let written = navigator.clipboard().write_text(text);
    wasm_bindgen_futures::spawn_local(async move {
        let _ = JsFuture::from(written).await;
    });
}

#[component]
pub fn CopyButton(#[props(into)] text: String) -> Element {
    let mut copied = use_signal(|| false);
    rsx! {
        IconButton {
            label: if copied() { t!("Copied") } else { t!("Copy") },
            on_click: move |_| {
                write_clipboard(&text);
                copied.set(true);
                after(1200, move || copied.set(false));
            },
            if copied() {
                Check { size: 14, color: "var(--color-success)", class: "ui-check-pop" }
            } else {
                Copy { size: 14 }
            }
        }
    }
}
