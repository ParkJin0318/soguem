use std::cell::RefCell;

use futures::FutureExt;
use futures::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;
use shared_protocol::{SessionImageArgs, intents};
use shared_session::{
    CommandCard, ConversationContent, ConversationItem, DiffLine, DiffLineKind, ImageRef, NoticeKind, ToolCall, ToolCallState, ToolCatalog, ToolDisplayBody,
    ToolPresentation, TurnAction, TurnAppAction, WRAP_UP_FULL_NAME, attached_file_name, card_text, item_duration, tool_progress_label, wrap_up_content,
};
use ui_base::icons::{
    Ban, Brain, Check, ChevronDown, CircleAlert, Clock, FileText, Folder, GitCommitHorizontal, Hand, Info, Layers, MessageCircleQuestion, Power, Quote,
    TriangleAlert, X,
};
use ui_base::prelude::*;
use ui_session::{SessionIntents, pretty_json, use_session_intent};

use super::icons::{Glyph, Icon};
use crate::markdown::Markdown;
use crate::same::Same;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupPosition {
    Solo,
    First,
    Middle,
    Last,
}

impl GroupPosition {
    fn class(self) -> &'static str {
        match self {
            GroupPosition::Solo => "at-solo",
            GroupPosition::First => "at-first",
            GroupPosition::Middle => "at-middle",
            GroupPosition::Last => "at-last",
        }
    }
}

#[component]
pub fn ItemView(
    #[props(into)] item: Same<ConversationItem>,
    image_session: Option<String>,
    child_count: usize,
    expanded: bool,
    on_toggle_children: EventHandler<String>,
    group: GroupPosition,
    fresh: bool,
    on_act: Option<EventHandler<TurnAction>>,
) -> Element {
    let nested = if item.parent_tool_use_id.is_some() { "nested" } else { "" };
    let enter = if fresh { "enter" } else { "" };
    match &item.content {
        ConversationContent::User { text } => {
            rsx! {
                div { class: "item user {nested} {enter}",
                    UserImages { session_id: image_session, images: item.images.clone().unwrap_or_default(), count: item.image_count }
                    if let Some(files) = item.files.as_ref().filter(|files| !files.is_empty()) {
                        div { class: "user-files",
                            for (key, file) in with_keys(files, |file| file.path.clone()) {
                                span { key: "{key}", class: "chip file-chip",
                                    Icon { icon: if file.directory { Glyph(Folder) } else { Glyph(FileText) } }
                                    span { class: "file-chip-name", {attached_file_name(file)} }
                                }
                            }
                        }
                    }
                    for (index, snippet) in item.snippets.iter().flatten().enumerate() {
                        blockquote { key: "{index}", class: "snippet-card",
                            span { class: "snippet-head",
                                Icon { icon: Glyph(Quote), class_name: "small" }
                                {snippet.label.clone().unwrap_or_else(|| t!("Quote"))}
                            }
                            span { class: "snippet-text", "{snippet.text}" }
                        }
                    }
                    if !text.is_empty() {
                        div { class: "bubble", "{text}" }
                    }
                }
            }
        }
        ConversationContent::Assistant { text, is_streaming } => {
            let streaming = if *is_streaming { "streaming" } else { "" };
            rsx! {
                div { class: "item assistant {nested} {streaming}",
                    Markdown { text: text.clone() }
                }
            }
        }
        ConversationContent::Thinking { text, is_streaming } => rsx! { Thinking { text: text.clone(), streaming: *is_streaming, nested } },
        ConversationContent::Tool { call } if call.name == WRAP_UP_FULL_NAME => rsx! { TurnBox { call: call.clone(), nested, on_act } },
        ConversationContent::Tool { call } => rsx! {
            ToolRow { call: call.clone(), image_session, nested, group, child_count, expanded, on_toggle_children, seconds: item_duration(&item) }
        },
        ConversationContent::Notice { notice } => rsx! { NoticeLine { kind: notice.kind, text: notice.text.clone(), nested } },
        ConversationContent::Card { card } => card_view(card, nested),
    }
}

fn app_label(action: TurnAppAction) -> String {
    match action {
        TurnAppAction::Commit => t!("Commit"),
    }
}

#[component]
fn TurnBox(#[props(into)] call: Same<ToolCall>, nested: &'static str, on_act: Option<EventHandler<TurnAction>>) -> Element {
    let mut sent = use_signal(|| None::<usize>);
    if call.state == ToolCallState::Composing {
        return rsx! {
            div { class: "item working {nested}", role: "status",
                span { class: "spinner", "aria-hidden": "true" }
                span { class: "shimmer", {tc!("pwa", "Wrapping up…")} }
            }
        };
    }
    let Some(content) = wrap_up_content(&call.input) else { return rsx! {} };
    let blocked = if content.blocked == Some(true) { "blocked" } else { "" };
    let actions = on_act.filter(|_| !content.actions.is_empty()).map(|on_act| {
        let buttons = content.actions.iter().cloned().enumerate().map(|(index, action)| {
            let primary = if index == 0 { "btn-primary" } else { "" };
            let (label, is_app) = match &action {
                TurnAction::Reply { label, .. } => (label.clone(), false),
                TurnAction::App { action } => (app_label(*action), true),
            };
            rsx! {
                button {
                    key: "{index}", r#type: "button", class: "btn small {primary}",
                    "aria-disabled": sent().is_some().then_some("true"),
                    onclick: move |_| {
                        if sent.peek().is_some() {
                            return;
                        }
                        sent.set(Some(index));
                        on_act.call(action.clone());
                    },
                    if sent() == Some(index) {
                        Icon { icon: Glyph(Check), class_name: "bold" }
                    } else if is_app {
                        Icon { icon: Glyph(GitCommitHorizontal) }
                    }
                    "{label}"
                }
            }
        });
        rsx! { div { class: "wrapup-actions", {buttons} } }
    });
    rsx! {
        div { class: "item turn-box {nested}",
            section { class: "wrapup {blocked}", "aria-label": t!("Next step"),
                p { class: "wrapup-recap", "{content.recap}" }
                if let Some(ask) = &content.ask {
                    p { class: "wrapup-ask",
                        Icon { icon: Glyph(MessageCircleQuestion), class_name: "small" }
                        span { "{ask}" }
                    }
                }
                {actions}
            }
        }
    }
}

#[component]
fn Thinking(text: String, streaming: bool, nested: &'static str) -> Element {
    let mut open = use_signal(|| false);
    if jskit::text::trim(&text).is_empty() && !streaming {
        return rsx! {};
    }
    let shimmer = if streaming { "shimmer" } else { "" };
    rsx! {
        div { class: "item thinking {nested}",
            button { r#type: "button", class: "tool-head thinking-head", onclick: move |_| open.toggle(), "aria-expanded": "{open}",
                span { class: "tool-status", Icon { icon: Glyph(Brain) } }
                span { class: "tool-verb {shimmer}", if streaming { {t!("Thinking…")} } else { {t!("Thinking")} } }
                Icon { icon: Glyph(ChevronDown), class_name: "tool-chevron" }
            }
            if open() {
                div { class: "tool-body thinking-body", "{text}" }
            }
        }
    }
}

fn state_label(state: ToolCallState) -> String {
    match state {
        ToolCallState::Composing => t!("Preparing"),
        ToolCallState::Running => t!("Running"),
        ToolCallState::AwaitingDecision => t!("Awaiting decision"),
        ToolCallState::Succeeded => t!("Done"),
        ToolCallState::Failed => t!("Failed"),
    }
}

pub fn duration_label(seconds: Option<f64>) -> Option<String> {
    let seconds = seconds.filter(|seconds| *seconds >= 1.0)?;
    if seconds >= 60.0 {
        return Some(t!("{seconds}m {seconds2}s", seconds = (seconds / 60.0).floor() as i64, seconds2 = jskit::num::round(seconds % 60.0) as i64));
    }
    let shown = if seconds < 10.0 { jskit::num::to_fixed(seconds, 1) } else { jskit::num::to_string(jskit::num::round(seconds)) };
    Some(t!("{shown}s", shown = shown))
}

fn tool_status(state: ToolCallState) -> Element {
    match state {
        ToolCallState::Composing | ToolCallState::Running => rsx! { span { class: "spinner" } },
        ToolCallState::AwaitingDecision => rsx! { Icon { icon: Glyph(Hand) } },
        ToolCallState::Succeeded => rsx! { Icon { icon: Glyph(Check), class_name: "bold" } },
        ToolCallState::Failed => rsx! { Icon { icon: Glyph(X), class_name: "bold" } },
    }
}

fn is_code(body: ToolDisplayBody) -> bool {
    matches!(body, ToolDisplayBody::Shell | ToolDisplayBody::Read | ToolDisplayBody::Search | ToolDisplayBody::Diff)
}

fn output_text(text: &str) -> (String, usize) {
    let output = ToolPresentation::output(text, ToolPresentation::OUTPUT_LINES);
    let lines: Vec<String> = output.lines.iter().map(|line| line.iter().map(|span| span.text.as_str()).collect()).collect();
    (lines.join("\n"), output.omitted)
}

#[component]
fn ToolRow(
    #[props(into)] call: Same<ToolCall>,
    image_session: Option<String>,
    nested: &'static str,
    group: GroupPosition,
    child_count: usize,
    expanded: bool,
    on_toggle_children: EventHandler<String>,
    seconds: Option<f64>,
) -> Element {
    let mut open = use_signal(|| false);
    let state = call.state;
    let display = ToolCatalog::display(&call);
    let target = display.target.filter(|target| !target.is_empty());
    let progress = call.progress.as_ref().filter(|_| state == ToolCallState::Running).and_then(tool_progress_label);
    let duration = matches!(state, ToolCallState::Succeeded | ToolCallState::Failed).then(|| duration_label(seconds)).flatten();
    let code = if is_code(display.body) { "code" } else { "" };
    let label = format!("{} {} {}", display.verb, target.as_deref().unwrap_or_default(), state_label(state));
    let tool_use_id = call.tool_use_id.clone();
    rsx! {
        div { class: "item tool {nested} {group.class()}",
            button { r#type: "button", class: "tool-head", onclick: move |_| open.toggle(), "aria-expanded": "{open}", "aria-label": "{label}",
                span { class: "tool-status", "data-state": state.as_str(), {tool_status(state)} }
                span { class: "tool-verb", "{display.verb}" }
                if let Some(target) = &target {
                    span { class: "tool-target {code}", "{target}" }
                }
                if state == ToolCallState::AwaitingDecision {
                    span { class: "tool-waiting", {t!("Awaiting decision")} }
                }
                if let Some(badge) = &display.badge {
                    span { class: "tool-duration", "{badge}" }
                }
                if let Some(duration) = &duration {
                    span { class: "tool-duration", "{duration}" }
                }
                Icon { icon: Glyph(ChevronDown), class_name: "tool-chevron" }
            }
            if let Some(progress) = &progress {
                p { class: "tool-note", span { class: "shimmer", "{progress}" } }
            }
            if child_count > 0 {
                button { r#type: "button", class: "tool-children", onclick: move |_| on_toggle_children.call(tool_use_id.clone()), "aria-expanded": "{expanded}",
                    Icon { icon: Glyph(ChevronDown), class_name: "tool-chevron" }
                    if expanded {
                        {t!("Hide subagent history")}
                    } else {
                        {t!("Show subagent history ({childCount, plural, one {# item} other {# items}})", childCount = child_count as i64)}
                    }
                }
            }
            if open() {
                ToolBody { call: call.clone(), body: display.body, image_session }
            }
        }
    }
}

pub fn diff_text(line: &DiffLine) -> String {
    let mark = match line.kind {
        DiffLineKind::Added => "+ ",
        DiffLineKind::Removed => "− ",
        DiffLineKind::Gap => "⋯ ",
        DiffLineKind::Context => "  ",
    };
    format!("{mark}{}", line.text)
}

#[component]
fn ToolBody(call: Same<ToolCall>, body: ToolDisplayBody, image_session: Option<String>) -> Element {
    let command = (body == ToolDisplayBody::Shell).then(|| ToolPresentation::command(&call.input, call.facts.as_ref())).flatten();
    let diff = if command.is_none() { ToolCatalog::diff_lines(&call) } else { None };
    let failed = call.state == ToolCallState::Failed;
    let failed_class = if failed { "failed" } else { "" };
    let output = call.result.as_deref().map(output_text);
    let source = if let Some(command) = command {
        rsx! {
            div { class: "tool-label", {t!("Command")} }
            pre { class: "tool-pre", "$ {command}" }
        }
    } else if let Some(diff) = diff {
        rsx! {
            div { class: "tool-label", {t!("Changed lines")} }
            pre { class: "tool-pre diff",
                for line in diff {
                    span { key: "{line.id}", class: "diff-line {line.kind.as_str()}", "{diff_text(&line)}\n" }
                }
            }
        }
    } else {
        rsx! {
            div { class: "tool-label", {t!("Input")} }
            pre { class: "tool-pre", {pretty_json(&call.input)} }
        }
    };
    rsx! {
        div { class: "tool-body",
            {source}
            if let Some((text, omitted)) = output {
                div { class: "tool-label", if failed { {t!("Output · failed")} } else { {t!("Output")} } }
                pre { class: "tool-pre {failed_class}", if text.is_empty() { {t!("(empty output)")} } else { "{text}" } }
                if omitted > 0 {
                    p { class: "tool-label",
                        {t!("Too long, showing the start only · {omitted, plural, one {# more line} other {# more lines}}", omitted = omitted as i64)}
                    }
                }
            }
            if let Some(images) = call.result_images.as_ref().filter(|images| !images.is_empty()) {
                div { class: "tool-images",
                    for image in images.clone() {
                        SessionImage { key: "{image.id}", session_id: image_session.clone(), image, alt: t!("Tool result image") }
                    }
                }
            }
        }
    }
}

fn notice_icon(kind: NoticeKind) -> Glyph {
    match kind {
        NoticeKind::Interrupted | NoticeKind::Denied => Glyph(Ban),
        NoticeKind::Compacted => Glyph(Layers),
        NoticeKind::Ended => Glyph(Power),
        NoticeKind::TurnStats => Glyph(Clock),
        NoticeKind::Warning => Glyph(TriangleAlert),
        NoticeKind::Error => Glyph(CircleAlert),
        NoticeKind::Info => Glyph(Info),
    }
}

#[component]
fn NoticeLine(kind: NoticeKind, text: String, nested: &'static str) -> Element {
    if kind == NoticeKind::Error {
        return rsx! {
            div { class: "item notice error {nested}", role: "alert",
                div { class: "callout danger",
                    Icon { icon: notice_icon(kind) }
                    span { class: "callout-text", "{text}" }
                }
            }
        };
    }
    rsx! {
        div { class: "item notice {kind.as_str()} {nested}",
            span { class: "notice-line",
                Icon { icon: notice_icon(kind), class_name: "small" }
                span { "{text}" }
            }
        }
    }
}

pub fn card_body(card: &CommandCard) -> String {
    let text = card_text(card);
    let body = text.split_once('\n').map_or("", |(_, body)| body);
    jskit::text::trim(body).to_owned()
}

fn card_view(card: &CommandCard, nested: &str) -> Element {
    let body = card_body(card);
    let title = match &card.summary {
        Some(summary) => format!("{} · {summary}", card.title),
        None => card.title.clone(),
    };
    rsx! {
        div { class: "item card {nested}",
            section { class: "wrapup", "aria-label": "{card.title}",
                p { class: "wrapup-ask", span { "{title}" } }
                if card.loading == Some(true) {
                    p { class: "wrapup-recap",
                        span { class: "spinner", "aria-hidden": "true" }
                        " "
                        {tc!("pwa", "Loading…")}
                    }
                }
                if !body.is_empty() {
                    p { class: "wrapup-recap card-text", "{body}" }
                } else if let Some(empty) = &card.empty {
                    p { class: "wrapup-recap", "{empty}" }
                }
            }
        }
    }
}

const CACHE_LIMIT: usize = 120;

type Loading = Shared<LocalBoxFuture<'static, Option<String>>>;

thread_local! {
    static IMAGES: RefCell<IndexMap<String, Loading>> = RefCell::default();
}

fn load_image(intent: SessionIntents, session_id: &str, image_id: &str) -> Loading {
    let key = format!("{session_id}:{image_id}");
    if let Some(known) = IMAGES.with_borrow(|images| images.get(&key).cloned()) {
        return known;
    }
    let reply = intent.call::<intents::SessionImage>(SessionImageArgs { id: session_id.to_owned(), image_id: image_id.to_owned() });
    let loading = async move { reply.await.ok().flatten().map(|wire| format!("data:{};base64,{}", wire.media_type, wire.data)) }.boxed_local().shared();
    IMAGES.with_borrow_mut(|images| {
        if images.len() >= CACHE_LIMIT {
            images.shift_remove_index(0);
        }
        images.insert(key, loading.clone());
    });
    loading
}

fn file_chip(text: String) -> Element {
    rsx! { span { class: "chip file-chip", span { class: "file-chip-name", "{text}" } } }
}

#[component]
fn UserImages(session_id: Option<String>, images: Vec<ImageRef>, count: i64) -> Element {
    let Some(session_id) = session_id.filter(|_| !images.is_empty()) else {
        return if count > 0 {
            file_chip(t!("{count, plural, one {# image} other {# images}}", count = count))
        } else {
            rsx! {}
        };
    };
    let count = images.len().min(3);
    rsx! {
        div { class: "user-images count-{count}",
            for image in images {
                SessionImage { key: "{image.id}", session_id: Some(session_id.clone()), image, alt: t!("Attached image") }
            }
        }
    }
}

#[component]
fn SessionImage(session_id: Option<String>, image: ImageRef, alt: String) -> Element {
    match session_id {
        None => file_chip(t!("Images from past conversations aren't shown")),
        Some(session_id) => rsx! { FetchedImage { session_id, image, alt } },
    }
}

#[component]
fn FetchedImage(session_id: String, image: ImageRef, alt: String) -> Element {
    let intent = use_session_intent();
    let mut source = use_signal(|| None::<Option<String>>);
    use_layout((session_id.clone(), image.id.clone()), move || {
        let loading = load_image(intent, &session_id, &image.id);
        let task = spawn(async move { source.set(Some(loading.await)) });
        move || task.cancel()
    });
    match source() {
        None => rsx! { span { class: "image-pending", "aria-label": t!("Loading image") } },
        Some(None) => file_chip(t!("This image is no longer kept")),
        Some(Some(source)) => rsx! { img { src: "{source}", alt: "{alt}", loading: "lazy" } },
    }
}
