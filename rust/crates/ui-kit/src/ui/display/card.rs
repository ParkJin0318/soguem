use ui_base::prelude::*;
use ui_base::{NativeEvent, window};
use web_sys::{FocusOptions, HtmlElement};

use super::{SurfaceElevation, WASH};
use crate::ui::form::use_checked;
use crate::ui::hooks::{emit, merged};
use crate::ui::layout::{SpacingStep, joined, space, styled};
use crate::ui::motion::{RiseStyle, use_rise};

jskit::string_enum! {
    pub enum CardVariant {
        Default = "default", Transparent = "transparent", Muted = "muted", Blue = "blue", Cyan = "cyan", Gray = "gray", Green = "green",
        Orange = "orange", Pink = "pink", Purple = "purple", Red = "red", Teal = "teal", Yellow = "yellow"
    }
}

const INTERACTIVE: &str = "a[href], button, input, select, textarea, label, summary, [role=\"button\"], [role=\"link\"], [role=\"checkbox\"], [role=\"switch\"], [role=\"menuitem\"], [role=\"tab\"], [contenteditable=\"true\"]";

fn from_control(event: &MouseEvent, container: &HtmlElement) -> bool {
    let Some(target) = event.native_target().filter(|target| target != container.as_ref() as &web_sys::Element) else { return false };
    let Ok(Some(control)) = target.closest(INTERACTIVE) else { return false };
    container.contains(Some(&control)) && control != **container
}

fn selecting(container: &HtmlElement) -> bool {
    window()
        .get_selection()
        .ok()
        .flatten()
        .is_some_and(|selection| !selection.is_collapsed() && selection.to_string().length() > 0 && container.contains(selection.anchor_node().as_ref()))
}

fn card_look(variant: CardVariant) -> &'static str {
    match variant {
        CardVariant::Default => "bg-card",
        CardVariant::Transparent => "border border-line",
        CardVariant::Muted => "bg-panel",
        CardVariant::Blue => "bg-(--tint-blue)",
        CardVariant::Cyan => "bg-(--tint-cyan)",
        CardVariant::Gray => "bg-(--tint-silver)",
        CardVariant::Green => "bg-(--tint-green)",
        CardVariant::Orange => "bg-(--tint-orange)",
        CardVariant::Pink => "bg-(--tint-pink)",
        CardVariant::Purple => "bg-(--tint-purple)",
        CardVariant::Red => "bg-(--tint-red)",
        CardVariant::Teal => "bg-(--tint-teal)",
        CardVariant::Yellow => "bg-(--tint-yellow)",
    }
}

fn card_wash(variant: CardVariant) -> Option<&'static str> {
    match variant {
        CardVariant::Default | CardVariant::Transparent | CardVariant::Muted => None,
        CardVariant::Blue => Some("[background-image:linear-gradient(var(--tint-blue),var(--tint-blue))]"),
        CardVariant::Cyan => Some("[background-image:linear-gradient(var(--tint-cyan),var(--tint-cyan))]"),
        CardVariant::Gray => Some("[background-image:linear-gradient(var(--tint-silver),var(--tint-silver))]"),
        CardVariant::Green => Some("[background-image:linear-gradient(var(--tint-green),var(--tint-green))]"),
        CardVariant::Orange => Some("[background-image:linear-gradient(var(--tint-orange),var(--tint-orange))]"),
        CardVariant::Pink => Some("[background-image:linear-gradient(var(--tint-pink),var(--tint-pink))]"),
        CardVariant::Purple => Some("[background-image:linear-gradient(var(--tint-purple),var(--tint-purple))]"),
        CardVariant::Red => Some("[background-image:linear-gradient(var(--tint-red),var(--tint-red))]"),
        CardVariant::Teal => Some("[background-image:linear-gradient(var(--tint-teal),var(--tint-teal))]"),
        CardVariant::Yellow => Some("[background-image:linear-gradient(var(--tint-yellow),var(--tint-yellow))]"),
    }
}

fn is_flat(elevation: SurfaceElevation) -> bool {
    matches!(elevation, SurfaceElevation::None | SurfaceElevation::Low)
}

fn card_lift(elevation: SurfaceElevation) -> String {
    classes!("ui-lift", (!is_flat(elevation)).then_some("[--ui-lift-shadow:var(--shadow-modal)]"))
}

fn card_face(variant: CardVariant, elevation: SurfaceElevation) -> String {
    if is_flat(elevation) {
        return classes!("ui-card rounded-xl", card_look(variant));
    }
    classes!("ui-card popover-surface", (elevation == SurfaceElevation::High).then_some("shadow-modal"), card_wash(variant))
}

fn risen(rise: &RiseStyle, style: Option<&str>) -> Vec<Attribute> {
    styled([], joined(rise.style.as_deref(), style).as_deref())
}

#[component]
pub fn Card(
    #[props(default = CardVariant::Default)] variant: CardVariant,
    #[props(default = SpacingStep::S4, into)] padding: SpacingStep,
    #[props(default = SurfaceElevation::None)] elevation: SurfaceElevation,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let root = use_element();
    let rise = use_rise(None, root);
    let mut own = risen(&rise, style.as_deref());
    own.push(onmounted(root.mount()));
    let all = merged(attributes, own);
    rsx! {
        div { class: classes!(card_face(variant, elevation), space::p(padding), rise.class, class), ..all, {children} }
    }
}

#[component]
pub fn ClickableCard(
    label: String,
    on_click: Option<EventHandler<MouseEvent>>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = CardVariant::Default)] variant: CardVariant,
    #[props(default = SpacingStep::S4, into)] padding: SpacingStep,
    #[props(default = SurfaceElevation::None)] elevation: SurfaceElevation,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let root = use_element();
    let rise = use_rise(None, root);
    let press = move |event: MouseEvent| {
        let Some(container) = root.get().filter(|_| !is_disabled) else { return };
        if !from_control(&event, &container) && !selecting(&container) {
            emit(on_click, event);
        }
    };
    let mut own = risen(&rise, style.as_deref());
    own.push(onclick(press));
    own.push(onmounted(root.mount()));
    let all = merged(attributes, own);
    rsx! {
        div {
            class: classes!(
                "relative",
                card_face(variant, elevation),
                space::p(padding),
                (!is_disabled).then_some(WASH),
                (!is_disabled).then(|| card_lift(elevation)),
                is_disabled.then_some("opacity-50"),
                "has-[[data-card-target]:focus-visible]:outline-2 has-[[data-card-target]:focus-visible]:outline-offset-2 has-[[data-card-target]:focus-visible]:outline-focus",
                rise.class,
                class,
            ),
            ..all,
            button {
                r#type: "button",
                "data-card-target": "",
                "aria-label": "{label}",
                "aria-disabled": is_disabled.then_some("true"),
                class: "sr-only",
                onclick: move |event| {
                    event.halt();
                    if !is_disabled {
                        emit(on_click, event);
                    }
                },
            }
            {children}
        }
    }
}

#[component]
pub fn SelectableCard(
    label: String,
    is_selected: bool,
    on_change: EventHandler<bool>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = CardVariant::Default)] variant: CardVariant,
    #[props(default = SpacingStep::S4, into)] padding: SpacingStep,
    #[props(default = SurfaceElevation::None)] elevation: SurfaceElevation,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let root = use_element();
    let rise = use_rise(None, root);
    let input = use_element();
    let rerender = use_checked(input, is_selected);
    let toggle = move || {
        if !is_disabled {
            on_change.call(!is_selected);
        }
    };
    let press = move |event: MouseEvent| {
        let Some(container) = root.get() else { return };
        if from_control(&event, &container) || selecting(&container) {
            return;
        }
        toggle();
        if let Some(input) = input.get() {
            let options = FocusOptions::new();
            options.set_prevent_scroll(true);
            let _ = input.focus_with_options(&options);
        }
    };
    let on_key_down = move |event: KeyboardEvent| {
        if event.is_composing() {
            return;
        }
        let key = event.key().to_string();
        if is_disabled && (key == " " || key == "Enter") {
            event.prevent_default();
        } else if key == "Enter" {
            event.prevent_default();
            toggle();
        }
    };
    let mut own = risen(&rise, style.as_deref());
    own.push(onclick(press));
    own.push(onmounted(root.mount()));
    let all = merged(attributes, own);
    rsx! {
        div {
            "data-selected": is_selected.then_some("true"),
            class: classes!(
                "relative",
                card_face(variant, elevation),
                space::p(padding),
                is_selected.then_some("inset-ring-[1.5px] inset-ring-accent"),
                (!is_disabled).then_some(WASH),
                (!is_disabled).then(|| card_lift(elevation)),
                is_disabled.then_some("opacity-50"),
                "has-[>input:focus-visible]:outline-2 has-[>input:focus-visible]:outline-offset-2 has-[>input:focus-visible]:outline-focus",
                rise.class,
                class,
            ),
            ..all,
            input {
                onmounted: input.mount(),
                r#type: "checkbox",
                class: "sr-only",
                checked: is_selected,
                "aria-label": "{label}",
                "aria-disabled": is_disabled.then_some("true"),
                onchange: move |_| {
                    toggle();
                    rerender.now();
                },
                onkeydown: on_key_down,
            }
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 높이가_있는_카드는_뜬_바탕을_쓴다() {
        assert_eq!(card_face(CardVariant::Default, SurfaceElevation::Low), "ui-card rounded-xl bg-card");
        assert_eq!(card_face(CardVariant::Default, SurfaceElevation::Med), "ui-card popover-surface");
        assert_eq!(
            card_face(CardVariant::Gray, SurfaceElevation::High),
            "ui-card popover-surface shadow-modal [background-image:linear-gradient(var(--tint-silver),var(--tint-silver))]"
        );
        assert_eq!(card_lift(SurfaceElevation::None), "ui-lift");
        assert_eq!(card_lift(SurfaceElevation::High), "ui-lift [--ui-lift-shadow:var(--shadow-modal)]");
    }
}
