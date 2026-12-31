use std::rc::Rc;

use shared_protocol::{SessionHead, SessionStopBackgroundArgs, SessionSubagentTranscriptArgs, intents};
use shared_session::{BackgroundWorkRow, BackgroundWorkState, LiveSessionPhase, subagent_view};
use ui_base::prelude::*;
use ui_kit::icons::{ArrowLeft, ChevronRight, CircleCheck, CircleStop, CircleX, Layers, Square, X};
use ui_kit::ui::{ControlSize, SegmentedControl, SegmentedControlItem, Text, TextColor, TextType, TextWeight, use_swap};
use ui_kit::{Chip, Empty, IconButton, Size, Spinner};

use crate::background_output::BackgroundOutput;
use crate::items_store::Items;
use crate::panels::{PanelRow, PanelToggleButton};
use crate::tasks_panel_state::{TasksPanelView, tasks_panel, use_tasks_panel};
use crate::tasks_timeline::TasksTimeline;
use crate::transcript::Transcript;
use crate::use_session::use_session_intent;

const REFRESH_MS: u32 = 2000;

fn state_label(state: BackgroundWorkState) -> String {
    match state {
        BackgroundWorkState::Running => t!("Running"),
        BackgroundWorkState::Done => t!("Done"),
        BackgroundWorkState::Stopped => t!("Stopped"),
        BackgroundWorkState::Failed => t!("Failed"),
    }
}

#[component]
pub fn TasksToggle(session_id: String, head: Option<Rc<SessionHead>>) -> Element {
    let panel = use_tasks_panel(&session_id);
    let list = head.as_ref().and_then(|head| head.background_tasks.as_ref());
    if list.is_none() && !panel.open {
        return VNode::empty();
    }
    let running = list.map_or(0, |list| list.running.len());
    let total = running + list.map_or(0, |list| list.finished.len());
    let (icon, shown) = if running > 0 { (rsx! { Spinner { size: 14 } }, running) } else { (rsx! { Layers { size: 16 } }, total) };
    rsx! {
        PanelToggleButton {
            label: t!("Background tasks"), pressed: panel.open, icon,
            on_toggle: move |()| tasks_panel(&session_id).toggle(),
            extra: (total > 0).then(|| rsx! {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{shown}" }
            }),
        }
    }
}

#[component]
pub fn TasksPanel(session_id: String, head: Rc<SessionHead>, items: Items, active: bool) -> Element {
    let panel = use_tasks_panel(&session_id);
    let intent = use_session_intent();
    let swap = use_swap(panel.view);
    let state = tasks_panel(&session_id);
    let id = session_id.clone();
    let close = use_callback(move |()| tasks_panel(&id).close());
    let id = session_id.clone();
    let open_agent = use_callback(move |tool_use_id: String| tasks_panel(&id).open_agent(&tool_use_id));
    let id = session_id.clone();
    let select_task = use_callback(move |task_id: String| tasks_panel(&id).show_task(&task_id));
    let id = session_id.clone();
    let toggle_output = use_callback(move |task_id: String| tasks_panel(&id).toggle_output(&task_id));
    let id = session_id.clone();
    let stop = use_callback(move |task_id: String| intent.send::<intents::SessionStopBackground>(SessionStopBackgroundArgs { id: id.clone(), task_id }));

    if let Some(tool_use_id) = panel.agent_stack.last().cloned() {
        return rsx! {
            SubagentDrilldown { session_id, head, items, tool_use_id, active, on_back: move |()| state.pop_agent(), on_close: close }
        };
    }
    rsx! {
        aside { class: "ss-review ss-task-panel", aria_label: t!("Background tasks"),
            div { class: "ss-review-head",
                Text { r#type: TextType::Label, weight: TextWeight::Semibold, {t!("Tasks")} }
                span { class: "spacer" }
                SegmentedControl {
                    label: t!("View"), size: ControlSize::Sm, value: panel.view.as_str(),
                    on_change: move |view: String| state.set_view(TasksPanelView::parse(&view).unwrap_or(TasksPanelView::List)),
                    SegmentedControlItem { value: "list", label: t!("List") }
                    SegmentedControlItem { value: "timeline", label: t!("Timeline") }
                }
                IconButton { size: Size::Sm, label: t!("Close panel"), on_click: move |_| close.call(()), X { size: 16 } }
            }
            div { class: classes!("scroll ss-task-body", swap),
                match head.background_tasks.clone() {
                    None => rsx! {
                        Empty { title: t!("No background tasks."), hint: t!("Subagents and background commands show up here when they run.") }
                    },
                    Some(list) if panel.view == TasksPanelView::Timeline => rsx! {
                        TasksTimeline { list, active, on_open_agent: open_agent, on_select_task: select_task }
                    },
                    Some(list) => rsx! {
                        div { class: "ss-task-sections",
                            if !list.running.is_empty() {
                                TaskSection {
                                    title: t!("Running ({runningCount})", runningCount = list.running.len()), rows: list.running, session_id: session_id.clone(),
                                    expanded_task_id: panel.output_task_id.clone(), on_open_agent: open_agent, on_toggle_output: toggle_output, on_stop: stop,
                                }
                            }
                            if !list.finished.is_empty() {
                                TaskSection {
                                    title: t!("Finished ({finishedCount})", finishedCount = list.finished.len()), rows: list.finished, session_id,
                                    expanded_task_id: panel.output_task_id, on_open_agent: open_agent, on_toggle_output: toggle_output, on_stop: |_| (),
                                }
                            }
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn TaskSection(
    title: String,
    rows: Vec<BackgroundWorkRow>,
    session_id: String,
    expanded_task_id: Option<String>,
    on_open_agent: EventHandler<String>,
    on_toggle_output: EventHandler<String>,
    on_stop: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "ss-task-section",
            Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "ss-task-section-head", "{title}" }
            for row in rows {
                TaskRow {
                    key: "{row.id}", session_id: session_id.clone(), expanded: expanded_task_id.as_ref() == Some(&row.id), row,
                    on_open_agent, on_toggle_output, on_stop,
                }
            }
        }
    }
}

#[component]
fn TaskRow(
    row: BackgroundWorkRow,
    session_id: String,
    expanded: bool,
    on_open_agent: EventHandler<String>,
    on_toggle_output: EventHandler<String>,
    on_stop: EventHandler<String>,
) -> Element {
    let BackgroundWorkRow { id, tool_use_id, badge, title, detail, state, opens_transcript, can_stop, .. } = row;
    let icon = match state {
        BackgroundWorkState::Running => rsx! { Spinner { size: 12 } },
        BackgroundWorkState::Done => rsx! { CircleCheck { size: 14, class: "ss-added" } },
        BackgroundWorkState::Failed => rsx! { CircleX { size: 14, class: "ss-removed" } },
        BackgroundWorkState::Stopped => rsx! { CircleStop { size: 14 } },
    };
    let (toggled, stopped) = (id.clone(), id.clone());
    rsx! {
        div { class: "ss-task-item",
            PanelRow {
                label: rsx! { "{title}" },
                description: detail.map(|detail| rsx! { "{detail}" }),
                start_content: icon,
                on_activate: move |()| match tool_use_id.clone().filter(|_| opens_transcript) {
                    Some(tool_use_id) => on_open_agent.call(tool_use_id),
                    None => on_toggle_output.call(toggled.clone()),
                },
                end_content: rsx! {
                    span { class: "ss-task-end",
                        Chip { "{badge}" }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, {state_label(state)} }
                        if can_stop {
                            IconButton {
                                size: Size::Xs, label: t!("Stop {title}", title = title),
                                on_click: move |event: MouseEvent| {
                                    event.halt();
                                    on_stop.call(stopped.clone());
                                },
                                Square { size: 11 }
                            }
                        }
                        if opens_transcript {
                            ChevronRight { size: 14 }
                        }
                    }
                },
            }
            if expanded && !opens_transcript {
                BackgroundOutput { session_id, task_id: id }
            }
        }
    }
}

#[component]
fn SubagentDrilldown(
    session_id: String,
    head: Rc<SessionHead>,
    items: Items,
    tool_use_id: String,
    active: bool,
    on_back: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    let intent = use_session_intent();
    let mut fetched = use_signal(|| None::<(String, Items)>);

    let running = head.background_tasks.as_ref().is_some_and(|list| list.running.iter().any(|row| row.tool_use_id.as_ref() == Some(&tool_use_id)));
    let owner = format!("subagent:{session_id}:{tool_use_id}");
    let known = fetched.read().as_ref().filter(|(of, _)| *of == owner).map(|(_, items)| items.clone());
    let view = subagent_view(&items, &tool_use_id, running, known.as_ref().map(|items| items.as_slice()));
    let is_remote = view.is_some() && !items.iter().any(|item| item.parent_tool_use_id.as_ref() == Some(&tool_use_id));
    let loading = is_remote && known.is_none();

    let (id, agent, key) = (session_id.clone(), tool_use_id.clone(), owner.clone());
    use_layout((intent.0.core(), owner.clone(), is_remote, running), move || {
        let task = is_remote.then(|| {
            spawn(async move {
                loop {
                    let args = SessionSubagentTranscriptArgs { id: id.clone(), tool_use_id: agent.clone() };
                    let loaded = intent.call::<intents::SessionSubagentTranscript>(args).await;
                    if loaded.is_ok() || fetched.peek().as_ref().is_none_or(|(of, _)| *of != key) {
                        fetched.set(Some((key.clone(), Rc::new(loaded.unwrap_or_default()))));
                    }
                    if !running {
                        break;
                    }
                    sleep(REFRESH_MS).await;
                }
            })
        });
        move || task.into_iter().for_each(|task| task.cancel())
    });

    let title = view.as_ref().map_or_else(|| t!("Subagent"), |view| view.title.clone());
    let subtitle = view.as_ref().and_then(|view| view.subtitle.clone());
    let is_empty = view.as_ref().is_none_or(|view| view.items.is_empty());
    let phase = if running { LiveSessionPhase::Working } else { LiveSessionPhase::Exited { code: 0 } };
    rsx! {
        aside { class: "ss-review ss-task-panel", aria_label: t!("Subagent conversation"),
            div { class: "ss-review-head",
                IconButton { size: Size::Sm, label: t!("Back to tasks"), on_click: move |_| on_back.call(()), ArrowLeft { size: 16 } }
                div { class: "min-w-0 flex-1",
                    Text { r#as: "div", r#type: TextType::Label, weight: TextWeight::Semibold, max_lines: 1, "{title}" }
                    if let Some(subtitle) = subtitle {
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, "{subtitle}" }
                    }
                }
                IconButton { size: Size::Sm, label: t!("Close panel"), on_click: move |_| on_close.call(()), X { size: 16 } }
            }
            div { class: "ss-task-transcript",
                if loading && is_empty {
                    div { class: "empty", Spinner {} }
                } else if let Some(view) = view {
                    Transcript {
                        head: Rc::new(SessionHead { phase, ..SessionHead::clone(&head) }), items: Rc::new(view.items), loaded: true, active,
                        ended: !running, scroll_key: owner,
                    }
                } else {
                    Empty { title: t!("Couldn't find the subagent's history.") }
                }
            }
        }
    }
}
