use std::rc::Rc;

use shared_protocol::intents::SessionsTranscript;
use shared_protocol::{SessionHead, SessionsTranscriptArgs};
use shared_session::SessionSearchHit;
use ui_base::prelude::*;
use ui_kit::{Button, ButtonVariant, Empty, Size, Spinner};
use ui_session::{Items, Transcript};

use crate::session_actions::{ask, put};

const SLOW_MS: u32 = 500;

#[derive(Clone, PartialEq)]
enum Reading {
    Loading,
    Ready { head: Rc<SessionHead>, items: Items },
    Failed(String),
}

#[component]
pub fn PastTranscript(hit: SessionSearchHit, active: bool, on_resume: Option<EventHandler<()>>) -> Element {
    let intents = use_intent();
    let reading = use_signal(|| Reading::Loading);
    let slow = use_signal(|| false);
    let timer = use_timer();

    let args = hit.cwd.clone().map(|cwd| SessionsTranscriptArgs { session_id: hit.session_id.clone(), cwd, agent: hit.agent });
    use_layout((intents, hit.session_id.clone(), hit.cwd.clone()), move || {
        let args = args?;
        put(reading, Reading::Loading);
        put(slow, false);
        timer.set(SLOW_MS, move || put(slow, true));
        let reply = ask::<SessionsTranscript>(intents, args, None);
        let task = spawn(async move {
            put(
                reading,
                match reply.await {
                    Ok(transcript) => Reading::Ready { head: Rc::new(transcript.head), items: Rc::new(transcript.items) },
                    Err(error) => Reading::Failed(error_message(error)),
                },
            );
        });
        Some(move || {
            task.cancel();
            timer.clear();
        })
    });

    if hit.cwd.is_none() {
        return rsx! {
            div { class: "ss-conversation",
                Empty { title: t!("Can't read the conversation."), hint: t!("The folder this session ran in is unknown.") }
            }
        };
    }
    let shown = reading.read();
    match &*shown {
        Reading::Failed(reason) => rsx! {
            div { class: "ss-conversation",
                Empty {
                    title: t!("Couldn't read the past conversation."),
                    hint: t!("{reason} If you continue it, the agent loads the conversation again.", reason = reason),
                    if let Some(on_resume) = on_resume {
                        Button { variant: ButtonVariant::Primary, size: Size::Sm, on_click: move |_| on_resume.call(()), {t!("Continue")} }
                    }
                }
            }
        },
        Reading::Loading => rsx! {
            div { class: "ss-conversation",
                div { class: "empty", role: "status",
                    if slow() {
                        Spinner {}
                        span { {t!("Reading the past conversation…")} }
                    }
                }
            }
        },
        Reading::Ready { head, items } => rsx! {
            div { class: "ss-conversation",
                Transcript {
                    head: head.clone(),
                    items: items.clone(),
                    loaded: true,
                    place: hit.directory_label.clone(),
                    on_rewind: None,
                    on_edit: None,
                    on_fork: None,
                    active,
                    findable: true,
                    ended: true,
                    scroll_key: "past:{hit.session_id}",
                }
            }
        },
    }
}
