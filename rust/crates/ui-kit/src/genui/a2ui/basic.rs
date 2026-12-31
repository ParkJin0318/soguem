use std::sync::LazyLock;

use indexmap::IndexSet;
use serde_json::Value;
use shared_base::t;
use shared_content::A2UIComponent;
use ui_base::prelude::*;

use super::surface_view::{A2UIRegistry, A2UIRenderContext, A2UIRenderer};
use crate::icons::{self, LucideIcon};
use crate::kit::{Button, ButtonVariant};
use crate::markdown::Markdown;
use crate::ui::{
    self, Card, CardVariant, CheckboxInput, CheckboxList, CheckboxListItem, CrossAlign, Divider, FormDensity, Grid, GridColumns, HStack, Heading, IconGlyph,
    RadioList, RadioListItem, SelectableCard, SpacingStep, StackWrap, Text, TextColor, TextInput, TextType, VStack, display::glyph,
};

fn icon_named(name: &str) -> Option<IconGlyph> {
    let icon: LucideIcon = match name {
        "info" => icons::Info,
        "check" => icons::Check,
        "warning" => icons::CircleAlert,
        "sparkles" => icons::Sparkles,
        "folder" => icons::Folder,
        "user" => icons::User,
        "key" => icons::KeyRound,
        "link" => icons::Link,
        "code" => icons::Code,
        "review" => icons::GitPullRequest,
        "ticket" => icons::Ticket,
        "board" => icons::SquareKanban,
        "meeting" => icons::Mic,
        "notes" => icons::BookOpen,
        "calendar" => icons::CalendarDays,
        "design" => icons::Palette,
        "crash" => icons::Bug,
        "chat" => icons::MessageSquare,
        "terminal" => icons::SquareTerminal,
        "device" => icons::Smartphone,
        _ => return None,
    };
    Some(IconGlyph(icon))
}

fn drawn(icon: IconGlyph, class: &str) -> Element {
    glyph(icon.0, 16.0, class.to_owned(), Vec::new())
}

pub fn text_of(ctx: &A2UIRenderContext, value: Option<&Value>) -> String {
    match ctx.read(value) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => jskit::num::to_string(number.as_f64().unwrap_or(f64::NAN)),
        _ => String::new(),
    }
}

fn prop_text<'a>(component: &'a A2UIComponent, name: &str) -> Option<&'a str> {
    component.prop(name).and_then(Value::as_str)
}

fn gap_of(component: &A2UIComponent) -> SpacingStep {
    match prop_text(component, "gap") {
        Some("small") => SpacingStep::S15,
        Some("large") => SpacingStep::S5,
        _ => SpacingStep::S3,
    }
}

#[component]
pub fn ActionButton(component: A2UIComponent, ctx: A2UIRenderContext, label: String) -> Element {
    let variant = if prop_text(&component, "variant") == Some("primary") { ButtonVariant::Primary } else { ButtonVariant::Default };
    let disabled = ctx.locked || ctx.busy;
    let pending = ctx.pressing.as_deref() == Some(component.id.as_str());
    rsx! {
        Button { variant, disabled, pending, on_click: move |_| ctx.press(&component.id), "{label}" }
    }
}

#[derive(Clone, PartialEq)]
struct Choice {
    value: String,
    label: String,
    description: Option<String>,
    icon: Option<IconGlyph>,
}

impl Choice {
    fn description(&self) -> Option<Element> {
        self.description.as_ref().map(|description| rsx! { "{description}" })
    }
}

fn options_of(component: &A2UIComponent) -> Vec<Choice> {
    let options = component.prop("options").and_then(Value::as_array).into_iter().flatten();
    options
        .filter_map(|option| {
            let text = |name: &str| option.get(name).and_then(Value::as_str);
            Some(Choice {
                value: text("value")?.to_owned(),
                label: text("label")?.to_owned(),
                description: text("description").map(str::to_owned),
                icon: text("icon").and_then(icon_named),
            })
        })
        .collect()
}

fn ordered(options: &[Choice], chosen: &IndexSet<String>) -> Vec<String> {
    options.iter().map(|option| option.value.clone()).filter(|value| chosen.contains(value)).collect()
}

fn choice_picker(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { ChoicePicker { component: component.clone(), ctx: ctx.clone() } }
}

#[component]
fn ChoicePicker(component: A2UIComponent, ctx: A2UIRenderContext) -> Element {
    let multiple = prop_text(&component, "selection") != Some("single");
    let single = ctx.bound(&component).and_then(Value::as_str).map(str::to_owned);
    let chosen: IndexSet<String> = if multiple {
        ctx.bound(&component).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
    } else {
        single.iter().cloned().collect()
    };
    let label = text_of(&ctx, component.prop("label"));
    let options = options_of(&component);
    let list_label = if label.is_empty() { t!("Choose") } else { label.clone() };
    let locked = ctx.locked;

    let pick = {
        let (component, ctx, options, chosen) = (component.clone(), ctx.clone(), options.clone(), chosen.clone());
        use_callback(move |value: String| {
            if !multiple {
                ctx.bind(&component, Value::from(value));
                return;
            }
            let mut next = chosen.clone();
            if !next.shift_remove(&value) {
                next.insert(value);
            }
            ctx.bind(&component, Value::from(ordered(&options, &next)));
        })
    };

    if options.iter().any(|option| option.icon.is_some()) {
        return rsx! {
            VStack { gap: 2, role: "group", "aria-label": (!label.is_empty()).then(|| label.clone()),
                if !label.is_empty() {
                    Text { r#type: TextType::Label, color: TextColor::Secondary, "{label}" }
                }
                Grid { columns: GridColumns::min_width(168.0), gap: 2,
                    for (key, option) in with_keys(options, |option| option.value.clone()) {
                        ChoiceTile { key: "{key}", is_selected: chosen.contains(&option.value), is_disabled: locked, option, on_pick: pick }
                    }
                }
            }
        };
    }
    if multiple {
        let value = ordered(&options, &chosen);
        let order = options.clone();
        return rsx! {
            CheckboxList {
                label: list_label,
                is_label_hidden: label.is_empty(),
                density: FormDensity::Compact,
                is_disabled: locked,
                value,
                on_change: move |values: Vec<String>| ctx.bind(&component, Value::from(ordered(&order, &values.into_iter().collect()))),
                for (key, option) in with_keys(options, |option| option.value.clone()) {
                    CheckboxListItem { key: "{key}", value: option.value.clone(), label: option.label.clone(), description: option.description() }
                }
            }
        };
    }
    rsx! {
        RadioList {
            label: list_label,
            is_label_hidden: label.is_empty(),
            is_disabled: locked,
            value: single.unwrap_or_default(),
            on_change: move |value: String| ctx.bind(&component, Value::from(value)),
            for (key, option) in with_keys(options, |option| option.value.clone()) {
                RadioListItem { key: "{key}", value: option.value.clone(), label: option.label.clone(), description: option.description() }
            }
        }
    }
}

#[component]
fn ChoiceTile(option: Choice, is_selected: bool, is_disabled: bool, on_pick: Callback<String>) -> Element {
    let value = option.value;
    rsx! {
        SelectableCard { label: option.label.clone(), is_selected, is_disabled, padding: 3, on_change: move |_| on_pick.call(value.clone()),
            VStack { gap: 2,
                span { class: "a2ui-tile-icon", "data-on": is_selected.then_some("true"),
                    if let Some(icon) = option.icon {
                        {drawn(icon, "")}
                    }
                }
                VStack { gap: 0.5,
                    Text { r#type: TextType::Label, class: "a2ui-keep", "{option.label}" }
                    if let Some(description) = option.description {
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "a2ui-keep", "{description}" }
                    }
                }
            }
        }
    }
}

fn text_field(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    let value = ctx.bound(component).and_then(Value::as_str).unwrap_or_default().to_owned();
    let label = text_of(ctx, component.prop("label"));
    let is_label_hidden = label.is_empty();
    let label = if is_label_hidden { t!("Input") } else { label };
    let placeholder = prop_text(component, "placeholder").map(str::to_owned);
    let is_disabled = ctx.locked;
    let multiline = component.prop("multiline") == Some(&Value::Bool(true));
    let (component, ctx) = (component.clone(), ctx.clone());
    let on_change = move |next: String| ctx.bind(&component, Value::from(next));
    if multiline {
        rsx! { ui::TextArea { label, is_label_hidden, value, is_disabled, width: "100%", placeholder, on_change, rows: 3 } }
    } else {
        rsx! { TextInput { label, is_label_hidden, value, is_disabled, width: "100%", placeholder, on_change } }
    }
}

fn column(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { VStack { class: "a2ui-column", gap: gap_of(component), {ctx.children(component)} } }
}

fn row(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { HStack { class: "a2ui-row", gap: gap_of(component), v_align: CrossAlign::Center, wrap: StackWrap::Wrap, {ctx.children(component)} } }
}

fn card(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    let title = text_of(ctx, component.prop("title"));
    rsx! {
        Card { class: "a2ui-card", variant: CardVariant::Muted, padding: 4,
            VStack { gap: 3,
                if !title.is_empty() {
                    Heading { level: 4, "{title}" }
                }
                {ctx.children(component)}
            }
        }
    }
}

fn divider(_: &A2UIComponent, _: &A2UIRenderContext) -> Element {
    rsx! { Divider {} }
}

fn text(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    let text = text_of(ctx, component.prop("text"));
    match prop_text(component, "variant") {
        Some("heading") => rsx! { Heading { level: 3, class: "a2ui-keep", "{text}" } },
        Some("caption") => rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, r#as: "div", "{text}" } },
        _ => rsx! { div { class: "a2ui-text", Markdown { source: text } } },
    }
}

fn icon(component: &A2UIComponent, _: &A2UIRenderContext) -> Element {
    drawn(prop_text(component, "name").and_then(icon_named).unwrap_or(IconGlyph(icons::Info)), "a2ui-icon")
}

fn button(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    let label = text_of(ctx, component.prop("label"));
    let label = if label.is_empty() { t!("Next") } else { label };
    rsx! { ActionButton { component: component.clone(), ctx: ctx.clone(), label } }
}

fn check_box(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    let label = text_of(ctx, component.prop("label"));
    let label = if label.is_empty() { t!("Choose") } else { label };
    let value = ctx.bound(component) == Some(&Value::Bool(true));
    let is_disabled = ctx.locked;
    let (component, ctx) = (component.clone(), ctx.clone());
    rsx! { CheckboxInput { label, value, is_disabled, on_change: move |next: bool| ctx.bind(&component, Value::from(next)) } }
}

pub static BASIC_RENDERERS: LazyLock<A2UIRegistry> = LazyLock::new(|| {
    let renderers: [(&'static str, A2UIRenderer); 10] = [
        ("Column", column),
        ("Row", row),
        ("Card", card),
        ("Divider", divider),
        ("Text", text),
        ("Icon", icon),
        ("Button", button),
        ("ChoicePicker", choice_picker),
        ("TextField", text_field),
        ("CheckBox", check_box),
    ];
    renderers.into_iter().collect()
});
