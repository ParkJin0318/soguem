use std::collections::HashSet;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use shared_session::{SpawnedTask, ToolCall, ToolCallState, TurnAction, TurnAppAction, wrap_up_content};
use ui_base::prelude::*;
use ui_kit::icons::{CircleAlert, GitCommitHorizontal};
use ui_kit::ui::Card;
use ui_kit::{Button, ButtonVariant, Spinner};

#[derive(Clone, PartialEq)]
pub struct TurnBoxActions {
    pub live_id: Option<String>,
    pub act: Callback<TurnAction>,
    pub dismissed_tasks: Rc<HashSet<String>>,
    pub start_task: Callback<(String, SpawnedTask), LocalBoxFuture<'static, Result<()>>>,
    pub compose: Option<Callback<String>>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct TurnBoxContext(Signal<Option<TurnBoxActions>>);

pub fn use_turn_box_provider(actions: Option<TurnBoxActions>) {
    let initial = actions.clone();
    let TurnBoxContext(mut held) = use_context_provider(|| TurnBoxContext(Signal::new(initial)));
    if *held.peek() != actions {
        held.set(actions);
    }
}

pub fn use_turn_box() -> Option<TurnBoxActions> {
    use_hook(try_consume_context::<TurnBoxContext>).and_then(|TurnBoxContext(actions)| actions())
}

pub(crate) fn preparing(label: String) -> Element {
    rsx! {
        div { class: "ss-genui-status",
            Spinner { size: 12.0 }
            span { "{label}" }
        }
    }
}

#[derive(Props, Clone)]
pub struct CallRowProps {
    pub call: Rc<ToolCall>,
}

impl PartialEq for CallRowProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.call, &other.call)
    }
}

#[component]
pub fn WrapUpRow(props: CallRowProps) -> Element {
    let call = props.call;
    let actions = use_turn_box();
    if call.state == ToolCallState::Composing {
        return preparing(t!("Wrapping up…"));
    }
    let Some(content) = wrap_up_content(&call.input) else { return rsx! {} };
    let live = actions.as_ref().is_some_and(|actions| actions.live_id.as_ref() == Some(&call.tool_use_id));
    let act = actions.map(|actions| actions.act);
    let blocked = content.blocked == Some(true);
    rsx! {
        Card { class: "ss-wrapup", padding: 4, "data-blocked": blocked.then_some("true"),
            p { class: "ss-wrapup-recap selectable", "{content.recap}" }
            if let Some(ask) = content.ask {
                div { class: "ss-wrapup-ask",
                    if blocked {
                        CircleAlert { size: 14.0 }
                    }
                    span { class: "selectable", "{ask}" }
                }
            }
            if !content.actions.is_empty() {
                div { class: "ss-wrapup-actions",
                    for (index, action) in content.actions.into_iter().enumerate() {
                        ActionButton { key: "{index}", first: index == 0, disabled: !live, action, act }
                    }
                }
            }
        }
    }
}

#[component]
fn ActionButton(first: bool, disabled: bool, action: TurnAction, act: Option<Callback<TurnAction>>) -> Element {
    let content = match &action {
        TurnAction::Reply { label, .. } => rsx! { "{label}" },
        TurnAction::App { action: TurnAppAction::Commit } => rsx! {
            GitCommitHorizontal { size: 13.0 }
            {t!("Commit")}
        },
    };
    rsx! {
        Button {
            variant: if first { ButtonVariant::Primary } else { ButtonVariant::Default }, disabled,
            on_click: move |_| act.iter().for_each(|act| act.call(action.clone())),
            {content}
        }
    }
}
