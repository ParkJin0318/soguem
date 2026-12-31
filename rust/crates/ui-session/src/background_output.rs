use shared_protocol::{SessionBackgroundOutputArgs, SessionBackgroundOutputReply, intents};
use ui_base::prelude::*;
use ui_kit::ui::{Text, TextColor, TextType};

use crate::use_session::use_session_intent;

#[component]
pub fn BackgroundOutput(session_id: String, task_id: String) -> Element {
    let intent = use_session_intent();
    let mut output = use_signal(|| None::<SessionBackgroundOutputReply>);
    use_layout((session_id.clone(), task_id.clone()), move || {
        output.set(None);
        let reply = intent.call::<intents::SessionBackgroundOutput>(SessionBackgroundOutputArgs { id: session_id, task_id });
        let task = spawn(async move { output.set(Some(reply.await.unwrap_or_default())) });
        move || task.cancel()
    });
    let output = output.read();
    let cut = output.as_ref().is_some_and(|output| output.truncated == Some(true));
    let shown = match &*output {
        None => t!("Reading output…"),
        Some(output) if jskit::text::trim(&output.text).is_empty() => t!("No output yet."),
        Some(output) => output.text.clone(),
    };
    rsx! {
        if cut {
            Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "ss-background-cut",
                {t!("The beginning was cut off. Only the end of the output is shown.")}
            }
        }
        pre { class: "ss-background-output selectable", "{shown}" }
    }
}
