use ui_base::prelude::*;

use super::label::inline;
use crate::ui;
use crate::ui::layout::{is_renderable, rendered};
use crate::ui::{
    BadgeVariant, CardVariant, ChevronPosition, EmptyState, Heading, Item, ItemDensity, Kbd, ProgressVariant, SpinnerSize, StatusDotVariant, Text, TextColor,
    TextType, use_pop,
};

jskit::string_enum! {
    pub enum Role { Red = "red", Yellow = "yellow", Blue = "blue", Green = "green", Purple = "purple", Accent = "accent", Brand = "brand" }
    pub enum CardStyle { Cream = "cream", Outline = "outline" }
}

#[component]
pub fn PageHeader(
    title: Element,
    subtitle: Option<Element>,
    tabs: Option<Element>,
    #[props(default = true)] divider: bool,
    leading: Option<Element>,
    #[props(default)] compact: bool,
    children: Element,
) -> Element {
    let ruled = divider && tabs.is_none();
    rsx! {
        header { class: "page-header", "data-divider": ruled.then_some(""), "data-compact": compact.then_some(""),
            div { class: "page-header-row",
                {leading}
                div { class: "page-heading",
                    Heading { level: 1, max_lines: 1, class: "page-title", {title} }
                    if let Some(subtitle) = rendered(subtitle) {
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, r#as: "div", max_lines: 1, class: "page-subtitle", {subtitle} }
                    }
                }
                if is_renderable(&children) {
                    div { class: "page-actions", {children} }
                }
            }
            if let Some(tabs) = tabs {
                div { class: "page-tabs", {tabs} }
            }
        }
    }
}

#[component]
pub fn Card(title: Option<String>, #[props(default = CardStyle::Cream)] style: CardStyle, trailing: Option<Element>, children: Element) -> Element {
    let variant = if style == CardStyle::Outline { CardVariant::Transparent } else { CardVariant::Default };
    rsx! {
        ui::Card { class: "card", variant, "data-style": style.as_str(),
            if let Some(title) = title.filter(|title| !title.is_empty()) {
                div { class: "card-title",
                    Heading { level: 4, accessibility_level: 3, class: "card-title-text", "{title}" }
                    {trailing}
                }
            }
            {children}
        }
    }
}

fn chip_variant(role: Role) -> BadgeVariant {
    match role {
        Role::Red => BadgeVariant::Error,
        Role::Yellow => BadgeVariant::Yellow,
        Role::Blue => BadgeVariant::Blue,
        Role::Green => BadgeVariant::Green,
        Role::Purple => BadgeVariant::Purple,
        Role::Accent => BadgeVariant::Accent,
        Role::Brand => BadgeVariant::Warning,
    }
}

#[component]
pub fn Chip(role: Option<Role>, children: Element) -> Element {
    rsx! {
        ui::Badge { class: "chip", "data-role": role.map(|role| role.as_str()), variant: role.map_or(BadgeVariant::Neutral, chip_variant), label: inline(children) }
    }
}

#[component]
pub fn Badge(count: i64) -> Element {
    if count <= 0 {
        return VNode::empty();
    }
    rsx! { ui::Badge { class: "badge", variant: BadgeVariant::Warning, label: count } }
}

#[component]
pub fn Empty(#[props(into)] title: String, hint: Option<String>, children: Element) -> Element {
    rsx! {
        EmptyState {
            class: "empty-state",
            title: rsx! { "{title}" },
            description: hint.map(|hint| rsx! { "{hint}" }),
            actions: rendered(Some(children)),
            is_compact: true,
        }
    }
}

#[component]
pub fn ListGroupHeader(children: Element) -> Element {
    rsx! { Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "list-group-header", {children} } }
}

#[component]
pub fn ListRow(
    on_select: Option<EventHandler<()>>,
    #[props(default)] selected: bool,
    class: Option<String>,
    #[props(default)] fresh: bool,
    children: Element,
) -> Element {
    let select = use_callback(move |_: MouseEvent| {
        if let Some(on_select) = on_select {
            on_select.call(());
        }
    });
    let on_click = on_select.map(|_| select);
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            tabindex: -1,
            aria_selected: selected,
            density: ItemDensity::Compact,
            class: classes!("kit-list-row", fresh.then_some("ui-flash")),
            is_selected: selected,
            on_click,
            label: rsx! { div { class: classes!("kit-list-row-body", class), {children} } },
        }
    }
}

fn spinner_size(px: f64) -> SpinnerSize {
    match px {
        px if px <= 12.0 => SpinnerSize::Sm,
        px if px <= 16.0 => SpinnerSize::Md,
        px if px <= 22.0 => SpinnerSize::Lg,
        _ => SpinnerSize::Xl,
    }
}

#[component]
pub fn Spinner(#[props(default = 14.0, into)] size: f64) -> Element {
    rsx! { ui::Spinner { class: "spinner", size: spinner_size(size) } }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkedPart {
    pub text: String,
    pub mark: bool,
}

#[component]
pub fn MarkedText(parts: Vec<MarkedPart>) -> Element {
    rsx! {
        for (at , part) in parts.into_iter().enumerate() {
            if part.mark {
                mark { key: "{at}", class: "text-mark", "{part.text}" }
            } else {
                Fragment { key: "{at}", "{part.text}" }
            }
        }
    }
}

#[component]
pub fn Shortcut(#[props(into)] keys: Vec<String>) -> Element {
    rsx! { Kbd { class: "shortcut", "aria-hidden": "true", keys: keys.join("+") } }
}

#[component]
pub fn SectionTitle(trailing: Option<Element>, children: Element) -> Element {
    rsx! {
        div { class: "section-title",
            Text { r#type: TextType::Label, color: TextColor::Secondary, max_lines: 1, class: "section-title-text", {children} }
            {trailing}
        }
    }
}

fn dot_variant(role: Role) -> StatusDotVariant {
    match role {
        Role::Red => StatusDotVariant::Error,
        Role::Yellow | Role::Brand => StatusDotVariant::Warning,
        Role::Green => StatusDotVariant::Success,
        Role::Blue | Role::Purple | Role::Accent => StatusDotVariant::Accent,
    }
}

#[component]
pub fn StatusDot(role: Option<Role>, #[props(default)] pulse: bool, label: Option<String>) -> Element {
    let pop = use_pop(role == Some(Role::Green));
    rsx! {
        ui::StatusDot {
            class: classes!("status-dot", pop),
            variant: role.map_or(StatusDotVariant::Neutral, dot_variant),
            is_pulsing: pulse,
            "aria-hidden": label.is_none().then_some("true"),
            label: label.unwrap_or_default(),
        }
    }
}

fn progress_variant(role: Role) -> ProgressVariant {
    match role {
        Role::Red => ProgressVariant::Error,
        Role::Yellow | Role::Brand => ProgressVariant::Warning,
        Role::Green => ProgressVariant::Success,
        Role::Blue | Role::Purple | Role::Accent => ProgressVariant::Accent,
    }
}

#[component]
pub fn ProgressBar(#[props(into)] value: f64, role: Option<Role>, #[props(into)] height: Option<f64>, label: Option<String>) -> Element {
    let value = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    rsx! {
        ui::ProgressBar {
            class: "progress",
            value,
            max: 1.0,
            label: label.unwrap_or_else(|| t!("Progress")),
            is_label_hidden: true,
            variant: role.map_or(ProgressVariant::Neutral, progress_variant),
            style: height.map(|height| format!("--progress-height:{}", ui::px(height))),
            "data-thin": height.is_some().then_some("true"),
        }
    }
}

#[component]
pub fn Bubble(class: Option<String>, children: Element) -> Element {
    rsx! { div { class: classes!("bubble selectable", class), {children} } }
}

#[component]
pub fn Collapsible(
    title: Element,
    trailing: Option<Element>,
    #[props(default)] default_open: bool,
    open: Option<bool>,
    on_toggle: Option<EventHandler<bool>>,
    children: Element,
) -> Element {
    let mut own = use_signal(|| default_open);
    let is_open = open.unwrap_or_else(|| own());
    let mut seen = use_hook(|| CopyValue::new(false));
    if is_open && !seen.cloned() {
        seen.set(true);
    }
    let trigger = rsx! {
        Text { r#as: "span", r#type: TextType::Body, color: TextColor::Inherit, class: "collapsible-head",
            span { class: "truncate collapsible-title", {title} }
            {trailing}
        }
    };
    rsx! {
        ui::Collapsible {
            class: "collapsible",
            chevron_position: ChevronPosition::Start,
            is_open,
            on_open_change: move |next| {
                own.set(next);
                if let Some(on_toggle) = on_toggle {
                    on_toggle.call(next);
                }
            },
            trigger,
            if seen.cloned() {
                {children}
            }
        }
    }
}
