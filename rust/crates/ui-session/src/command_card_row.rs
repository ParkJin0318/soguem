use shared_session::{CardAction, CardHeatmap, CardMeter, CardRow, CardSection, CommandCard};
use ui_base::prelude::*;
use ui_kit::icons::{Check, Copy};
use ui_kit::ui::{Card, ChatMessage, ChatMessageBubble, ChatMessageSender};
use ui_kit::{Button, CopyButton, ProgressBar, Role, Size, Spinner};

use crate::composer_panels::ContextBreakdown;
use crate::composer_picker::copy_text;
use crate::wrap_up_row::use_turn_box;

fn meter_role(fraction: f64) -> Option<Role> {
    if fraction >= 0.9 {
        Some(Role::Red)
    } else if fraction >= 0.75 {
        Some(Role::Yellow)
    } else {
        None
    }
}

#[component]
pub fn CommandText(name: String, #[props(default)] rest: String) -> Element {
    rsx! {
        span {
            span { class: "ss-cmdchip", "data-lead": (!rest.is_empty()).then_some(""), "{name}" }
            "{rest}"
        }
    }
}

#[component]
pub fn CommandCardRow(card: CommandCard) -> Element {
    let compose = use_turn_box().and_then(|actions| actions.compose);
    let loading = card.loading == Some(true);
    let empty = !loading && card.sections.is_empty() && card.context.is_none() && card.heatmap.is_none();
    let nothing = card.empty.clone().unwrap_or_else(|| t!("Nothing to show."));
    let actions = card.actions.clone().unwrap_or_default();
    rsx! {
        div { class: "ss-cmdrow",
            ChatMessage { sender: ChatMessageSender::User,
                ChatMessageBubble { class: "ss-bubble selectable", CommandText { name: card.command.clone() } }
            }
            Card { class: "ss-cmdcard", padding: 4, "aria-label": card.title.clone(),
                div { class: "ss-cmdcard-title",
                    span { class: "ss-cmdcard-name", "{card.title}" }
                    if let Some(summary) = &card.summary {
                        span { class: "ss-cmdcard-summary ss-digits", "{summary}" }
                    }
                }
                if loading {
                    div { class: "ss-cmdcard-line", role: "status",
                        Spinner { size: 12.0 }
                        span { {t!("Loading…")} }
                    }
                }
                if empty {
                    div { class: "ss-cmdcard-line", "{nothing}" }
                }
                if let Some(usage) = card.context.clone() {
                    div { class: "ss-context ss-cmdcard-context", ContextBreakdown { usage } }
                }
                if let Some(heatmap) = &card.heatmap {
                    {heatmap_figure(heatmap)}
                }
                for section in card.sections.iter() {
                    {card_section(section)}
                }
                if !actions.is_empty() {
                    div { class: "ss-cmdcard-actions",
                        for (index, action) in actions.into_iter().enumerate() {
                            CardActionButton { key: "{index}", action, compose }
                        }
                    }
                }
            }
        }
    }
}

fn card_section(section: &CardSection) -> Element {
    let rows = section.rows.as_deref().unwrap_or_default();
    rsx! {
        section { class: "ss-cmdcard-section", "aria-label": section.heading.clone(),
            if let Some(heading) = &section.heading {
                h4 { class: "ss-cmdcard-heading", "{heading}" }
            }
            for meter in section.meters.iter().flatten() {
                {card_meter(meter)}
            }
            if !rows.is_empty() {
                dl { class: "ss-cmdcard-rows",
                    for row in rows {
                        {card_row(row)}
                    }
                }
            }
            if let Some(note) = &section.note {
                p { class: "ss-cmdcard-note", "{note}" }
            }
        }
    }
}

fn card_meter(meter: &CardMeter) -> Element {
    let fraction = meter.fraction.0;
    rsx! {
        div { class: "ss-cmdcard-meter",
            div { class: "ss-cmdcard-meter-head",
                span { "{meter.label}" }
                span { class: "ss-digits ss-cmdcard-meter-value", "{meter.value}" }
            }
            ProgressBar { value: fraction, height: 6.0, label: "{meter.label} {meter.value}", role: meter_role(fraction) }
            if let Some(detail) = &meter.detail {
                div { class: "ss-cmdcard-meter-detail ss-digits", "{detail}" }
            }
        }
    }
}

fn card_row(row: &CardRow) -> Element {
    rsx! {
        div { class: "ss-cmdcard-row",
            dt { "{row.label}" }
            dd { class: "ss-digits selectable",
                span { class: "ss-cmdcard-value", "{row.value}" }
                if row.copy == Some(true) {
                    CopyButton { text: row.value.clone() }
                }
            }
        }
    }
}

fn heatmap_figure(heatmap: &CardHeatmap) -> Element {
    rsx! {
        figure { class: "ss-heatmap",
            div { class: "ss-heatmap-grid", role: "img", "aria-label": heatmap.summary.clone(),
                for _ in 0..heatmap.first_weekday {
                    span { class: "ss-heatmap-pad" }
                }
                for day in heatmap.days.iter() {
                    span { class: "ss-heatmap-day", "data-level": "{day.level}", title: day.label.clone() }
                }
            }
            figcaption { class: "ss-cmdcard-note", "{heatmap.summary}" }
        }
    }
}

#[component]
fn CardActionButton(action: CardAction, compose: Option<Callback<String>>) -> Element {
    let mut copied = use_signal(|| false);
    match action {
        CardAction::Copy { label, text } => rsx! {
            Button {
                size: Size::Sm,
                on_click: move |_| {
                    let written = copy_text(&text);
                    spawn(async move {
                        if written.await.is_ok() {
                            copied.set(true);
                            after(1200, move || copied.set(false));
                        }
                    });
                },
                if copied() {
                    Check { size: 13.0 }
                    {t!("Copied")}
                } else {
                    Copy { size: 13.0 }
                    "{label}"
                }
            }
        },
        CardAction::Command { label, command } => {
            let Some(compose) = compose else { return rsx! {} };
            rsx! {
                Button {
                    size: Size::Sm, title: t!("Puts {command} in the input", command = command.as_str()), on_click: move |_| compose.call(format!("{command} ")),
                    "{label}"
                }
            }
        }
    }
}
