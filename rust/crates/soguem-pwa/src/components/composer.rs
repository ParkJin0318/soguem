use std::cell::Cell;
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use shared_protocol::{
    IDArgs, SessionDropQueuedArgs, SessionEditQueuedArgs, SessionHead, SessionSendArgs, SessionSendQueuedNowArgs, SessionSetEffortArgs, SessionSetModelArgs,
    SessionSetOptionArgs, SessionSetPermissionModeArgs, SessionSubmitArgs, WireQueuedMessage, intents,
};
use shared_session::{
    Choice, CommandEntry, NativeCommand, SESSION_MODE, attached_file_name, auto_compact_warning, context_fraction, cost_label, effort_choices, effort_label,
    mode_choices, model_label, permission_mode_label, rate_limit_warning,
};
use ui_base::NativeEvent;
use ui_base::icons::{Camera, CircleAlert, Clock, CornerDownLeft, FileText, Image as ImageIcon, Layers, Pencil, Plus, Quote, Square, TriangleAlert, X};
use ui_base::prelude::*;
use ui_kit::ui::{is_ime_key, use_live_text};
use ui_session::attachments::IMAGE_LIMIT;
use ui_session::composer_state::{ComposerSnapshot, ComposerState, composer_state, use_composer};
use ui_session::local::wire_images;
use ui_session::pastes::expand_pastes;
use ui_session::use_session_intent;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{File, FileList, FocusOptions, HtmlInputElement};

use super::icons::{Glyph, Icon, mode_icon};
use super::sheet::{ChoiceGroup, ChoiceOption, ChoiceSheet, ConfirmSheet, GroupedChoiceSheet};
use super::toast::{ToastOptions, toast, toast_with};
use crate::attachments::prepare_image;
use crate::device::write_clipboard;
use crate::hooks::{expect_session_switch, then, used_keyboard_last};
use crate::push::js_failure;
use crate::same::Same;

const COMMAND_ROWS: usize = 8;

pub fn should_send(event: &KeyboardEvent) -> bool {
    if event.key() != Key::Enter || is_ime_key(event) {
        return false;
    }
    let held = event.modifiers();
    if held.meta() || held.ctrl() {
        return true;
    }
    if held.shift() || held.alt() {
        return false;
    }
    window().match_media("(hover: hover) and (pointer: fine)").ok().flatten().is_some_and(|query| query.matches())
}

pub fn use_autosize(element: ElementRef, value: &str) {
    use_layout(value.to_owned(), move || {
        let Some(node) = element.get() else { return };
        node.set_style("height", "auto");
        node.set_style("height", &format!("{}px", node.scroll_height()));
    });
}

fn report_failure(error: &jskit::Error) {
    toast_with(error.message(), ToastOptions::error());
}

fn reported<T: 'static>(work: LocalBoxFuture<'static, Result<T>>) {
    spawn_local(async move {
        if let Err(error) = work.await {
            report_failure(&error);
        }
    });
}

fn listed(files: &FileList) -> Vec<File> {
    (0..files.length()).filter_map(|index| files.get(index)).collect()
}

#[component]
fn AttachmentStrip(session_id: String, snapshot: Rc<ComposerSnapshot>, preparing: usize) -> Element {
    if snapshot.images.len() + snapshot.files.len() + preparing == 0 {
        return rsx! {};
    }
    let composer = composer_state(&session_id);
    let images = snapshot.images.iter().enumerate().map(|(index, image)| {
        let (composer, id) = (composer.clone(), image.id.clone());
        rsx! {
            div { key: "{image.id}", class: "attachment done image",
                img { src: "{image.preview_url}", alt: t!("Attached image {index}", index = index + 1) }
                button {
                    r#type: "button", class: "attachment-remove", onclick: move |_| composer.remove_image(&id),
                    "aria-label": t!("Remove attached image {index}", index = index + 1),
                    Icon { icon: Glyph(X), class_name: "bold" }
                }
            }
        }
    });
    let files = snapshot.files.iter().map(|file| {
        let (composer, path, name) = (composer.clone(), file.path.clone(), attached_file_name(file));
        rsx! {
            div { key: "{file.path}", class: "attachment done file",
                span { class: "attachment-file",
                    Icon { icon: Glyph(FileText) }
                    span { class: "attachment-name", "{name}" }
                }
                button {
                    r#type: "button", class: "attachment-remove", onclick: move |_| composer.remove_file(&path), "aria-label": t!("Remove {file}", file = name),
                    Icon { icon: Glyph(X), class_name: "bold" }
                }
            }
        }
    });
    rsx! {
        div { class: "attachment-strip", role: "group", "aria-label": tc!("pwa", "Attachments"),
            {images}
            for index in 0..preparing {
                div { key: "preparing-{index}", class: "attachment preparing image", role: "status", "aria-label": t!("Shrinking image"),
                    span { class: "attachment-progress", span { style: "width: 40%;" } }
                }
            }
            {files}
        }
    }
}

#[component]
fn AttachButton(on_files: EventHandler<Vec<File>>, disabled: bool) -> Element {
    let mut open = use_signal(|| false);
    let (button, menu, photo, camera) = (use_element(), use_element(), use_element(), use_element());
    let menu_id = use_id();
    let is_open = open();

    use_layout(is_open, move || {
        if is_open && used_keyboard_last() {
            let first = menu.get().and_then(|menu| menu.query_html("button"));
            if let Some(first) = first {
                let _ = first.focus();
            }
        }
    });
    use_listener_when(is_open, Target::Document, "pointerdown", ListenerOptions::default(), move |event| {
        let target = event.target();
        if !menu.contains(target.as_ref()) && !button.contains(target.as_ref()) {
            open.set(false);
        }
    });
    use_listener_when(is_open, Target::Document, "keydown", ListenerOptions { capture: true, passive: None }, move |event| {
        if event.dyn_ref::<web_sys::KeyboardEvent>().is_none_or(|event| event.key() != "Escape") {
            return;
        }
        event.stop_propagation();
        open.set(false);
        button.focus();
    });

    let mut pick = move |input: ElementRef| {
        if let Some(input) = input.get() {
            input.click();
        }
        open.set(false);
    };
    let picked = move |event: FormEvent| {
        let Some(input) = event.native_target().and_then(|node| node.dyn_into::<HtmlInputElement>().ok()) else { return };
        let files = input.files().map(|files| listed(&files));
        input.set_value("");
        if let Some(files) = files {
            on_files.call(files);
        }
    };
    rsx! {
        div { class: "attach",
            button {
                onmounted: button.mount(), r#type: "button", class: "icon-btn bar-icon", disabled, onclick: move |_| open.toggle(),
                "aria-label": t!("Attach photo"), "aria-expanded": "{is_open}", "aria-controls": "{menu_id}",
                Icon { icon: Glyph(Plus) }
            }
            div { onmounted: menu.mount(), id: "{menu_id}", class: "menu attach-menu", hidden: !is_open,
                button { r#type: "button", class: "menu-row", onclick: move |_| pick(photo), Icon { icon: Glyph(ImageIcon) } {t!("Photo Library")} }
                button { r#type: "button", class: "menu-row", onclick: move |_| pick(camera), Icon { icon: Glyph(Camera) } {t!("Camera")} }
            }
            input { onmounted: photo.mount(), r#type: "file", accept: "image/*", multiple: true, hidden: true, onchange: picked }
            input { onmounted: camera.mount(), r#type: "file", accept: "image/*", "capture": "environment", hidden: true, onchange: picked }
        }
    }
}

pub fn quote_line(text: &str) -> String {
    jskit::re!(r"[\s\u{feff}]+").replace_all(text, " ").into_owned()
}

#[component]
fn QuoteStrip(session_id: String, snapshot: Rc<ComposerSnapshot>) -> Element {
    if snapshot.snippets.is_empty() {
        return rsx! {};
    }
    let composer = composer_state(&session_id);
    let quotes = snapshot.snippets.iter().map(|snippet| {
        let (composer, id) = (composer.clone(), snippet.id.clone());
        rsx! {
            div { key: "{snippet.id}", class: "quote-chip",
                Icon { icon: Glyph(Quote), class_name: "small" }
                span { class: "quote-text", {quote_line(&snippet.text)} }
                button { r#type: "button", class: "icon-btn xs", onclick: move |_| composer.remove_snippet(&id), "aria-label": t!("Remove quote"),
                    Icon { icon: Glyph(X) }
                }
            }
        }
    });
    rsx! {
        div { class: "quote-strip", role: "group", "aria-label": t!("Attached quotes"), {quotes} }
    }
}

#[component]
pub fn ComposerCard(
    children: Element,
    top: Option<Element>,
    leading: Option<Element>,
    trailing: Option<Element>,
    action: Element,
    notices: Option<Element>,
    notes: Option<Element>,
) -> Element {
    rsx! {
        div { class: "composer-wrap",
            {notices}
            div { class: "composer",
                {top}
                {children}
                div { class: "composer-bar",
                    {leading}
                    span { class: "spacer" }
                    {trailing}
                    {action}
                }
            }
            {notes}
        }
    }
}

#[component]
pub fn ComposerNotes(left: Option<Element>, right: Option<Element>, #[props(default)] danger: bool) -> Element {
    if left.is_none() && right.is_none() {
        return rsx! {};
    }
    let tone = if danger { "danger" } else { "" };
    rsx! {
        div { class: "composer-notes {tone}", role: danger.then_some("alert"),
            if let Some(left) = left {
                span { class: "composer-notes-left", {left} }
            }
            span { class: "spacer" }
            if let Some(right) = right {
                span { class: "composer-notes-right", {right} }
            }
        }
    }
}

#[component]
fn ModeButton(mode: Option<String>, label: String, on_click: EventHandler<()>) -> Element {
    let tone = if mode.as_deref() == Some(SESSION_MODE.plan) { "accent" } else { "" };
    rsx! {
        button {
            r#type: "button", class: "bar-btn mode {tone}", onclick: move |_| on_click.call(()),
            "aria-label": t!("Permission mode: {label}. Change", label = label),
            span { class: "bar-label", "{label}" }
        }
    }
}

#[component]
fn ModelButtons(model: String, effort: Option<String>, on_model: EventHandler<()>, on_effort: Option<EventHandler<()>>) -> Element {
    rsx! {
        button {
            r#type: "button", class: "bar-btn model", onclick: move |_| on_model.call(()), "aria-label": t!("Model: {model}. Change", model = model),
            span { class: "bar-label", "{model}" }
        }
        if let Some(on_effort) = on_effort {
            button {
                r#type: "button", class: "bar-btn effort", onclick: move |_| on_effort.call(()),
                "aria-label": t!("Effort: {effort}. Change", effort = effort.clone().unwrap_or_else(|| tc!("effort", "default"))),
                span { class: "bar-label", {effort.clone().unwrap_or_else(|| t!("Default effort"))} }
            }
        }
    }
}

#[component]
pub fn SendButton(busy: bool, disabled: bool, #[props(into)] label: String, on_click: EventHandler<()>) -> Element {
    rsx! {
        button {
            r#type: "button", class: "send-button", "data-busy": "{busy}", disabled, "aria-disabled": busy.then_some("true"),
            onclick: move |_| {
                if !busy {
                    on_click.call(());
                }
            },
            "aria-label": label,
            span { class: "swap",
                span { class: "swap-layer is-idle", Icon { icon: Glyph(CornerDownLeft) } }
                span { class: "swap-layer is-busy", span { class: "spinner" } }
            }
        }
    }
}

struct Note {
    key: &'static str,
    text: String,
    icon: Glyph,
    busy: bool,
    danger: bool,
}

#[component]
fn NoticeStrip(head: Same<SessionHead>) -> Element {
    let status = &head.status;
    let warning = |key, text, danger| Note { key, text, icon: Glyph(TriangleAlert), busy: false, danger };
    let mut notes = Vec::new();
    if let Some(error) = &head.start_error {
        notes.push(warning("start", error.split('\n').next().unwrap_or_default().to_owned(), true));
    }
    if status.is_compacting == Some(true) {
        notes.push(Note { key: "compact", text: t!("Compacting the conversation…"), icon: Glyph(Layers), busy: true, danger: false });
    }
    if let Some(limit) = rate_limit_warning(status, jskit::time::now_ms()) {
        notes.push(warning("rate", limit.text, limit.urgent));
    }
    if let Some(context) = auto_compact_warning(status) {
        notes.push(warning("context", context.text, context.urgent));
    }
    if notes.is_empty() {
        return rsx! {};
    }
    let danger = notes.iter().any(|note| note.danger);
    let tone = |danger: bool| if danger { "danger" } else { "" };
    let lines = notes.into_iter().map(|note| {
        rsx! {
            p { key: "{note.key}", class: "composer-status-line {tone(note.danger)}",
                if note.busy {
                    span { class: "spinner", "aria-hidden": "true" }
                } else {
                    Icon { icon: note.icon, class_name: "small" }
                }
                span { "{note.text}" }
            }
        }
    });
    rsx! {
        div { class: "composer-status {tone(danger)}", role: if danger { "alert" } else { "status" }, {lines} }
    }
}

pub fn session_facts(head: &SessionHead) -> Option<String> {
    let context = context_fraction(&head.status).map(|fraction| {
        let percent = jskit::num::round(fraction * 100.0);
        t!("Context {percent}%", percent = if percent > 100.0 { 100.0 } else { percent })
    });
    let facts: Vec<String> = context.into_iter().chain(cost_label(&head.status)).collect();
    (!facts.is_empty()).then(|| facts.join(" · "))
}

pub fn matching_commands(draft: &str, commands: &[CommandEntry]) -> Vec<CommandEntry> {
    let Some(needle) = draft.strip_prefix('/').filter(|rest| !rest.contains([' ', '\n'])) else { return Vec::new() };
    let needle = needle.to_lowercase();
    let starts = |name: &str| name.to_lowercase().starts_with(&needle);
    commands.iter().filter(|command| starts(&command.name) || command.aliases.iter().flatten().any(|alias| starts(alias))).take(COMMAND_ROWS).cloned().collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SheetName {
    Mode,
    Model,
    Effort,
    Compact,
}

fn choice_option(Choice { value, label, detail }: Choice) -> ChoiceOption {
    ChoiceOption { value, label, detail, icon: None }
}

#[component]
fn QueuedRow(session_id: String, message: WireQueuedMessage) -> Element {
    let intent = use_session_intent();
    let key = format!("queued:{}", message.id);
    let ids = (session_id, message.id.clone());
    let drop_message = {
        let ((id, message_id), key) = (ids.clone(), key.clone());
        move |_| reported(intent.call_keyed::<intents::SessionDropQueued>(SessionDropQueuedArgs { id: id.clone(), message_id: message_id.clone() }, &key))
    };
    let edit_message = {
        let ((id, message_id), key) = (ids.clone(), key.clone());
        move |_| reported(intent.call_keyed::<intents::SessionEditQueued>(SessionEditQueuedArgs { id: id.clone(), message_id: message_id.clone() }, &key))
    };
    let send_message = {
        let (id, message_id) = ids;
        move |_| reported(intent.call_keyed::<intents::SessionSendQueuedNow>(SessionSendQueuedNowArgs { id: id.clone(), message_id: message_id.clone() }, &key))
    };
    let images = message.images.len();
    let text = if message.text.is_empty() { tc!("pwa", "{imagesCount, plural, one {# image} other {# images}}", imagesCount = images) } else { message.text };
    rsx! {
        li { class: "queued",
            button { r#type: "button", class: "icon-btn xs", onclick: drop_message, "aria-label": t!("Remove from queue"), Icon { icon: Glyph(X) } }
            button { r#type: "button", class: "icon-btn xs", onclick: edit_message, "aria-label": t!("Edit. Moves it back to the input field"),
                Icon { icon: Glyph(Pencil) }
            }
            button { r#type: "button", class: "btn btn-ghost small", onclick: send_message, {t!("Send now")} }
            span { class: "queued-bubble",
                Icon { icon: Glyph(Clock), class_name: "small" }
                span { class: "queued-text", "{text}" }
            }
        }
    }
}

#[component]
fn ModelSheet(session_id: String, head: Same<SessionHead>, on_close: EventHandler<()>) -> Element {
    let intent = use_session_intent();
    let composer = composer_state(&session_id);
    let efforts = effort_choices(&head.status);
    let mut groups: Vec<ChoiceGroup> = Vec::new();
    for group in &head.models.groups {
        let (composer, session_id) = (composer.clone(), session_id.clone());
        let switches = group.agent != head.agent;
        let options =
            group.items.iter().map(|item| ChoiceOption { value: item.key.clone(), label: item.label.clone(), detail: item.detail.clone(), icon: None });
        groups.push(ChoiceGroup {
            key: format!("agent:{}", group.agent),
            title: Some(group.label.clone()),
            options: options.collect(),
            value: group.items.iter().find(|item| item.current).map(|item| item.key.clone()),
            on_choose: EventHandler::new(move |value: String| {
                if switches {
                    expect_session_switch();
                }
                reported(intent.call::<intents::SessionSetModel>(SessionSetModelArgs { id: session_id.clone(), value, carry: Some(composer.carry()) }));
            }),
        });
    }
    if !efforts.is_empty() {
        let session_id = session_id.clone();
        groups.push(ChoiceGroup {
            key: "effort".to_owned(),
            title: Some(t!("Effort")),
            options: efforts.iter().cloned().map(choice_option).collect(),
            value: head.status.effort.clone(),
            on_choose: EventHandler::new(move |value: String| {
                reported(intent.call::<intents::SessionSetEffort>(SessionSetEffortArgs { id: session_id.clone(), value }));
            }),
        });
    }
    for option in &head.extra_options {
        let (session_id, config_id) = (session_id.clone(), option.id.clone());
        let choices = option.choices.iter().map(|choice| ChoiceOption {
            value: choice.value.clone(),
            label: choice.label.clone(),
            detail: choice.detail.clone(),
            icon: None,
        });
        groups.push(ChoiceGroup {
            key: format!("option:{}", option.id),
            title: Some(option.label.clone()),
            options: choices.collect(),
            value: Some(option.current.clone()),
            on_choose: EventHandler::new(move |value: String| {
                let args = SessionSetOptionArgs { id: session_id.clone(), config_id: config_id.clone(), value };
                reported(intent.call::<intents::SessionSetOption>(args));
            }),
        });
    }
    let note = groups.is_empty().then(|| t!("The agent didn't list any models to choose from."));
    rsx! {
        GroupedChoiceSheet { title: t!("Model"), on_close, note, groups }
    }
}

fn restore(composer: &ComposerState, display: String, sent: &ComposerSnapshot) {
    if !composer.is_empty() {
        return;
    }
    composer.set_draft(display);
    composer.add_images(sent.images.clone());
    composer.add_files(sent.files.clone());
    for snippet in &sent.snippets {
        composer.add_snippet(snippet.attached());
    }
}

#[component]
pub fn SessionComposer(
    session_id: String,
    #[props(into)] head: Same<SessionHead>,
    is_running: bool,
    on_sent: Option<EventHandler<()>>,
    on_rewind: Option<EventHandler<()>>,
    placeholder: Option<String>,
) -> Element {
    let intent = use_session_intent();
    let (composer, snapshot) = use_composer(&session_id);
    let mut preparing = use_signal(|| 0usize);
    let mut sending = use_signal(|| false);
    let mut failure = use_signal(|| None::<String>);
    let mut sheet = use_signal(|| None::<SheetName>);
    let textarea = use_element();
    let live = use_live_text();
    let status = &head.status;
    let turn_active = status.is_turn_active;
    use_autosize(textarea, &snapshot.draft);

    let focus_request = snapshot.focus_request;
    let seen_focus = use_hook(|| Rc::new(Cell::new(focus_request)));
    use_layout(focus_request, move || {
        if seen_focus.replace(focus_request) == focus_request {
            return;
        }
        if let Some(node) = textarea.get() {
            let options = FocusOptions::new();
            options.set_prevent_scroll(true);
            let _ = node.focus_with_options(&options);
        }
    });

    let close_sheet = use_callback(move |name: SheetName| {
        if *sheet.peek() == Some(name) {
            sheet.set(None);
        }
    });

    let add_files = use_callback({
        let composer = composer.clone();
        move |files: Vec<File>| {
            let total = files.len();
            let images: Vec<File> = files.into_iter().filter(|file| file.type_().starts_with("image/") && file.type_() != "image/svg+xml").collect();
            if images.len() < total {
                toast_with(t!("You can only attach images. Attach files on the Mac."), ToastOptions::error());
            }
            let room = IMAGE_LIMIT.saturating_sub(composer.snapshot().images.len() + *preparing.peek());
            if images.len() > room {
                let text = t!("A message can have up to {IMAGE_LIMIT} images. Attach the rest to the next message.", IMAGE_LIMIT = IMAGE_LIMIT);
                toast_with(text, ToastOptions::error());
            }
            for file in images.into_iter().take(room) {
                preparing += 1;
                let composer = composer.clone();
                let work = async move {
                    match prepare_image(file).await {
                        Ok(image) => composer.add_images(vec![image]),
                        Err(error) => toast_with(t!("Couldn't attach the image: {error}", error = error.message()), ToastOptions::error()),
                    }
                };
                then(work, move |()| preparing -= 1);
            }
        }
    });

    let on_paste = move |event: ClipboardEvent| {
        let data = event.native().and_then(|native| native.dyn_into::<web_sys::ClipboardEvent>().ok()).and_then(|native| native.clipboard_data());
        let files = data.and_then(|data| data.files()).map(|files| listed(&files)).unwrap_or_default();
        let images: Vec<File> = files.into_iter().filter(|file| file.type_().starts_with("image/")).collect();
        if images.is_empty() {
            return;
        }
        event.prevent_default();
        add_files.call(images);
    };

    let open_native = use_callback({
        let has_efforts = !effort_choices(status).is_empty();
        move |command: NativeCommand| match command {
            NativeCommand::ModelPicker | NativeCommand::Option { .. } => sheet.set(Some(SheetName::Model)),
            NativeCommand::EffortPicker => sheet.set(Some(if has_efforts { SheetName::Effort } else { SheetName::Model })),
            NativeCommand::ModePicker => sheet.set(Some(SheetName::Mode)),
            NativeCommand::Rewind => {
                if let Some(on_rewind) = on_rewind {
                    on_rewind.call(());
                }
            }
            NativeCommand::CompactConfirm => sheet.set(Some(SheetName::Compact)),
            NativeCommand::Copy { text: Some(text), .. } => {
                let copying = write_clipboard(&text);
                spawn_local(async move {
                    match copying.await {
                        Ok(()) => toast(t!("Copied the last reply.")),
                        Err(error) => report_failure(&js_failure(error)),
                    }
                });
            }
            NativeCommand::SideQuestion { .. } => toast(t!("Side question answers appear in the side panel on the Mac.")),
            NativeCommand::Resume { .. }
            | NativeCommand::Settings { .. }
            | NativeCommand::Panel { .. }
            | NativeCommand::AddDir { .. }
            | NativeCommand::Diff
            | NativeCommand::Tasks
            | NativeCommand::Keybindings { .. } => toast(t!("Use this command in soguem on the Mac.")),
            _ => {}
        }
    });

    let empty = snapshot.is_empty();
    let can_send = is_running && !empty && preparing() == 0 && !sending();

    let send = use_callback({
        let (composer, session_id) = (composer.clone(), session_id.clone());
        move |()| {
            let sent = composer.snapshot();
            if !is_running || sent.is_empty() || *preparing.peek() > 0 || *sending.peek() {
                return;
            }
            let display = jskit::text::trim(&sent.draft).to_owned();
            let expanded = expand_pastes(&display, &composer.pastes());
            let text = match expanded {
                Ok(text) => text,
                Err(missing) => {
                    failure.set(Some(t!(
                        "Not sent: the text for Pasted text #{missing} is gone. Replace the placeholder with that text and send again.",
                        missing = missing
                    )));
                    return;
                }
            };
            failure.set(None);
            composer.set_draft("");
            composer.clear_attachments();
            sending.set(true);
            if display.starts_with('/') {
                expect_session_switch();
            }
            let args = SessionSubmitArgs {
                id: session_id.clone(),
                images: wire_images(&sent.images),
                now: None,
                display: (text != display).then(|| display.clone()),
                pastes: None,
                files: (!sent.files.is_empty()).then(|| sent.files.iter().map(|file| file.path.clone()).collect()),
                snippets: (!sent.snippets.is_empty()).then(|| sent.snippets.iter().map(|snippet| snippet.attached()).collect()),
                text,
            };
            let submitted = intent.call::<intents::SessionSubmit>(args);
            let composer = composer.clone();
            let work = async move {
                let result = submitted.await;
                if result.is_err() {
                    restore(&composer, display, &sent);
                }
                result
            };
            then(work, move |result| {
                sending.set(false);
                match result {
                    Ok(command) => {
                        if let Some(command) = command {
                            open_native.call(command);
                        }
                        if let Some(on_sent) = on_sent {
                            on_sent.call(());
                        }
                    }
                    Err(error) => failure.set(Some(error.message())),
                }
            });
        }
    });

    let fill = use_callback({
        let composer = composer.clone();
        move |text: String| {
            composer.edit(text);
            textarea.focus();
        }
    });
    let interrupt = {
        let session_id = session_id.clone();
        move |_| {
            let key = format!("session.interrupt:{session_id}");
            reported(intent.call_keyed::<intents::SessionInterrupt>(IDArgs { id: session_id.clone() }, &key));
        }
    };

    let commands = matching_commands(&snapshot.draft, &head.commands);
    let suggestion = status.prompt_suggestion.clone().filter(|_| is_running && !turn_active && snapshot.draft.is_empty());
    let modes = mode_choices(status);
    let efforts = effort_choices(status);
    let facts = session_facts(&head);
    let show_send = !turn_active || !empty || sending();
    let is_queueing = !head.queued.is_empty();
    let open_effort = use_callback(move |()| sheet.set(Some(SheetName::Effort)));

    let set_mode = {
        let session_id = session_id.clone();
        move |value: String| {
            reported(intent.call::<intents::SessionSetPermissionMode>(SessionSetPermissionModeArgs { id: session_id.clone(), value }));
        }
    };
    let set_effort = {
        let session_id = session_id.clone();
        move |value: String| reported(intent.call::<intents::SessionSetEffort>(SessionSetEffortArgs { id: session_id.clone(), value }))
    };
    let compact = {
        let session_id = session_id.clone();
        move |()| {
            let args = SessionSendArgs { id: session_id.clone(), text: "/compact".to_owned(), images: Vec::new() };
            reported(intent.call::<intents::SessionSend>(args));
        }
    };

    let hint = match (is_running, turn_active) {
        (false, _) => t!("The session has ended"),
        (true, true) => t!("Message to send when the turn ends"),
        (true, false) => placeholder.unwrap_or_else(|| t!("Type a message · / commands · ! shell")),
    };
    let mode_label = permission_mode_label(status).unwrap_or_else(|| t!("Permission mode"));
    let edited = composer.clone();
    let queued = head.queued.iter().cloned().map(|message| {
        rsx! { QueuedRow { key: "{message.id}", session_id: session_id.clone(), message } }
    });

    rsx! {
        div { class: "composer-stack",
            if is_queueing {
                ul { class: "queue", "aria-label": t!("Queued messages"), {queued} }
            }
            if let Some(text) = failure() {
                div { class: "callout danger send-failed", role: "alert",
                    Icon { icon: Glyph(CircleAlert) }
                    span { class: "callout-text", "{text}" }
                    button { r#type: "button", class: "icon-btn xs", onclick: move |_| failure.set(None), "aria-label": t!("Dismiss"), Icon { icon: Glyph(X) } }
                }
            }
            if !commands.is_empty() {
                div { class: "panel", role: "group", "aria-label": t!("Slash commands"),
                    for (key, command) in with_keys(commands, |command| command.name.clone()) {
                        button {
                            key: "{key}", r#type: "button", class: "menu-row",
                            onclick: {
                                let name = command.name.clone();
                                move |_| fill.call(format!("/{name} "))
                            },
                            span { class: "panel-name", "/" "{command.name}" }
                        }
                    }
                }
            } else if let Some(suggestion) = suggestion {
                button {
                    r#type: "button", class: "pill suggestion",
                    onclick: {
                        let suggestion = suggestion.clone();
                        move |_| fill.call(suggestion.clone())
                    },
                    span { class: "pill-label", "{suggestion}" }
                }
            }
            ComposerCard {
                notices: rsx! { NoticeStrip { head: head.clone() } },
                top: rsx! {
                    QuoteStrip { session_id: session_id.clone(), snapshot: snapshot.clone() }
                    AttachmentStrip { session_id: session_id.clone(), snapshot: snapshot.clone(), preparing: preparing() }
                },
                leading: rsx! {
                    AttachButton { on_files: add_files, disabled: !is_running }
                    if !modes.is_empty() {
                        ModeButton { mode: status.permission_mode.clone(), label: mode_label, on_click: move |()| sheet.set(Some(SheetName::Mode)) }
                    }
                },
                trailing: (!head.models.groups.is_empty()).then(|| rsx! {
                    ModelButtons {
                        model: model_label(status).unwrap_or_else(|| t!("Model")), effort: effort_label(status),
                        on_model: move |()| sheet.set(Some(SheetName::Model)), on_effort: (!efforts.is_empty()).then_some(open_effort),
                    }
                }),
                notes: rsx! {
                    ComposerNotes {
                        left: is_queueing.then(|| rsx! { {t!("Sends when the reply finishes")} }),
                        right: facts.map(|facts| rsx! { "{facts}" }),
                    }
                },
                action: rsx! {
                    if turn_active {
                        button { r#type: "button", class: "send-button stop", onclick: interrupt, "aria-label": t!("Stop"), Icon { icon: Glyph(Square) } }
                    }
                    if show_send {
                        SendButton {
                            busy: sending(), disabled: !can_send && !sending(), label: if turn_active { t!("Add to queue") } else { t!("Send") }, on_click: send,
                        }
                    }
                },
                textarea {
                    onmounted: textarea.mount(), class: "composer-input", value: live.shown(&snapshot.draft), rows: "1", disabled: !is_running,
                    placeholder: hint, "aria-label": t!("Message"), "enterkeyhint": "send",
                    oncompositionstart: move |event| live.start(&event),
                    oncompositionend: move |_| live.end(),
                    oninput: move |event| {
                        let value = event.value();
                        live.typed(&value);
                        edited.edit(value);
                    },
                    onpaste: on_paste,
                    onkeydown: move |event| {
                        if should_send(&event) {
                            event.prevent_default();
                            send.call(());
                        }
                    },
                }
            }

            if sheet() == Some(SheetName::Mode) {
                ChoiceSheet {
                    title: t!("Permission mode"), value: status.permission_mode.clone(), on_close: move |()| close_sheet.call(SheetName::Mode),
                    options: modes.into_iter().map(|mode| ChoiceOption { icon: Some(mode_icon(&mode.value)), ..choice_option(mode) }).collect::<Vec<_>>(),
                    on_choose: set_mode,
                }
            }
            if sheet() == Some(SheetName::Model) {
                ModelSheet { session_id: session_id.clone(), head: head.clone(), on_close: move |()| close_sheet.call(SheetName::Model) }
            }
            if sheet() == Some(SheetName::Effort) {
                ChoiceSheet {
                    title: t!("Effort"), value: status.effort.clone(), options: efforts.into_iter().map(choice_option).collect::<Vec<_>>(),
                    on_close: move |()| close_sheet.call(SheetName::Effort),
                    note: t!("Deeper thinking makes replies slower and increases usage. Applies from the next request."), on_choose: set_effort,
                }
            }
            if sheet() == Some(SheetName::Compact) {
                ConfirmSheet {
                    title: tc!("pwa", "Summarize and compact the conversation?"), confirm_label: t!("Compact"),
                    on_close: move |()| close_sheet.call(SheetName::Compact),
                    body: rsx! {
                        p { {t!("Replaces the conversation so far with a summary to free up context. The conversation keeps its language after compacting.")} }
                    },
                    on_confirm: compact,
                }
            }
        }
    }
}
