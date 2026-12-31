use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures::future::LocalBoxFuture;
use shared_protocol::{McpApprovalChoice, SessionAnswer, SessionAnswerArgs, SessionMcpApprovalArgs, SessionPermissionAnswer, SessionRespondArgs, intents};
use shared_session::{
    ElicitationAction, ElicitationField, ElicitationFieldType, ElicitationMode, ElicitationRequest, FieldValue, PendingInteraction, PermissionPending,
    PermissionRequest, PermissionWant, ToolCatalog, ToolKind, ToolPresentation, field_initial_value, jobj, option_of,
};
use ui_base::icons::{Check, ChevronDown, ClipboardList, ExternalLink, Info, KeyRound, MessageCircleQuestion, Plug, Send, TriangleAlert};
use ui_base::prelude::*;
use ui_session::{pretty_json, use_session_intent};
use web_sys::{ScrollBehavior, ScrollIntoViewOptions, ScrollLogicalPosition};

use super::icons::{Glyph, Icon, tool_icon};
use super::items::diff_text;
use crate::hooks::then;
use crate::markdown::Markdown;

const LEAVE_MS: u32 = 150;
const GHOST_MS: u32 = 4_000;
const RELEASE_MS: u32 = 8_000;
const GHOST_CARDS: usize = 2;
const DETAIL_LINES: usize = 120;
const DETAIL_CHARS: usize = 120;

thread_local! {
    static ANSWERED: RefCell<HashSet<String>> = RefCell::default();
}

fn is_answered(request_id: &str) -> bool {
    ANSWERED.with_borrow(|answered| answered.contains(request_id))
}

fn mark_answered(request_id: &str) {
    ANSWERED.with_borrow_mut(|answered| answered.insert(request_id.to_owned()));
}

fn forget_answered(request_id: &str) {
    ANSWERED.with_borrow_mut(|answered| answered.remove(request_id));
}

#[derive(Clone, PartialEq)]
struct Handled {
    request_id: String,
    title: String,
}

#[component]
pub fn PendingStack(session_id: String, pending: Vec<Rc<PendingInteraction>>, focus_card: Option<String>) -> Element {
    let mut ghosts = use_signal(Vec::<Handled>::new);
    let mut leaving = use_signal(Vec::<Rc<PendingInteraction>>::new);
    let previous = use_hook(|| Rc::new(RefCell::new(pending.clone())));
    let now = pending.clone();
    use_layout(pending.clone(), move || {
        let before = previous.replace(now.clone());
        let gone = before.into_iter().filter(|item| now.iter().all(|kept| kept.request_id() != item.request_id()));
        let (ours, theirs): (Vec<_>, Vec<_>) = gone.partition(|item| is_answered(item.request_id()));
        ours.iter().for_each(|item| forget_answered(item.request_id()));
        if !ours.is_empty() {
            leaving.write().extend(ours.iter().cloned());
            after(LEAVE_MS, move || leaving.write().retain(|item| !ours.iter().any(|left| Rc::ptr_eq(left, item))));
        }
        if !theirs.is_empty() {
            ghosts.write().extend(theirs.iter().map(|item| Handled { request_id: item.request_id().to_owned(), title: card_title(item) }));
            after(GHOST_MS, move || ghosts.write().retain(|ghost| !theirs.iter().any(|item| item.request_id() == ghost.request_id)));
        }
    });

    if pending.is_empty() && ghosts.read().is_empty() && leaving.read().is_empty() {
        return rsx! {};
    }
    let focused = pending.iter().position(|item| focus_card.as_deref() == Some(item.request_id()));
    let mut waiting = pending;
    if let Some(index) = focused {
        let card = waiting.remove(index);
        waiting.insert(0, card);
    }
    let rest = waiting.split_off(waiting.len().min(1));
    rsx! {
        div { class: "pending-stack",
            for ghost in ghosts() {
                div { key: "{ghost.request_id}", class: "handled-card enter", role: "status",
                    Icon { icon: Glyph(Check), class_name: "bold" }
                    span { "{ghost.title}", {t!(" · handled elsewhere")} }
                }
            }
            for item in leaving() {
                PendingCard { key: "{item.request_id()}", session_id: session_id.clone(), pending: item, focused: false, leaving: true }
            }
            if !waiting.is_empty() {
                div { class: "card-stack", "data-depth": "{rest.len().min(GHOST_CARDS)}",
                    for (index, item) in rest.iter().take(GHOST_CARDS).enumerate() {
                        div { key: "{item.request_id()}", "aria-hidden": "true", class: "card-ghost", style: "--depth: {index + 1};" }
                    }
                    for first in waiting {
                        PendingCard {
                            key: "{first.request_id()}",
                            session_id: session_id.clone(), focused: focus_card.as_deref() == Some(first.request_id()), leaving: false, pending: first,
                        }
                    }
                }
            }
            if !rest.is_empty() {
                p { class: "card-queue", {t!("{restCount, plural, one {# more request} other {# more requests}} waiting.", restCount = rest.len() as i64)} }
            }
        }
    }
}

fn guard_of(request: &PermissionRequest) -> Option<&str> {
    request.guard_reason.as_deref().filter(|reason| !reason.is_empty())
}

pub fn card_title(pending: &PendingInteraction) -> String {
    match pending {
        PendingInteraction::Permission(PermissionPending { request, .. }) => {
            if guard_of(request).is_some() {
                return t!("Confirm before sending out");
            }
            if request.kind == Some(ToolKind::SwitchMode) {
                return t!("Approve plan");
            }
            t!("Permission request: {verb}", verb = ToolCatalog::request_head(request).verb)
        }
        PendingInteraction::Elicitation { elicitation, .. } if elicitation.mode == ElicitationMode::Url => t!("Confirm in browser"),
        PendingInteraction::Elicitation { .. } => t!("Question"),
        PendingInteraction::McpApproval { .. } => t!("Project MCP server"),
    }
}

fn card_icon(pending: &PendingInteraction) -> Glyph {
    match pending {
        PendingInteraction::Permission(PermissionPending { request, .. }) => {
            if guard_of(request).is_some() {
                return Glyph(Send);
            }
            if request.kind == Some(ToolKind::SwitchMode) {
                return Glyph(ClipboardList);
            }
            Glyph(tool_icon(&request.tool_name, request.kind, false))
        }
        PendingInteraction::Elicitation { elicitation, .. } if elicitation.mode == ElicitationMode::Url => Glyph(KeyRound),
        PendingInteraction::Elicitation { .. } => Glyph(MessageCircleQuestion),
        PendingInteraction::McpApproval { .. } => Glyph(Plug),
    }
}

fn card_kind(pending: &PendingInteraction) -> &'static str {
    match pending {
        PendingInteraction::Permission(_) => "kind-permission",
        PendingInteraction::Elicitation { .. } => "kind-elicitation",
        PendingInteraction::McpApproval { .. } => "kind-mcpApproval",
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Responder {
    respond: EventHandler<SessionPermissionAnswer>,
    reply: EventHandler<SessionAnswer>,
    mcp: EventHandler<McpApprovalChoice>,
    busy: Signal<bool>,
    error: Signal<Option<String>>,
}

fn use_responder(session_id: &str, request_id: &str) -> Responder {
    let intent = use_session_intent();
    let (mut busy, mut error) = (use_signal(|| false), use_signal(|| None::<String>));
    let (id, request_id) = (session_id.to_owned(), request_id.to_owned());
    let key = format!("session.respond:{request_id}");
    let run = {
        let request_id = request_id.clone();
        use_callback(move |answer: Answering| {
            mark_answered(&request_id);
            busy.set(true);
            error.set(None);
            let request_id = request_id.clone();
            let sending = async move {
                let answered = answer.0.await;
                if answered.is_err() {
                    forget_answered(&request_id);
                }
                answered
            };
            then(sending, move |answered| match answered {
                Ok(()) => after(RELEASE_MS, move || busy.set(false)),
                Err(failure) => {
                    busy.set(false);
                    error.set(Some(error_message(failure)));
                }
            });
        })
    };
    let respond = {
        let (id, request_id, key) = (id.clone(), request_id.clone(), key.clone());
        use_callback(move |answer| {
            let args = SessionRespondArgs { id: id.clone(), request_id: request_id.clone(), answer };
            run.call(Answering(intent.call_keyed::<intents::SessionRespond>(args, &key)));
        })
    };
    let reply = {
        let (id, request_id, key) = (id.clone(), request_id.clone(), key.clone());
        use_callback(move |answer| {
            let args = SessionAnswerArgs { id: id.clone(), request_id: request_id.clone(), answer };
            run.call(Answering(intent.call_keyed::<intents::SessionAnswer>(args, &key)));
        })
    };
    let mcp = use_callback(move |choice| {
        let args = SessionMcpApprovalArgs { id: id.clone(), request_id: request_id.clone(), choice };
        run.call(Answering(intent.call_keyed::<intents::SessionMcpApproval>(args, &key)));
    });
    Responder { respond, reply, mcp, busy, error }
}

struct Answering(LocalBoxFuture<'static, Result<()>>);

#[component]
fn PendingCard(session_id: String, pending: Rc<PendingInteraction>, focused: bool, leaving: bool) -> Element {
    let card = use_element();
    let title_id = use_id();
    let responder = use_responder(&session_id, pending.request_id());
    let busy = (responder.busy)();
    let error = (responder.error)();
    use_layout(focused, move || {
        if let Some(card) = card.element().filter(|_| focused) {
            let options = ScrollIntoViewOptions::new();
            options.set_block(ScrollLogicalPosition::Nearest);
            options.set_behavior(ScrollBehavior::Smooth);
            card.scroll_into_view_with_scroll_into_view_options(&options);
        }
    });
    let focused = if focused { "focused" } else { "" };
    let motion = if leaving { "leaving" } else { "enter" };
    let body = match &*pending {
        PendingInteraction::Permission(PermissionPending { request, .. }) => rsx! { PermissionCard { request: request.clone(), responder } },
        PendingInteraction::Elicitation { elicitation, fields, .. } => {
            rsx! { ElicitationCard { elicitation: elicitation.clone(), fields: fields.clone(), responder } }
        }
        PendingInteraction::McpApproval { server, .. } => mcp_approval_card(server, responder),
    };
    rsx! {
        section {
            onmounted: card.mount(),
            class: "ask-card {card_kind(&pending)} {focused} {motion}",
            "aria-labelledby": "{title_id}",
            "aria-busy": "{busy}",
            "inert": (busy || leaving).then_some(""),
            header { class: "ask-card-head",
                Icon { icon: card_icon(&pending), class_name: "ask-card-icon" }
                h2 { id: "{title_id}", class: "ask-card-title", {card_title(&pending)} }
                span { class: "spacer" }
                if busy {
                    span { class: "spinner ask-card-busy", role: "status", "aria-label": t!("Sending answer") }
                }
            }
            {body}
            if let Some(error) = error {
                p { class: "ask-error", role: "alert", "{error}" }
            }
        }
    }
}

#[component]
fn ReplyBox(label: String, hint: String, value: String, on_change: EventHandler<String>, #[props(default = 2)] rows: u32, children: Element) -> Element {
    let id = use_id();
    let field = use_element();
    use_mount(move || field.focus());
    rsx! {
        div { class: "reply-box",
            label { class: "reply-label", r#for: "{id}", "{label}" }
            textarea {
                onmounted: field.mount(),
                id: "{id}", class: "field-input", value: "{value}", oninput: move |event| on_change.call(event.value()), rows: "{rows}",
                "aria-describedby": "{id}-hint",
            }
            p { id: "{id}-hint", class: "ask-hint", "{hint}" }
            div { class: "ask-actions", {children} }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionDetail {
    pub summary: Option<String>,
    pub mono: bool,
    pub raw: Option<String>,
}

pub fn permission_detail(request: &PermissionRequest) -> PermissionDetail {
    if let Some(command) = ToolPresentation::command(&request.input, request.facts.as_ref()) {
        return PermissionDetail { summary: Some(format!("$ {command}")), mono: true, raw: None };
    }
    let raw = match ToolPresentation::diff(request.diffs.as_deref(), ToolPresentation::DIFF_LINES) {
        Some(diff) => Some(diff.iter().take(DETAIL_LINES).map(diff_text).collect::<Vec<_>>().join("\n")),
        None => jobj(&request.input).filter(|object| !object.is_empty()).map(|_| pretty_json(&request.input)),
    };
    let head = ToolCatalog::request_head(request);
    let summary = head.target.or_else(|| ToolPresentation::summary(&request.tool_name, &request.input, request.facts.as_ref()));
    PermissionDetail { summary, mono: false, raw }
}

fn deny(feedback: &str) -> SessionPermissionAnswer {
    let feedback = jskit::text::trim(feedback);
    SessionPermissionAnswer::Deny { feedback: (!feedback.is_empty()).then(|| feedback.to_owned()) }
}

#[component]
fn PermissionCard(request: PermissionRequest, responder: Responder) -> Element {
    let mut open = use_signal(|| false);
    let mut reason_open = use_signal(|| false);
    let mut reason = use_signal(String::new);
    let respond = responder.respond;
    let is_plan = request.kind == Some(ToolKind::SwitchMode);
    let allowed = option_of(&request.options, PermissionWant::Allow);
    let rejected = option_of(&request.options, PermissionWant::Reject);
    let is_main = |option| [allowed, rejected].into_iter().flatten().any(|main| std::ptr::eq(main, option));
    let extras: Vec<_> = request.options.iter().filter(|option| !is_main(*option)).cloned().collect();
    let can_allow = allowed.is_some();
    let plan = is_plan.then(|| ToolPresentation::summary(&request.tool_name, &request.input, request.facts.as_ref())).flatten();
    let detail = permission_detail(&request);
    let expandable = detail.raw.is_some() || detail.summary.as_deref().is_some_and(|summary| jskit::text::len(summary) > DETAIL_CHARS);
    let mono = if detail.mono { "mono" } else { "" };
    let layout = if extras.len() > 1 { "stacked" } else { "split" };
    rsx! {
        if let Some(guard) = guard_of(&request) {
            p { class: "ask-reason",
                Icon { icon: Glyph(TriangleAlert), class_name: "small" }
                span { "{guard}" }
            }
        }
        if let Some(plan) = plan {
            div { class: "ask-well plan", Markdown { text: plan } }
        } else if let Some(summary) = &detail.summary {
            button { r#type: "button", class: "ask-summary", onclick: move |_| open.toggle(), "aria-expanded": "{open}", disabled: !expandable,
                span { class: "ask-summary-text {mono}", "{summary}" }
                if expandable {
                    Icon { icon: Glyph(ChevronDown), class_name: "disclosure down" }
                }
            }
            if let Some(raw) = detail.raw.as_ref().filter(|_| open()) {
                pre { class: "ask-raw", "{raw}" }
            }
        }
        if reason_open() {
            ReplyBox {
                label: t!("Message to the agent"),
                hint: t!("If you write something, the agent gets it and looks for another way. If you leave it empty, only that call is blocked."),
                value: reason(), on_change: move |text| reason.set(text),
                button { r#type: "button", class: "btn btn-ghost", onclick: move |_| reason_open.set(false), {tc!("pwa", "Back")} }
                span { class: "spacer" }
                button { r#type: "button", class: "btn btn-primary", onclick: move |_| respond.call(deny(&reason.peek())),
                    if jskit::text::trim(&reason.read()).is_empty() { {t!("Deny")} } else { {t!("Deny with this reason")} }
                }
            }
        } else {
            div { class: "ask-actions {layout}",
                div { class: "action-pair",
                    button { r#type: "button", class: "btn", onclick: move |_| respond.call(deny("")),
                        if is_plan { {t!("Keep planning")} } else { {t!("Deny")} }
                    }
                    button { r#type: "button", class: "btn btn-ghost", onclick: move |_| reason_open.set(true), {t!("Deny with a reason")} }
                }
                div { class: "action-pair decide",
                    for (key, option) in with_keys(extras, |option| option.option_id.clone()) {
                        button {
                            key: "{key}", r#type: "button", class: "btn",
                            onclick: move |_| respond.call(SessionPermissionAnswer::Option { option_id: option.option_id.clone() }),
                            "{option.name}"
                        }
                    }
                    if can_allow {
                        button { r#type: "button", class: "btn btn-primary", onclick: move |_| respond.call(SessionPermissionAnswer::Allow),
                            if is_plan { {t!("Approve and continue")} } else { {t!("Allow")} }
                        }
                    }
                }
            }
        }
    }
}

const MULTI_SEPARATOR: &str = ", ";

fn text_of(value: &FieldValue) -> String {
    match value {
        FieldValue::Text(text) => text.clone(),
        FieldValue::Flag(flag) => flag.to_string(),
    }
}

fn picked_values(value: &FieldValue) -> Vec<String> {
    match value {
        FieldValue::Text(text) if !text.is_empty() => text.split(MULTI_SEPARATOR).map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

pub fn toggled_value(field: &ElicitationField, current: &FieldValue, choice: &str, checked: bool) -> FieldValue {
    if field.multiple != Some(true) {
        return FieldValue::Text(choice.to_owned());
    }
    let mut picked = picked_values(current);
    picked.retain(|value| value != choice);
    if checked {
        picked.push(choice.to_owned());
    }
    let kept = field.choices.iter().flatten().map(|option| option.value.as_str()).filter(|value| picked.iter().any(|picked| picked == value));
    FieldValue::Text(kept.collect::<Vec<_>>().join(MULTI_SEPARATOR))
}

pub fn is_https(url: &str) -> bool {
    url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
}

#[component]
fn ElicitationCard(elicitation: ElicitationRequest, fields: Vec<ElicitationField>, responder: Responder) -> Element {
    let values = use_signal(|| fields.iter().map(|field| (field.name.clone(), field_initial_value(field))).collect::<HashMap<_, _>>());
    let name = use_id();
    let reply = responder.reply;
    let is_url = elicitation.mode == ElicitationMode::Url;
    let url = elicitation.url.clone();
    let safe_url = url.clone().filter(|url| is_https(url));
    let is_safe = safe_url.is_some();
    let sent: Rc<Vec<ElicitationField>> = Rc::new(fields.clone());
    let rows = (!is_url).then(|| {
        let rows = fields.into_iter().enumerate().map(|(index, field)| {
            rsx! { FieldRow { key: "{index}:{field.name}", group: "{name}-{index}", field, values } }
        });
        rsx! { {rows} }
    });
    rsx! {
        if !elicitation.message.is_empty() {
            p { class: "ask-question", "{elicitation.message}" }
        }
        if is_url {
            p { class: "ask-reason",
                Icon { icon: if is_safe { Glyph(ExternalLink) } else { Glyph(TriangleAlert) }, class_name: "small" }
                span { style: "word-break: break-all;", {url.unwrap_or_else(|| t!("No address"))} }
            }
        }
        {rows}
        div { class: "ask-actions",
            button { r#type: "button", class: "btn btn-ghost", onclick: move |_| reply.call(answer(ElicitationAction::Cancel)), {t!("Close")} }
            span { class: "spacer" }
            button { r#type: "button", class: "btn", onclick: move |_| reply.call(answer(ElicitationAction::Decline)), {t!("Decline")} }
            if is_url {
                a {
                    class: "btn btn-primary", href: safe_url, target: "_blank", rel: "noopener noreferrer", "aria-disabled": (!is_safe).then_some("true"),
                    onclick: move |event| {
                        if is_safe {
                            reply.call(answer(ElicitationAction::Accept));
                        } else {
                            event.prevent_default();
                        }
                    },
                    {t!("Open in browser")}
                }
            } else {
                button {
                    r#type: "button", class: "btn btn-primary",
                    onclick: move |_| {
                        let values = sent.iter().map(|field| (field.name.clone(), value_of(&values.peek(), field))).collect();
                        reply.call(SessionAnswer { action: ElicitationAction::Accept, values: Some(values) });
                    },
                    {t!("Send")}
                }
            }
        }
        if is_url && !is_safe {
            p { class: "ask-hint", {t!("It isn't an https address, so it won't open.")} }
        }
    }
}

fn answer(action: ElicitationAction) -> SessionAnswer {
    SessionAnswer { action, values: None }
}

fn value_of(values: &HashMap<String, FieldValue>, field: &ElicitationField) -> FieldValue {
    values.get(&field.name).cloned().unwrap_or_else(|| field_initial_value(field))
}

#[component]
fn FieldRow(field: ElicitationField, group: String, values: Signal<HashMap<String, FieldValue>>) -> Element {
    let mut values = values;
    let value = value_of(&values.read(), &field);
    let required = if field.required { t!(" · required") } else { String::new() };
    let label = format!("{}{required}", field.title);
    let set = {
        let name = field.name.clone();
        use_callback(move |value: FieldValue| {
            values.write().insert(name.clone(), value);
        })
    };
    let hint = field.description.clone();
    let Some(choices) = field.choices.clone() else {
        let is_switch = field.r#type == ElicitationFieldType::Boolean;
        let switch_class = if is_switch { "switch-field" } else { "" };
        let input_mode = match field.r#type {
            ElicitationFieldType::Number => Some("decimal"),
            ElicitationFieldType::Integer => Some("numeric"),
            _ => None,
        };
        return rsx! {
            label { class: "ask-field {switch_class}",
                span { class: "ask-field-label", "{label}" }
                if is_switch {
                    input {
                        r#type: "checkbox", role: "switch", class: "switch", checked: value == FieldValue::Flag(true),
                        onchange: move |event| set.call(FieldValue::Flag(event.checked())),
                    }
                } else {
                    input {
                        class: "field-input", r#type: "text", inputmode: input_mode, value: text_of(&value),
                        oninput: move |event| set.call(FieldValue::Text(event.value())),
                    }
                }
                if let Some(hint) = &hint {
                    small { class: "ask-hint", "{hint}" }
                }
            }
        };
    };
    let is_multiple = field.multiple == Some(true);
    let picked = if is_multiple { picked_values(&value) } else { vec![text_of(&value)] };
    let options = choices.into_iter().enumerate().map(|(index, choice)| {
        let (field, chosen) = (field.clone(), choice.value.clone());
        rsx! {
            label { key: "{index}:{choice.value}", class: "option",
                input {
                    r#type: if is_multiple { "checkbox" } else { "radio" }, class: "check", name: "{group}", value: "{choice.value}",
                    checked: picked.contains(&choice.value),
                    onchange: move |event| {
                        let next = toggled_value(&field, &value_of(&values.peek(), &field), &chosen, event.checked());
                        set.call(next);
                    },
                }
                span { class: "option-text",
                    span { class: "option-label", "{choice.label}" }
                    if let Some(detail) = choice.description.as_ref().filter(|detail| !detail.is_empty()) {
                        span { class: "option-detail", "{detail}" }
                    }
                }
            }
        }
    });
    rsx! {
        fieldset { class: "question-set",
            legend { class: "question-legend", span { class: "question-text", "{label}" } }
            if let Some(hint) = &hint {
                p { class: "ask-hint", "{hint}" }
            }
            if is_multiple {
                p { class: "ask-hint", {tc!("pwa", "You can choose more than one")} }
            }
            div { class: "options", {options} }
        }
    }
}

fn mcp_approval_card(server: &str, responder: Responder) -> Element {
    let mcp = responder.mcp;
    rsx! {
        p { class: "ask-question",
            strong { "{server}" }
            {t!(" is an MCP server declared in this folder's settings (.mcp.json and similar).")}
        }
        p { class: "ask-hint",
            Icon { icon: Glyph(Info), class_name: "small" }
            " "
            {t!("Your choice is saved in this folder's local settings and applies from the next session.")}
        }
        div { class: "ask-actions stacked",
            button { r#type: "button", class: "btn btn-primary", onclick: move |_| mcp.call(McpApprovalChoice::Use), {t!("Use this server")} }
            button { r#type: "button", class: "btn", onclick: move |_| mcp.call(McpApprovalChoice::UseAll), {t!("Use all servers in this folder")} }
            button { r#type: "button", class: "btn btn-ghost", onclick: move |_| mcp.call(McpApprovalChoice::Reject), {t!("Don't use")} }
        }
    }
}
