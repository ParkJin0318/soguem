use std::rc::Rc;

use indexmap::IndexMap;
use jskit::re;
use jskit::regex::RegexExt;
use shared_protocol::{McpApprovalChoice, SessionAnswer, SessionAnswerArgs, SessionMcpApprovalArgs, SessionPermissionAnswer, SessionRespondArgs, intents};
use shared_session::{
    DiffLine, DiffLineKind, ElicitationAction, ElicitationField, ElicitationFieldType, ElicitationMode, ElicitationRequest, FieldValue, PendingInteraction,
    PermissionOption, PermissionOptionKind, PermissionPending, PermissionWant, ToolCatalog, ToolPresentation, field_initial_value, jobj, option_of,
};
use ui_base::prelude::*;
use ui_kit::icons::{Check, ClipboardList, ExternalLink, Hand, KeyRound, MessageCircleQuestion, Plug, Send, TriangleAlert};
use ui_kit::ui::{Card as SurfaceCard, Item, ItemAlign, ItemDensity, Kbd, Text, TextType, TextWeight};
use ui_kit::{Button, ButtonVariant, CodeSource, Field, InlineError, LinkPress, Markdown, Shortcut, Size, TextField, Toggle};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::code::CodeText;
use crate::composer_state::composer_state;
use crate::links::use_in_app_links;
use crate::local::pretty_json;
use crate::tool_rows::render_code;
use crate::use_session::use_session_intent;

const QUEUE_GHOSTS: usize = 2;

#[derive(Props, Clone)]
pub struct InteractionDockProps {
    pub session_id: String,
    pub pending: Vec<Rc<PendingInteraction>>,
    pub active: bool,
}

impl PartialEq for InteractionDockProps {
    fn eq(&self, other: &Self) -> bool {
        self.session_id == other.session_id
            && self.active == other.active
            && self.pending.len() == other.pending.len()
            && self.pending.iter().zip(&other.pending).all(|(left, right)| Rc::ptr_eq(left, right))
    }
}

#[component]
pub fn InteractionDock(props: InteractionDockProps) -> Element {
    let InteractionDockProps { session_id, pending, active } = props;
    let first = pending.first().cloned();
    let initial = use_hook(|| first.as_ref().map(|first| first.request_id().to_owned()));
    let waiting = pending.len().saturating_sub(1);
    rsx! {
        for first in first {
            div {
                key: "{first.request_id()}",
                class: if initial.as_deref() == Some(first.request_id()) { "ss-dock" } else { "ss-dock animate-msg-in motion-reduce:animate-none" },
                div { class: "ss-card-stack",
                    for index in 0..waiting.min(QUEUE_GHOSTS) {
                        div { "aria-hidden": "true", class: "ss-card-ghost", style: "--depth:{index + 1}" }
                    }
                    {card(&session_id, &first, active)}
                }
                if waiting > 0 {
                    div { class: "caption ss-card-queue", {t!("{pendingCount} more waiting.", pendingCount = waiting as i64)} }
                }
            }
        }
    }
}

fn card(session_id: &str, pending: &PendingInteraction, active: bool) -> Element {
    let session_id = session_id.to_owned();
    match pending.clone() {
        PendingInteraction::Permission(pending) => rsx! { PermissionCard { session_id, pending, active } },
        PendingInteraction::Elicitation { request_id, elicitation, fields } => rsx! { ElicitationCard { session_id, request_id, elicitation, fields, active } },
        PendingInteraction::McpApproval { request_id, server } => rsx! { McpApprovalCard { session_id, request_id, server, active } },
    }
}

#[allow(non_snake_case)]
fn frame(Icon: LucideIcon, title: String, children: Element) -> Element {
    rsx! {
        SurfaceCard { class: "ss-card", padding: 4, role: "group", "aria-label": title.clone(),
            div { class: "ss-card-head",
                span { class: "ss-card-icon", Icon { size: 16.0 } }
                Text { r#type: TextType::Label, weight: TextWeight::Semibold, "{title}" }
                span { class: "spacer" }
            }
            {children}
        }
    }
}

fn take_feedback(session_id: &str) -> Option<String> {
    let composer = composer_state(session_id);
    let draft = composer.draft();
    let text = jskit::text::trim(&draft);
    if text.is_empty() {
        return None;
    }
    composer.set_draft("");
    Some(text.to_owned())
}

#[derive(Clone, Copy)]
struct Sending {
    busy: Signal<bool>,
    error: Signal<Option<String>>,
    rest: Timer,
}

impl Sending {
    fn run(mut self, reply: futures::future::LocalBoxFuture<'static, Result<()>>, rest_ms: u32) {
        self.busy.set(true);
        self.error.set(None);
        spawn(async move {
            match reply.await {
                Ok(()) => {
                    let mut busy = self.busy;
                    self.rest.set(rest_ms, move || busy.set(false));
                }
                Err(failure) => {
                    self.busy.set(false);
                    self.error.set(Some(error_message(failure)));
                }
            }
        });
    }

    fn failure(self) -> Element {
        let error = (self.error)();
        rsx! {
            if let Some(message) = error {
                InlineError { message }
            }
        }
    }
}

fn use_sending() -> Sending {
    Sending { busy: use_signal(|| false), error: use_signal(|| None), rest: use_timer() }
}

#[derive(Clone, Copy, Default)]
struct CardKeys {
    primary: Option<Callback<()>>,
    always: Option<Callback<()>>,
    deny: Option<Callback<()>>,
}

fn use_card_keys(active: bool, keys: CardKeys) {
    let focused = use_pane_focused();
    use_listener_when(active && focused, Target::Window, "keydown", ListenerOptions::default(), move |event| {
        let Some(event) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if event.default_prevented() || event.is_composing() {
            return;
        }
        let bare = !event.meta_key() && !event.ctrl_key() && !event.alt_key() && !event.shift_key();
        let action = if event.key() == "Enter" && event.meta_key() {
            if event.shift_key() { keys.always } else { keys.primary }
        } else {
            keys.deny.filter(|_| event.key() == "Escape" && bare)
        };
        if let Some(action) = action {
            event.prevent_default();
            action.call(());
        }
    });
}

fn use_number_keys(active: bool, count: usize, pick: Callback<usize>) {
    let focused = use_pane_focused();
    use_listener_when(active && focused && count > 0, Target::Window, "keydown", ListenerOptions::default(), move |event| {
        let Some(event) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if event.meta_key() || event.ctrl_key() || event.alt_key() || event.is_composing() {
            return;
        }
        let typing = event.target().and_then(|target| target.dyn_into::<HtmlElement>().ok());
        if typing.is_some_and(|element| matches!(element.tag_name().as_str(), "TEXTAREA" | "INPUT") || element.is_content_editable()) {
            return;
        }
        let Some(index) = event.key().parse::<usize>().ok().and_then(|key| key.checked_sub(1)).filter(|index| *index < count.min(9)) else { return };
        event.prevent_default();
        pick.call(index);
    });
}

fn hint(text: String) -> Element {
    rsx! { span { class: "ss-card-hint", "{text}" } }
}

fn keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

#[component]
fn PermissionCard(session_id: String, pending: PermissionPending, active: bool) -> Element {
    let intent = use_session_intent();
    let sending = use_sending();
    let busy = (sending.busy)();
    let open_in_app = use_in_app_links();
    let PermissionPending { request_id, request } = pending;
    let guard_reason = request.guard_reason.clone().filter(|reason| !reason.is_empty());
    let is_plan = request.kind.as_ref().is_some_and(|kind| kind.as_str() == "switch_mode");
    let (allow, reject) = (option_of(&request.options, PermissionWant::Allow), option_of(&request.options, PermissionWant::Reject));
    let main = |option: &PermissionOption| [allow, reject].into_iter().flatten().any(|known| std::ptr::eq(known, option));
    let extras: Vec<PermissionOption> = request.options.iter().filter(|option| !main(option)).cloned().collect();
    let allow_option = allow.map(|option| option.option_id.clone());
    let always_option = extras.iter().find(|option| option.kind == PermissionOptionKind::AllowAlways).map(|option| option.option_id.clone());
    let can_allow = allow_option.is_some();

    let respond = {
        let session_id = session_id.clone();
        use_callback(move |answer: SessionPermissionAnswer| {
            let key = format!("session.respond:{request_id}");
            let args = SessionRespondArgs { id: session_id.clone(), request_id: request_id.clone(), answer };
            sending.run(intent.call_keyed::<intents::SessionRespond>(args, &key), 5000);
        })
    };
    let allow = use_callback(move |()| respond.call(SessionPermissionAnswer::Allow));
    let deny = use_callback(move |()| respond.call(SessionPermissionAnswer::Deny { feedback: take_feedback(&session_id) }));
    let always = {
        let always_option = always_option.clone();
        use_callback(move |()| {
            if let Some(option_id) = always_option.clone() {
                respond.call(SessionPermissionAnswer::Option { option_id });
            }
        })
    };
    use_card_keys(active && !busy, CardKeys { primary: can_allow.then_some(allow), always: always_option.is_some().then_some(always), deny: Some(deny) });

    let on_link = use_callback(move |press: LinkPress| open_in_app.open(&press.href, press.event.modifiers().alt()));
    let code = use_callback(|source: CodeSource| render_code(source.code, source.language));
    let plan = ToolPresentation::summary(&request.tool_name, &request.input, request.facts.as_ref()).filter(|_| is_plan);
    let what = match plan {
        Some(plan) => rsx! {
            div { class: "ss-plan", Markdown { source: plan, render_code: code, on_link } }
        },
        None => {
            let head = ToolCatalog::request_head(&request);
            let command = ToolPresentation::command(&request.input, request.facts.as_ref());
            let diff = ToolPresentation::diff(request.diffs.as_deref(), ToolPresentation::DIFF_LINES);
            let details = if let Some(command) = command {
                rsx! { CodeText { text: "$ {command}", language: "bash", max_height: 180.0 } }
            } else if let Some(lines) = diff {
                diff_preview(&lines)
            } else if jobj(&request.input).is_some_and(|object| !object.is_empty()) {
                rsx! { CodeText { text: pretty_json(&request.input), max_height: 180.0 } }
            } else {
                rsx! {}
            };
            rsx! {
                div { class: "ss-card-what",
                    span { class: "ss-card-tool", "{head.verb}" }
                    if let Some(target) = head.target {
                        span { class: "ss-card-summary", "{target}" }
                    }
                }
                {details}
            }
        }
    };
    let (icon, title): (LucideIcon, String) = if guard_reason.is_some() {
        (Send, t!("Confirm before this is sent out"))
    } else if is_plan {
        (ClipboardList, t!("Review the plan"))
    } else {
        (Hand, t!("Confirm this can run"))
    };
    let body = rsx! {
        if let Some(reason) = guard_reason {
            div { class: "ss-card-reason", "data-guard": "true",
                TriangleAlert { size: 12.0 }
                span { class: "selectable", "{reason}" }
            }
        }
        div { class: "vstack", {what} }
        {sending.failure()}
        {hint(t!("Type a reason in the input and the agent continues with it. Leave it empty to block just this call"))}
        div { class: "ss-card-actions",
            Button { pending: busy, on_click: move |_| deny.call(()),
                {if is_plan { t!("Keep planning") } else { t!("Deny") }}
                Shortcut { keys: keys(&["esc"]) }
            }
            span { class: "spacer" }
            for (key, option) in with_keys(extras, |option| option.option_id.clone()) {
                Button {
                    key: "{key}", pending: busy,
                    on_click: {
                        let option_id = option.option_id.clone();
                        move |_| respond.call(SessionPermissionAnswer::Option { option_id: option_id.clone() })
                    },
                    "{option.name}"
                    if always_option.as_ref() == Some(&option.option_id) {
                        Shortcut { keys: keys(&["⇧", "⌘", "⏎"]) }
                    }
                }
            }
            if can_allow {
                Button { variant: ButtonVariant::Primary, pending: busy, on_click: move |_| allow.call(()),
                    {if is_plan { t!("Approve and proceed") } else { t!("Allow") }}
                    Shortcut { keys: keys(&["⌘", "⏎"]) }
                }
            }
        }
    };
    frame(icon, title, body)
}

fn diff_preview(lines: &[DiffLine]) -> Element {
    let lines = lines.iter().take(60).map(|line| {
        let mark = match line.kind {
            DiffLineKind::Added => "+ ",
            DiffLineKind::Removed => "− ",
            DiffLineKind::Context | DiffLineKind::Gap => "  ",
        };
        rsx! { div { key: "{line.id}", "data-kind": line.kind.as_str(), "{mark}{line.text}" } }
    });
    rsx! { div { class: "code-surface ss-permission-diff selectable", {lines} } }
}

const MULTI_SEPARATOR: &str = ", ";

fn picked_values(value: &FieldValue) -> Vec<String> {
    match value {
        FieldValue::Text(text) if !text.is_empty() => text.split(MULTI_SEPARATOR).map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

fn toggled_value(field: &ElicitationField, current: &FieldValue, choice: &str) -> FieldValue {
    if field.multiple == Some(true) {
        let mut picked = picked_values(current);
        if picked.iter().any(|value| value == choice) {
            picked.retain(|value| value != choice);
        } else {
            picked.push(choice.to_owned());
        }
        let kept = field.choices.iter().flatten().map(|option| option.value.as_str()).filter(|value| picked.iter().any(|picked| picked == value));
        return FieldValue::Text(kept.collect::<Vec<_>>().join(MULTI_SEPARATOR));
    }
    let cleared = matches!(current, FieldValue::Text(text) if text == choice) && !field.required;
    FieldValue::Text(if cleared { String::new() } else { choice.to_owned() })
}

type FieldValues = IndexMap<String, FieldValue>;

fn value_of(values: &FieldValues, field: &ElicitationField) -> FieldValue {
    values.get(&field.name).cloned().unwrap_or_else(|| field_initial_value(field))
}

#[component]
fn ElicitationCard(session_id: String, request_id: String, elicitation: ElicitationRequest, fields: Vec<ElicitationField>, active: bool) -> Element {
    let intent = use_session_intent();
    let sending = use_sending();
    let busy = (sending.busy)();
    let mut values = use_signal(|| fields.iter().map(|field| (field.name.clone(), field_initial_value(field))).collect::<FieldValues>());
    let is_url = elicitation.mode == ElicitationMode::Url;
    let url = elicitation.url.clone();
    let safe_url = url.clone().filter(|url| re!(r"(?i)^https://").test(url));
    let is_safe = safe_url.is_some();

    let reply = use_callback(move |answer: SessionAnswer| {
        let key = format!("session.respond:{request_id}");
        let args = SessionAnswerArgs { id: session_id.clone(), request_id: request_id.clone(), answer };
        sending.run(intent.call_keyed::<intents::SessionAnswer>(args, &key), 5000);
    });
    let submit = use_callback(move |()| {
        if *sending.busy.peek() {
            return;
        }
        if !is_url {
            reply.call(SessionAnswer { action: ElicitationAction::Accept, values: Some(values.peek().clone()) });
        } else if let Some(url) = &safe_url {
            open_external(url);
            reply.call(SessionAnswer { action: ElicitationAction::Accept, values: None });
        }
    });
    use_card_keys(active && !busy && (!is_url || is_safe), CardKeys { primary: Some(submit), ..CardKeys::default() });

    let mut choosing = fields.iter().filter(|field| !is_url && field.choices.is_some());
    let keyed = choosing.next().filter(|_| choosing.next().is_none()).cloned();
    let choices = keyed.as_ref().and_then(|field| field.choices.as_ref()).map_or(0, Vec::len);
    let pick = {
        let keyed = keyed.clone();
        use_callback(move |index: usize| {
            let Some((field, choice)) = keyed.as_ref().and_then(|field| Some((field, field.choices.as_ref()?.get(index)?))) else { return };
            let next = toggled_value(field, &value_of(&values.peek(), field), &choice.value);
            values.write().insert(field.name.clone(), next);
        })
    };
    use_number_keys(active && !busy && keyed.is_some(), choices, pick);

    let body = rsx! {
        if !elicitation.message.is_empty() {
            div { class: "ss-question selectable", "{elicitation.message}" }
        }
        if is_url {
            div { class: "ss-card-reason", "data-guard": (!is_safe).to_string(),
                if is_safe {
                    ExternalLink { size: 12.0 }
                } else {
                    TriangleAlert { size: 12.0 }
                }
                span { class: "selectable", style: "word-break:break-all", {url.unwrap_or_else(|| t!("No address"))} }
            }
        } else {
            div { class: "ss-card-fields",
                for (key, field) in with_keys(fields, |field| field.name.clone()) {
                    ElicitationFieldRow {
                        key: "{key}", value: value_of(&values.read(), &field), numbered: keyed.as_ref() == Some(&field),
                        on_change: {
                            let name = field.name.clone();
                            move |value| {
                                values.write().insert(name.clone(), value);
                            }
                        },
                        field: field.clone(),
                    }
                }
            }
        }
        {sending.failure()}
        div { class: "ss-card-actions",
            {hint(match &keyed {
                _ if is_url && is_safe => t!("Opens this address in your default browser"),
                _ if is_url => t!("Not an https address, so it won't be opened"),
                Some(field) if field.multiple == Some(true) => t!("You can choose more than one"),
                Some(_) => t!("You can choose with the number keys"),
                None => t!("If you decline, the agent won't do it"),
            })}
            span { class: "spacer" }
            Button { pending: busy, on_click: move |_| reply.call(SessionAnswer { action: ElicitationAction::Cancel, values: None }), {t!("Close")} }
            Button { pending: busy, on_click: move |_| reply.call(SessionAnswer { action: ElicitationAction::Decline, values: None }), {t!("Decline")} }
            Button { variant: ButtonVariant::Primary, pending: busy, disabled: is_url && !is_safe, title: "⌘⏎", on_click: move |_| submit.call(()),
                {if is_url { t!("Open in browser") } else { t!("Send") }}
            }
        }
    };
    let title = if is_url { t!("Confirm in your browser") } else { t!("Answer the question") };
    frame(if is_url { KeyRound } else { MessageCircleQuestion }, title, body)
}

#[component]
fn ElicitationFieldRow(field: ElicitationField, value: FieldValue, numbered: bool, on_change: EventHandler<FieldValue>) -> Element {
    let label = format!("{}{}", field.title, if field.required { " *" } else { "" });
    if field.r#type == ElicitationFieldType::Boolean {
        return rsx! { Toggle { checked: value == FieldValue::Flag(true), on_change: move |checked| on_change.call(FieldValue::Flag(checked)), label } };
    }
    let is_text = field.r#type == ElicitationFieldType::String;
    let hint = field.description.clone().filter(|_| !is_text || field.choices.is_some()).map(|hint| rsx! { "{hint}" });
    let Some(choices) = field.choices.clone() else {
        let text = match value {
            FieldValue::Text(text) => text,
            FieldValue::Flag(_) => String::new(),
        };
        return rsx! {
            Field { label, hint,
                TextField {
                    size: Size::Sm, value: text, on_change: move |text| on_change.call(FieldValue::Text(text)),
                    input_mode: (!is_text).then(|| "decimal".to_owned()), placeholder: field.description.unwrap_or_default(),
                }
            }
        };
    };
    let picked = match &value {
        _ if field.multiple == Some(true) => picked_values(&value),
        FieldValue::Text(text) if !text.is_empty() => vec![text.clone()],
        _ => Vec::new(),
    };
    let (group, title) = (field.multiple == Some(true), field.title.clone());
    rsx! {
        Field { label, hint,
            div { class: "ss-options", role: if group { "group" } else { "radiogroup" }, "aria-label": title,
                for (index, choice) in choices.into_iter().enumerate() {
                    Item {
                        key: "{index}:{choice.value}", density: ItemDensity::Compact, align: ItemAlign::FirstLine, is_selected: picked.contains(&choice.value),
                        on_click: {
                            let (field, value, choice) = (field.clone(), value.clone(), choice.value.clone());
                            move |_| on_change.call(toggled_value(&field, &value, &choice))
                        },
                        label: rsx! { "{choice.label}" },
                        end_content: rsx! {
                            span { class: "ss-option-mark", "aria-hidden": "true",
                                if picked.contains(&choice.value) {
                                    Check { size: 16.0 }
                                }
                            }
                        },
                        start_content: (numbered && index < 9).then(|| rsx! { Kbd { keys: (index + 1).to_string() } }),
                        description: choice.description.clone().filter(|description| !description.is_empty()).map(|description| rsx! { "{description}" }),
                    }
                }
            }
        }
    }
}

#[component]
fn McpApprovalCard(session_id: String, request_id: String, server: String, active: bool) -> Element {
    let intent = use_session_intent();
    let sending = use_sending();
    let busy = (sending.busy)();
    let decide = use_callback(move |choice: McpApprovalChoice| {
        if *sending.busy.peek() {
            return;
        }
        let args = SessionMcpApprovalArgs { id: session_id.clone(), request_id: request_id.clone(), choice };
        sending.run(intent.call::<intents::SessionMcpApproval>(args), 3000);
    });
    let accept = use_callback(move |()| decide.call(McpApprovalChoice::Use));
    use_card_keys(active && !busy, CardKeys { primary: Some(accept), ..CardKeys::default() });
    let body = rsx! {
        div { class: "ss-card-what",
            span { class: "ss-card-tool", "{server}" }
            span { class: "ss-card-summary", {t!("An MCP server declared in this folder's settings (`.mcp.json` and others).")} }
        }
        {sending.failure()}
        {hint(t!("Your choice is saved in this folder's local settings file and applies from the next session."))}
        div { class: "ss-card-actions",
            Button { pending: busy, on_click: move |_| decide.call(McpApprovalChoice::Reject), {t!("Don't use")} }
            span { class: "spacer" }
            Button { pending: busy, on_click: move |_| decide.call(McpApprovalChoice::UseAll), {t!("Use all servers in this folder")} }
            Button { variant: ButtonVariant::Primary, pending: busy, on_click: move |_| accept.call(()),
                {t!("Use this server")}
                Shortcut { keys: keys(&["⌘", "⏎"]) }
            }
        }
    };
    frame(Plug, t!("Choose whether to use this project MCP server"), body)
}
