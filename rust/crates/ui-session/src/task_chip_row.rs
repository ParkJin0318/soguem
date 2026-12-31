use shared_session::{ToolCallState, spawned_task, spawned_task_id};
use ui_base::prelude::*;
use ui_kit::icons::Sparkles;
use ui_kit::ui::Card;
use ui_kit::{Button, ButtonVariant};

use crate::wrap_up_row::{CallRowProps, preparing, use_turn_box};

#[derive(Clone, Copy, PartialEq)]
enum ChipState {
    Idle,
    Starting,
    Started,
    Hidden,
}

#[component]
pub fn TaskChipRow(props: CallRowProps) -> Element {
    let call = props.call;
    let actions = use_turn_box();
    let mut state = use_signal(|| ChipState::Idle);
    let mut error = use_signal(|| None::<String>);
    if call.state == ToolCallState::Composing {
        return preparing(t!("Preparing the task…"));
    }
    let Some(task) = spawned_task(&call.input).filter(|_| state() != ChipState::Hidden) else { return rsx! {} };
    let ready = spawned_task_id(call.result.as_deref()).zip(actions);
    let dismissed = ready.as_ref().is_some_and(|(id, actions)| actions.dismissed_tasks.contains(id));
    let started = ready.is_some();
    let (title, tldr) = (task.title.clone(), task.tldr.clone());
    let start = move |_: MouseEvent| {
        let Some((id, actions)) = ready.clone() else { return };
        state.set(ChipState::Starting);
        error.set(None);
        let starting = actions.start_task.call((id, task.clone()));
        spawn(async move {
            match starting.await {
                Ok(()) => state.set(ChipState::Started),
                Err(failure) => {
                    state.set(ChipState::Idle);
                    error.set(Some(error_message(failure)));
                }
            }
        });
    };
    rsx! {
        Card { class: "ss-task-chip", padding: 3, "data-dismissed": dismissed.then_some("true"),
            span { class: "ss-task-chip-icon", Sparkles { size: 16.0 } }
            div { class: "ss-task-chip-text",
                span { class: "ss-task-chip-title", "{title}" }
                if let Some(tldr) = tldr {
                    span { class: "caption selectable", "{tldr}" }
                }
                if let Some(error) = error() {
                    span { class: "caption ss-task-chip-error selectable", "{error}" }
                }
            }
            if dismissed {
                span { class: "caption", {t!("The session withdrew it")} }
            } else if state() == ChipState::Started {
                span { class: "caption", {t!("Started in a new session")} }
            } else {
                Button { variant: ButtonVariant::Ghost, on_click: move |_| state.set(ChipState::Hidden), {t!("Hide")} }
                Button { pending: state() == ChipState::Starting, disabled: !started, on_click: start, {t!("Start in a new session")} }
            }
        }
    }
}
