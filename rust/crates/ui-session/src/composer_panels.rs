use std::f64::consts::PI;
use std::rc::Rc;

use jskit::time::now_ms;
use shared_protocol::{IDArgs, SessionCardArgs, intents};
use shared_session::{
    CardSection, ContextUsage, ContextUsageCategory, ContextUsageKind, LiveSessionStatus, SessionCardName, bar_segments, category_label, category_role,
    category_share, context_window_label, cost_label, listed_categories, rate_limit_warning, tokens_label, usage_fraction,
};
use ui_base::prelude::*;
use ui_kit::icons::Check;
use ui_kit::ui::{
    Alignment, Divider, Item, ItemAlign, ItemDensity, Placement, Popover, PopoverTriggerRenderProps, SpacingStep, Text, TextColor, TextType, TextWeight,
};
use ui_kit::{Button, ButtonVariant, ProgressBar, Role, Size, Spinner};
use wasm_bindgen::JsCast;

use crate::local::percent_label;
use crate::use_session::use_session_intent;

#[derive(Clone)]
pub struct RowAction(Rc<dyn Fn()>);

impl RowAction {
    pub fn new(action: impl Fn() + 'static) -> Self {
        RowAction(Rc::new(action))
    }

    pub fn run(&self) {
        (self.0)();
    }
}

impl PartialEq for RowAction {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
pub struct PickerRow {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub trailing: Option<String>,
    pub enabled: bool,
    pub action: RowAction,
}

/// `rows: None` while they load.
#[derive(Clone, Default, PartialEq)]
pub struct PickerContent {
    pub title: String,
    pub note: Option<String>,
    pub rows: Option<Vec<PickerRow>>,
    pub empty: String,
}

#[component]
pub fn SlidePanel(#[props(default)] class: String, children: Element) -> Element {
    rsx! { div { class: "ss-panel {class}", {children} } }
}

pub(crate) fn show_index(list: ElementRef, index: i64) {
    let Some(row) = list.get().and_then(|list| list.query_html(&format!("[data-index=\"{index}\"]"))) else { return };
    let options = web_sys::ScrollIntoViewOptions::new();
    options.set_block(web_sys::ScrollLogicalPosition::Nearest);
    row.scroll_into_view_with_scroll_into_view_options(&options);
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

fn supporting(text: String) -> Element {
    rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{text}" } }
}

#[component]
pub fn PickerPanel(content: PickerContent, selection: i64, on_hover: EventHandler<i64>) -> Element {
    let list = use_element();
    use_layout(selection, move || show_index(list, selection));
    rsx! {
        SlidePanel {
            div { class: "ss-panel-head",
                Text { r#type: TextType::Label, weight: TextWeight::Semibold, max_lines: 1, "{content.title}" }
                span { class: "spacer" }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ss-panel-keys", {t!("↑↓ choose · ⏎ select · esc close")} }
            }
            if let Some(note) = &content.note {
                div { class: "ss-panel-note", "{note}" }
            }
            match content.rows {
                None => rsx! { div { class: "ss-panel-line", Spinner { size: 12.0 } span { {t!("Loading.")} } } },
                Some(rows) if rows.is_empty() => rsx! { div { class: "ss-panel-line", "{content.empty}" } },
                Some(rows) => rsx! {
                    div { onmounted: list.mount(), class: "ss-panel-list", role: "listbox",
                        for (index, row) in (0i64..).zip(rows) {
                            PickerItem { key: "{row.id}", row, index, highlighted: index == selection, on_hover }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn PickerItem(row: PickerRow, index: i64, highlighted: bool, on_hover: EventHandler<i64>) -> Element {
    let PickerRow { title, detail, trailing, enabled, action, .. } = row;
    let highlighted = highlighted && enabled;
    let description = filled(detail).map(|detail| rsx! { "{detail}" });
    rsx! {
        Item {
            role: "option", "aria-selected": highlighted.to_string(), density: ItemDensity::Compact, "data-index": index.to_string(),
            is_disabled: !enabled, is_highlighted: highlighted, label_lines: 1, description_lines: 1,
            on_mouse_down: move |event: MouseEvent| event.prevent_default(),
            on_mouse_enter: move |_| on_hover.call(index),
            on_click: move |_| action.run(),
            label: rsx! { "{title}" }, description, end_content: filled(trailing).map(supporting),
        }
    }
}

#[component]
pub fn ContextRing(#[props(into)] fraction: f64) -> Element {
    let radius = 4.75;
    let length = 2.0 * PI * radius;
    let shown = fraction.clamp(0.02, 1.0);
    rsx! {
        svg { width: "12", height: "12", view_box: "0 0 12 12", class: "ss-ring", "data-high": (fraction > 0.8).to_string(),
            circle { cx: "6", cy: "6", r: "{radius}", class: "ss-ring-track" }
            circle {
                cx: "6", cy: "6", r: "{radius}", class: "ss-ring-fill",
                stroke_dasharray: "{length}", stroke_dashoffset: "{length * (1.0 - shown)}", transform: "rotate(-90 6 6)",
            }
        }
    }
}

#[derive(Clone, PartialEq)]
enum PlanLimits {
    Asking,
    Unknown,
    Known(CardSection),
}

#[component]
pub fn ContextPopover(session_id: String, status: LiveSessionStatus, on_close: EventHandler<()>) -> Element {
    let intent = use_session_intent();
    let mut plan = use_signal(|| PlanLimits::Asking);
    use_layout((intent, session_id.clone()), {
        let id = session_id.clone();
        move || {
            let asked = intent.call::<intents::SessionPlanMeters>(IDArgs { id });
            let task = spawn(async move {
                let section = asked.await.ok().flatten();
                plan.set(section.map_or(PlanLimits::Unknown, PlanLimits::Known));
            });
            move || task.cancel()
        }
    });
    let plan = plan();
    let detail = move |_: MouseEvent| {
        on_close.call(());
        intent.send::<intents::SessionCard>(SessionCardArgs { id: session_id.clone(), card: SessionCardName::Usage });
    };
    let usage = status.context_usage.as_ref();
    let cost = cost_label(&status);
    let limit = rate_limit_warning(&status, now_ms()).filter(|_| !matches!(plan, PlanLimits::Known(_)));
    rsx! {
        div { class: "ss-context",
            div { class: "hstack",
                Text { r#type: TextType::Label, weight: TextWeight::Semibold, {t!("Context window")} }
                span { class: "spacer" }
                if let Some(usage) = usage {
                    span { class: "ss-digits muted",
                        {tokens_label(usage.total_tokens as f64)} " / " {context_window_label(&status)} " · " {percent_label(usage_fraction(usage))}
                    }
                }
            }
            if let Some(usage) = usage {
                ContextBreakdown { usage: usage.clone() }
            } else {
                div { class: "hstack muted", Spinner { size: 12.0 } span { {t!("Fetching usage.")} } }
            }
            match plan {
                PlanLimits::Asking => rsx! {
                    div { class: "ss-rule" }
                    div { class: "hstack muted", role: "status", Spinner { size: 12.0 } span { {t!("Fetching plan limits.")} } }
                },
                PlanLimits::Known(plan) => rsx! {
                    div { class: "ss-rule" }
                    Text { r#as: "div", r#type: TextType::Label, weight: TextWeight::Semibold, {plan.heading.unwrap_or_else(|| t!("Plan limits"))} }
                    for (key, meter) in with_keys(plan.meters.into_iter().flatten(), |meter| meter.label.clone()) {
                        div { key: "{key}", class: "ss-plan-meter",
                            div { class: "hstack ss-context-row",
                                span { "{meter.label}" }
                                span { class: "spacer" }
                                span { class: "ss-digits", "{meter.value}" }
                            }
                            ProgressBar { value: meter.fraction.0, height: 4.0, label: format!("{} {}", meter.label, meter.value), role: plan_role(meter.fraction.0) }
                            {meter.detail.map(supporting_block)}
                        }
                    }
                    {plan.note.map(supporting_block)}
                },
                PlanLimits::Unknown => rsx! {},
            }
            if cost.is_some() || limit.is_some() {
                div { class: "ss-rule" }
                if let Some(cost) = cost {
                    div { class: "hstack ss-context-row",
                        span { {t!("Session cost")} }
                        span { class: "spacer" }
                        span { class: "ss-digits", "{cost}" }
                    }
                }
                {limit.map(|limit| supporting_block(limit.text))}
            }
            div { class: "ss-context-more",
                Button { variant: ButtonVariant::Ghost, size: Size::Sm, on_click: detail, {t!("Show details")} }
            }
        }
    }
}

fn supporting_block(text: String) -> Element {
    rsx! { Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, "{text}" } }
}

#[component]
pub fn ContextBreakdown(usage: ContextUsage) -> Element {
    let listed: Vec<ContextUsageCategory> = listed_categories(&usage).into_iter().cloned().collect();
    if listed.is_empty() {
        let fraction = usage_fraction(&usage);
        return rsx! { ProgressBar { value: fraction, label: t!("Context window"), role: meter_role(fraction) } };
    }
    let threshold = usage.auto_compact_threshold.filter(|_| usage.is_auto_compact_enabled);
    rsx! {
        div { class: "ss-context-bar",
            for (key, category) in with_keys(bar_segments(&usage), |category| category.name.clone()) {
                span {
                    key: "{key}", class: "ss-swatch-fill", "data-role": category_role(category).as_str(),
                    style: "width:max(2px, {category_share(&usage, category) * 100.0}%)",
                }
            }
        }
        div { class: "ss-context-rows",
            for (key, category) in with_keys(listed, |category| category.name.clone()) {
                ContextRow { key: "{key}", share: category_share(&usage, &category), category }
            }
        }
        if let Some(threshold) = threshold {
            div { class: "ss-rule" }
            {supporting_block(t!("Compacts automatically at {autoCompactThreshold} tokens.", autoCompactThreshold = tokens_label(threshold as f64)))}
        }
    }
}

fn plan_role(fraction: f64) -> Option<Role> {
    level_role(fraction, 0.75, 0.9)
}

fn meter_role(fraction: f64) -> Option<Role> {
    level_role(fraction, 0.8, 0.95)
}

fn level_role(fraction: f64, yellow: f64, red: f64) -> Option<Role> {
    if fraction >= red { Some(Role::Red) } else { (fraction >= yellow).then_some(Role::Yellow) }
}

#[component]
fn ContextRow(category: ContextUsageCategory, share: f64) -> Element {
    let deferred = category.kind == ContextUsageKind::Deferred;
    let muted = deferred || category.kind == ContextUsageKind::Free;
    rsx! {
        div { class: "hstack ss-context-row", "data-muted": muted.to_string(),
            span { class: "ss-swatch", "data-role": category_role(&category).as_str(), "data-hollow": deferred.to_string() }
            span { {category_label(&category)} }
            if deferred {
                {supporting(t!("Loads on use"))}
            }
            span { class: "spacer" }
            span { {tokens_label(category.tokens as f64)} }
            span { class: "ss-context-share", {percent_label(share)} }
        }
    }
}

jskit::string_enum! {
    pub enum BarAlign { Left = "left", Right = "right" }
}

#[component]
pub fn BarPopover(
    open: bool,
    on_toggle: EventHandler<()>,
    on_close: EventHandler<()>,
    align: BarAlign,
    label: String,
    trigger: Element,
    class: Option<String>,
    shake: Option<&'static str>,
    optional: Option<i64>,
    children: Element,
) -> Element {
    let mut pressed_open = use_hook(|| CopyValue::new(None::<bool>));
    use_listener_when(open, Target::Document, "keydown", ListenerOptions { capture: true, passive: None }, move |event| {
        let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if key.key() == "Escape" {
            event.stop_propagation();
            on_close.call(());
        }
    });
    let render_trigger = use_callback(move |props: PopoverTriggerRenderProps| {
        rsx! {
            span {
                onmounted: props.reference, class: "ss-bar-anchor", "data-shake": shake, "data-optional": optional.map(|step| step.to_string()),
                onpointerdown: move |_| pressed_open.set(Some(open)),
                onclick: move |_| {
                    let was_open = pressed_open.replace(None).unwrap_or(open);
                    if was_open == open || !was_open {
                        on_toggle.call(());
                    }
                },
                {trigger.clone()}
            }
        }
    });
    rsx! {
        Popover {
            is_open: open,
            on_open_change: move |next: bool| {
                if !next && open {
                    on_close.call(());
                }
            },
            placement: Placement::Above, alignment: if align == BarAlign::Left { Alignment::Start } else { Alignment::End },
            label, padding: SpacingStep::S1, width: "max-content", has_auto_focus: false, class, content: children, render_trigger,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct BarMenuItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub checked: bool,
    pub icon: Option<Element>,
    pub on_select: RowAction,
}

#[derive(Clone, PartialEq)]
pub struct BarMenuGroup {
    pub header: String,
    pub items: Vec<BarMenuItem>,
}

#[derive(Clone, Default, PartialEq)]
pub struct BarMenuContent {
    pub header: Option<String>,
    pub note: Option<String>,
    pub items: Vec<BarMenuItem>,
    pub groups: Vec<BarMenuGroup>,
}

#[component]
pub fn BarMenuHeader(children: Element) -> Element {
    rsx! { Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, weight: TextWeight::Medium, class: "ss-bar-menu-head", {children} } }
}

#[component]
pub fn BarMenuNote(children: Element) -> Element {
    rsx! { Text { r#as: "div", r#type: TextType::Body, color: TextColor::Secondary, class: "ss-bar-menu-note", {children} } }
}

#[component]
pub fn BarMenuRow(item: BarMenuItem, on_done: EventHandler<()>) -> Element {
    let BarMenuItem { title, subtitle, checked, icon, on_select, .. } = item;
    let mark = if checked { Some(rsx! { Check { size: 14 } }) } else { icon };
    rsx! {
        Item {
            role: "menuitemradio", "aria-checked": checked.to_string(), density: ItemDensity::Compact, align: ItemAlign::FirstLine,
            on_click: move |_| {
                on_done.call(());
                on_select.run();
            },
            start_content: rsx! { span { class: "ss-bar-menu-check", {mark} } },
            label: rsx! { "{title}" }, description: filled(subtitle).map(|text| rsx! { "{text}" }),
        }
    }
}

#[component]
pub fn BarMenu(content: BarMenuContent, on_close: EventHandler<()>) -> Element {
    let BarMenuContent { header, note, items, groups } = content;
    let has_items = !items.is_empty();
    rsx! {
        div { class: "ss-bar-menu", role: "menu",
            if let Some(header) = header {
                BarMenuHeader { "{header}" }
            }
            if let Some(note) = note {
                BarMenuNote { "{note}" }
            }
            for item in items {
                BarMenuRow { key: "{item.id}", item, on_done: on_close }
            }
            for (index, group) in groups.into_iter().enumerate() {
                div { key: "{group.header}", role: "group", "aria-label": "{group.header}", class: "ss-bar-menu-group",
                    if index > 0 || has_items {
                        Divider {}
                    }
                    BarMenuHeader { "{group.header}" }
                    for item in group.items {
                        BarMenuRow { key: "{item.id}", item, on_done: on_close }
                    }
                }
            }
        }
    }
}
