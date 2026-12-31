use shared_protocol::{SessionDropQueuedArgs, SessionEditQueuedArgs, SessionSendQueuedNowArgs, WireQueuedMessage, intents};
use shared_session::{AttachedFile, SplitAttachments, attached_file_label, attached_file_name, attached_summary};
use ui_base::prelude::*;
use ui_kit::icons::{CornerDownLeft, FileText, Folder, Pencil, Quote, X};
use ui_kit::ui::Token;
use ui_kit::{IconButton, Size};

use crate::composer_state::ComposerSnippet;
use crate::local::first_line;
use crate::use_session::use_session_intent;

#[component]
pub fn QueuedRow(session_id: String, message: WireQueuedMessage) -> Element {
    let intent = use_session_intent();
    let key = format!("session.queued:{}", message.id);
    let ids = (session_id, message.id.clone());
    let images = message.images.len();
    let files = message.files.unwrap_or_default();
    let count = files.len();
    let summary = attached_summary(&SplitAttachments { text: message.text.clone(), files, snippets: message.snippets.unwrap_or_default() });
    let notes: Vec<String> = [
        (images > 0).then(|| t!("{imagesCount, plural, one {# image} other {# images}}", imagesCount = images)),
        (count > 0).then(|| t!("{filesCount, plural, one {# file} other {# files}}", filesCount = count)),
    ]
    .into_iter()
    .flatten()
    .filter(|_| !message.text.is_empty())
    .collect();
    let notes = notes.join(" · ");
    let summary =
        if summary.is_empty() { tc!("composer-chips", "{imagesCount, plural, one {# image} other {# images}}", imagesCount = images) } else { summary };
    let send_now = use_callback({
        let ((id, message_id), key) = (ids.clone(), key.clone());
        move |_: MouseEvent| {
            intent.send_keyed::<intents::SessionSendQueuedNow>(SessionSendQueuedNowArgs { id: id.clone(), message_id: message_id.clone() }, &key)
        }
    });
    let edit = use_callback({
        let ((id, message_id), key) = (ids.clone(), key.clone());
        move |_: MouseEvent| intent.send_keyed::<intents::SessionEditQueued>(SessionEditQueuedArgs { id: id.clone(), message_id: message_id.clone() }, &key)
    });
    let remove = use_callback(move |_: MouseEvent| {
        let (id, message_id) = ids.clone();
        intent.send_keyed::<intents::SessionDropQueued>(SessionDropQueuedArgs { id, message_id }, &key)
    });
    rsx! {
        div { class: "ss-queued-row",
            span { class: "ss-queued-actions",
                IconButton { size: Size::Xs, label: t!("Send now. Joins the reply in progress"), on_click: send_now, CornerDownLeft { size: 12 } }
                IconButton { size: Size::Xs, label: t!("Edit. Moves it back to the input"), on_click: edit, Pencil { size: 12 } }
                IconButton { size: Size::Xs, label: t!("Delete"), on_click: remove, X { size: 12 } }
            }
            span { class: "ss-queued-bubble",
                span { class: "truncate", {first_line(&summary)} }
                if !notes.is_empty() {
                    span { class: "ss-queued-note", "{notes}" }
                }
            }
        }
    }
}

pub fn chip_entry(restored: bool) -> Option<&'static str> {
    (!restored).then_some("animate-pop-in motion-reduce:animate-none")
}

#[component]
pub fn FileChip(file: AttachedFile, entry: Option<&'static str>, on_remove: EventHandler<()>) -> Element {
    let label = attached_file_label(&file);
    let end_content = (!label.is_empty()).then(|| rsx! { span { class: "ss-file-chip-label", "{label}" } });
    let icon = if file.directory {
        rsx! { Folder { size: 14 } }
    } else {
        rsx! { FileText { size: 14 } }
    };
    rsx! {
        div { class: classes!("ss-file-chip", entry), title: "{file.path}",
            Token { label: attached_file_name(&file), icon, on_remove: move |_| on_remove.call(()), end_content }
        }
    }
}

#[component]
pub fn SnippetChip(snippet: ComposerSnippet, entry: Option<&'static str>, on_remove: EventHandler<()>) -> Element {
    let title = match &snippet.label {
        Some(label) => format!("{label}\n\n{}", snippet.text),
        None => snippet.text.clone(),
    };
    rsx! {
        div { class: classes!("ss-file-chip", entry), "data-kind": "snippet", title,
            Token { label: first_line(&snippet.text), icon: rsx! { Quote { size: 14 } }, on_remove: move |_| on_remove.call(()) }
        }
    }
}
