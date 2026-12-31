use shared_base::first_line_code_points;
use shared_protocol::{IDArgs, LiveSessionSummary, LiveSessionsState, SESSIONS_LIVE_TOPIC, intents};
use shared_session::{LiveSessionPhase, ToolCallState, WorkerIsolation, agent_label, delegated_task, delegated_worker_id};
use ui_base::prelude::*;
use ui_kit::icons::Users;
use ui_kit::ui::Card;
use ui_kit::{Button, ButtonVariant, Role, Spinner, StatusDot};

use crate::use_session::use_session_intent;
use crate::wrap_up_row::{CallRowProps, preparing};

fn waits(worker: &LiveSessionSummary) -> bool {
    matches!(worker.phase, LiveSessionPhase::AwaitingDecision)
}

#[component]
pub fn WorkerChipRow(props: CallRowProps) -> Element {
    let call = props.call;
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    if call.state == ToolCallState::Composing {
        return preparing(t!("Preparing the task to delegate…"));
    }
    let Some(task) = delegated_task(&call.input) else { return rsx! {} };
    let worker_id = delegated_worker_id(call.result.as_deref());
    let worker = worker_id.as_ref().and_then(|id| live.read().as_ref()?.sessions.iter().find(|session| session.id == *id).cloned());
    let agent = worker.as_ref().map(|worker| worker.agent).or(task.agent).map(agent_label);
    let isolation = (task.isolation == Some(WorkerIsolation::Worktree)).then(|| "worktree".to_owned());
    let detail = [agent, task.model, isolation].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let about = [detail.as_str(), first_line_code_points(&task.prompt, 120)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" — ");
    let failure = call.result.as_deref().filter(|_| call.state == ToolCallState::Failed).map(|result| first_line_code_points(result, 240));
    let starting = match call.state {
        ToolCallState::Running => Some(t!("Starting a worker")),
        ToolCallState::AwaitingDecision => Some(t!("Waiting for permission")),
        _ => None,
    };
    rsx! {
        Card { class: "ss-task-chip ss-worker-chip", padding: 3,
            span { class: "ss-task-chip-icon", Users { size: 16.0 } }
            div { class: "ss-task-chip-text",
                span { class: "ss-task-chip-title", "{task.title}" }
                span { class: "caption selectable", "{about}" }
                if let Some(failure) = failure {
                    span { class: "caption ss-task-chip-error selectable", "{failure}" }
                }
            }
            if let Some(starting) = starting {
                span { class: "caption ss-worker-chip-state",
                    Spinner { size: 11.0 }
                    "{starting}"
                }
            } else if let Some(worker) = worker {
                WorkerState { worker }
            } else if worker_id.is_some() {
                span { class: "caption", {t!("The session was closed")} }
            }
        }
    }
}

#[component]
fn WorkerState(worker: LiveSessionSummary) -> Element {
    let intent = use_session_intent();
    let working = worker.is_running && (worker.phase == LiveSessionPhase::Working || waits(&worker));
    let label = worker.phase_label.clone();
    let (stopped, shown) = (worker.id.clone(), worker.id.clone());
    rsx! {
        span { class: "caption ss-worker-chip-state",
            if waits(&worker) {
                StatusDot { role: Role::Brand, label: label.clone() }
            } else if working {
                StatusDot { role: Role::Accent, pulse: true, label: label.clone() }
            }
            "{label}"
        }
        if working {
            Button {
                variant: ButtonVariant::Ghost,
                on_click: move |_| {
                    let stopping = intent.call::<intents::SessionInterrupt>(IDArgs { id: stopped.clone() });
                    spawn(async move {
                        let _ = stopping.await;
                    });
                },
                {tc!("worker-chip-row", "Stop")}
            }
        }
        Button { on_click: move |_| navigate("session", Some(nav_focus([("sessionID", &shown)])), NavOptions::default()), {t!("View session")} }
    }
}
