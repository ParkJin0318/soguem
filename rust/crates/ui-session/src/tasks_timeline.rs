use jskit::num;
use shared_session::{BackgroundTaskList, TimelineBar, background_timeline};
use ui_base::prelude::*;
use ui_kit::ui::{Text, TextColor, TextType};

fn percent(share: f64) -> String {
    num::to_string(share * 100.0)
}

#[component]
pub fn TasksTimeline(list: BackgroundTaskList, active: bool, on_open_agent: EventHandler<String>, on_select_task: EventHandler<String>) -> Element {
    let now = use_now_while(active && !list.running.is_empty(), 1_000)();
    let Some(timeline) = background_timeline(&list, now, None) else {
        return rsx! {
            div { class: "ss-tl-empty",
                Text { r#type: TextType::Body, color: TextColor::Secondary, {t!("No tasks have timing information.")} }
            }
        };
    };
    let activate = use_callback(move |bar: TimelineBar| match bar.tool_use_id.filter(|_| bar.opens_transcript) {
        Some(tool_use_id) => on_open_agent.call(tool_use_id),
        None => on_select_task.call(bar.id),
    });
    rsx! {
        div { class: "ss-tl",
            div { class: "ss-tl-head",
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{timeline.summary}" }
                span { class: "spacer" }
                div { class: "ss-tl-legend",
                    for entry in &timeline.legend {
                        span { key: "{entry.state}", class: "ss-tl-legend-item", "data-state": entry.state.as_str(),
                            span { class: "ss-tl-dot" }
                            Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{entry.label}" }
                        }
                    }
                }
            }
            div { class: "ss-tl-axis", aria_hidden: "true",
                for tick in &timeline.ticks {
                    span { key: "{tick.at}:{tick.label}", class: "ss-tl-tick", style: "left: {percent(tick.at)}%;", "{tick.label}" }
                }
                for gap in &timeline.gaps {
                    span { key: "gap:{gap.at}", class: "ss-tl-gap", style: "left: {percent(gap.at)}%;", "⋯ {gap.label}" }
                }
            }
            div { class: "ss-tl-rows", role: "list",
                if let Some(now) = timeline.now {
                    div { class: "ss-tl-now", style: "left: {percent(now)}%;", aria_hidden: "true" }
                }
                for bar in timeline.bars {
                    TimelineRow { key: "{bar.id}", bar, on_activate: activate }
                }
            }
            if timeline.hidden > 0 {
                Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "ss-tl-hidden",
                    {t!("Left {hidden, plural, one {# task} other {# tasks}} without timestamps out of the timeline.", hidden = timeline.hidden)}
                }
            }
        }
    }
}

#[component]
fn TimelineRow(bar: TimelineBar, on_activate: EventHandler<TimelineBar>) -> Element {
    let width = ((bar.to - bar.from) * 100.0).max(1.2).min(100.0 - bar.from * 100.0);
    let place = format!("left: {}%; width: {}%;", percent(bar.from), num::to_string(width));
    let activated = bar.clone();
    rsx! {
        button {
            r#type: "button", role: "listitem", class: "ss-tl-row", title: bar.hint, style: "padding-left: {bar.depth * 14 + 4}px;",
            onclick: move |_| on_activate.call(activated.clone()),
            div { class: "ss-tl-meta",
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "ss-tl-badge", "{bar.badge}" }
                span { class: "ss-tl-title truncate", "{bar.title}" }
                span { class: "spacer" }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{bar.duration}" }
            }
            div { class: "ss-tl-track",
                span { class: "ss-tl-bar", "data-state": bar.state.as_str(), style: place }
            }
        }
    }
}
