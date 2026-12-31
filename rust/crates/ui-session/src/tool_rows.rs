use std::collections::HashSet;
use std::rc::Rc;

use jskit::re;
use jskit::regex::RegexExt;
use shared_session::{
    DurationFormat, EditSummary, ToolCall, ToolCallState, ToolCatalog, ToolDisplay, ToolDisplayBody, ToolGroup, ToolPresentation, ToolRunState,
    edit_summary_added, edit_summary_removed, file_name, jobj, tool_run_state,
};
use ui_base::prelude::*;
use ui_kit::icons::{Code, FileText, Hand, SquarePlus};
use ui_kit::ui::{Card, Icon, IconColor, IconName, IconSize};
use ui_kit::{CopyButton, Spinner};

use crate::code::{CodeBlock, CodeText, DiffView, OutputLines};
use crate::local::pretty_json;
use crate::review_state::use_file_opener;
use crate::session_image::SessionImages;

fn small_icon(icon: IconName) -> Element {
    rsx! { Icon { icon, size: IconSize::Xsm, color: IconColor::Inherit } }
}

fn filled(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

#[component]
fn ToolHeader(
    verb: String,
    target: Option<String>,
    badge: Option<String>,
    state: ToolRunState,
    duration: Option<f64>,
    started_at: Option<i64>,
    #[props(default = true)] active: bool,
    is_expanded: bool,
    on_toggle: EventHandler<()>,
    #[props(default)] group: bool,
) -> Element {
    let (kind, icon) = match &state {
        ToolRunState::Composing | ToolRunState::Running { .. } => ("running", rsx! { Spinner { size: 12.0 } }),
        ToolRunState::Waiting => ("waiting", rsx! { Hand { size: 12.0 } }),
        ToolRunState::Failed => ("failed", small_icon(IconName::Error)),
        ToolRunState::Done => ("done", small_icon(if group { IconName::Wrench } else { IconName::Success })),
    };
    let detail = match &state {
        ToolRunState::Running { detail } => detail.clone(),
        _ => None,
    };
    let spent = duration.filter(|duration| *duration >= 0.5 && kind == "done");
    rsx! {
        button { r#type: "button", class: "ss-tool-head", "aria-expanded": is_expanded.to_string(), onclick: move |_| on_toggle.call(()),
            span { class: "ss-tool-status", "data-state": kind, {icon} }
            span { class: "ss-tool-verb", "{verb}" }
            if let Some(target) = filled(target.as_ref()) {
                span { class: "ss-tool-target truncate", "{target}" }
            }
            if let Some(badge) = badge {
                span { class: "ss-tool-badge", "data-added": badge.starts_with('+').to_string(), "{badge}" }
            }
            if kind == "running" {
                span { class: "ss-tool-state",
                    if let Some(detail) = detail {
                        span { class: "ss-tool-progress", "{detail}" }
                    }
                    if let Some(started_at) = started_at {
                        RunningElapsed { started_at, active }
                    }
                }
            }
            if kind == "waiting" {
                span { class: "ss-tool-state ss-tool-waiting", {t!("Awaiting approval")} }
            }
            if let Some(spent) = spent {
                span { class: "ss-tool-duration", {DurationFormat::short(spent)} }
            }
            span { class: "ss-tool-chevron", {small_icon(IconName::ChevronDown)} }
        }
    }
}

const ELAPSED_AFTER_SECONDS: i64 = 3;

#[component]
pub fn RunningElapsed(started_at: i64, active: bool) -> Element {
    let now = use_now_while(active, 1000);
    let seconds = (now() - started_at).div_euclid(1000);
    if seconds < ELAPSED_AFTER_SECONDS {
        return rsx! {};
    }
    let label = if seconds < 60 { t!("{seconds}s", seconds = seconds) } else { DurationFormat::short(seconds as f64) };
    rsx! { span { class: "ss-digits", "{label}" } }
}

#[derive(Props, Clone)]
pub struct ToolCallRowProps {
    pub call: Rc<ToolCall>,
    pub duration: Option<f64>,
    pub started_at: Option<i64>,
    #[props(default = true)]
    pub active: bool,
    pub is_expanded: bool,
    pub on_toggle: EventHandler<String>,
}

impl PartialEq for ToolCallRowProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.call, &other.call)
            && self.duration == other.duration
            && self.started_at == other.started_at
            && self.active == other.active
            && self.is_expanded == other.is_expanded
    }
}

#[component]
pub fn ToolCallRow(props: ToolCallRowProps) -> Element {
    let ToolCallRowProps { call, duration, started_at, active, is_expanded, on_toggle } = props;
    let display = ToolCatalog::display(&call);
    let failed_tail = filled(call.result.as_ref()).filter(|_| !is_expanded && call.state == ToolCallState::Failed).cloned();
    let id = call.tool_use_id.clone();
    rsx! {
        div { class: "ss-tool",
            ToolHeader {
                verb: display.verb.clone(), target: display.target.clone(), badge: display.badge.clone(), state: tool_run_state(&call), duration, started_at, active,
                is_expanded, on_toggle: move |()| on_toggle.call(id.clone()),
            }
            if is_expanded {
                div { class: "ss-tool-body",
                    {tool_body(&call, &display)}
                    SessionImages { images: call.result_images.clone() }
                }
            }
            if let Some(text) = failed_tail {
                div { class: "ss-tool-body", OutputLines { text, is_error: true, tail_lines: 4 } }
            }
        }
    }
}

pub(crate) fn same_tool_group(left: &ToolGroup, right: &ToolGroup) -> bool {
    left.id == right.id
        && left.is_running == right.is_running
        && left.has_failure == right.has_failure
        && left.summary == right.summary
        && left.activity == right.activity
        && left.duration == right.duration
        && left.items.len() == right.items.len()
        && left.items.iter().zip(&right.items).all(|(left, right)| Rc::ptr_eq(left, right))
}

pub(crate) fn same_edit_summary(left: &EditSummary, right: &EditSummary) -> bool {
    left.id == right.id
        && left.files.len() == right.files.len()
        && left.files.iter().zip(&right.files).all(|(left, right)| {
            left.path == right.path
                && left.added == right.added
                && left.removed == right.removed
                && left.calls.len() == right.calls.len()
                && left.calls.iter().zip(&right.calls).all(|(left, right)| Rc::ptr_eq(left, right))
        })
}

#[derive(Props, Clone)]
pub struct ToolGroupRowProps {
    pub group: ToolGroup,
    pub is_expanded: bool,
    pub on_toggle: EventHandler<String>,
}

impl PartialEq for ToolGroupRowProps {
    fn eq(&self, other: &Self) -> bool {
        self.is_expanded == other.is_expanded && same_tool_group(&self.group, &other.group)
    }
}

#[component]
pub fn ToolGroupRow(props: ToolGroupRowProps) -> Element {
    let ToolGroupRowProps { group, is_expanded, on_toggle } = props;
    let state = if group.is_running {
        ToolRunState::Running { detail: None }
    } else if group.has_failure {
        ToolRunState::Failed
    } else {
        ToolRunState::Done
    };
    let id = group.id;
    rsx! {
        div { class: "ss-tool",
            ToolHeader {
                verb: group.summary, target: group.activity.filter(|_| group.is_running), group: true, state, duration: group.duration.map(|duration| duration.0), is_expanded,
                on_toggle: move |()| on_toggle.call(id.clone()),
            }
        }
    }
}

fn result_lines(call: &ToolCall) -> Element {
    let result = filled(call.result.as_ref()).cloned();
    rsx! {
        if let Some(text) = result {
            OutputLines { text, is_error: call.state == ToolCallState::Failed }
        }
    }
}

fn path_line(call: &ToolCall) -> Element {
    let path = ToolCatalog::call_path(call);
    rsx! {
        if let Some(path) = path {
            PathLine { path, line: ToolCatalog::call_line(call) }
        }
    }
}

fn tool_body(call: &ToolCall, display: &ToolDisplay) -> Element {
    match display.body {
        ToolDisplayBody::Shell => {
            let command = ToolPresentation::command(&call.input, call.facts.as_ref()).unwrap_or_default();
            rsx! {
                div { class: "vstack",
                    div { class: "code-surface ss-command",
                        span { class: "ss-command-prompt", "$" }
                        span { class: "ss-command-text selectable", "{command}" }
                        span { class: "ss-command-copy", CopyButton { text: command.clone() } }
                    }
                    {result_lines(call)}
                }
            }
        }
        ToolDisplayBody::Diff => {
            let lines = ToolCatalog::diff_lines(call);
            let failure = call.result.clone().filter(|_| call.state == ToolCallState::Failed);
            rsx! {
                div { class: "vstack",
                    {path_line(call)}
                    if let Some(lines) = lines {
                        DiffView { lines }
                    }
                    if let Some(text) = failure {
                        OutputLines { text, is_error: true }
                    }
                }
            }
        }
        ToolDisplayBody::Read => {
            if ToolCatalog::call_path(call).is_none() && filled(call.result.as_ref()).is_none() {
                return rsx! {};
            }
            rsx! {
                div { class: "vstack",
                    {path_line(call)}
                    {result_lines(call)}
                }
            }
        }
        ToolDisplayBody::Search | ToolDisplayBody::Web | ToolDisplayBody::Tasks | ToolDisplayBody::Generic => {
            let input = if call.state == ToolCallState::Composing && !call.partial_input.is_empty() {
                Some(call.partial_input.clone())
            } else if display.body == ToolDisplayBody::Generic && jobj(&call.input).is_some_and(|object| !object.is_empty()) {
                Some(pretty_json(&call.input))
            } else {
                None
            };
            rsx! {
                div { class: "vstack",
                    if let Some(text) = input {
                        CodeText { text }
                    }
                    {result_lines(call)}
                }
            }
        }
        ToolDisplayBody::GeneratedUi | ToolDisplayBody::Table | ToolDisplayBody::WrapUp | ToolDisplayBody::TaskChip | ToolDisplayBody::WorkerChip => rsx! {},
    }
}

#[component]
fn PathLine(path: String, line: Option<i64>) -> Element {
    let Some(opener) = use_file_opener() else {
        return rsx! { div { class: "ss-path selectable", title: "{path}", bdi { "{path}" } } };
    };
    let title = match line {
        None => t!("View whole file"),
        Some(line) => t!("View file · line {line}", line = line),
    };
    let shown = path.clone();
    rsx! {
        button { r#type: "button", class: "ss-path ss-path-link", title, onclick: move |_| opener.open(path.clone(), line, None),
            bdi { "{shown}" }
        }
    }
}

pub fn render_code(code: String, language: Option<String>) -> Element {
    rsx! { CodeBlock { code, language } }
}

const COLLAPSED_FILES: usize = 3;

#[derive(Props, Clone)]
pub struct EditSummaryCardProps {
    pub summary: EditSummary,
}

impl PartialEq for EditSummaryCardProps {
    fn eq(&self, other: &Self) -> bool {
        same_edit_summary(&self.summary, &other.summary)
    }
}

#[component]
pub fn EditSummaryCard(props: EditSummaryCardProps) -> Element {
    let EditSummaryCardProps { summary } = props;
    let mut show_all = use_signal(|| false);
    let mut expanded = use_signal(HashSet::<String>::new);
    let count = summary.files.len();
    let shown = if show_all() { count } else { count.min(COLLAPSED_FILES) };
    let mut toggle = move |path: String| {
        let mut expanded = expanded.write();
        if !expanded.remove(&path) {
            expanded.insert(path);
        }
    };
    let files = summary.files[..shown].iter().map(|file| {
        let name = file_name(file);
        let icon = if re!(r"(?i)\.(md|txt|rst)$").test(&name) { rsx! { FileText { size: 14.0 } } } else { rsx! { Code { size: 14.0 } } };
        let open = expanded.read().contains(&file.path);
        let diffs = file.calls.iter().filter(|_| open).filter_map(|call| Some((call.tool_use_id.clone(), ToolCatalog::diff_lines(call)?)));
        let path = file.path.clone();
        rsx! {
            div { key: "{file.path}",
                EditRow { icon, title: name, hint: file.path.clone(), added: file.added, removed: file.removed, expanded: open, on_click: move |()| toggle(path.clone()) }
                if open {
                    div { class: "ss-edits-diffs",
                        for (id, lines) in diffs {
                            DiffView { key: "{id}", lines }
                        }
                    }
                }
            }
        }
    });
    rsx! {
        Card { class: "ss-edits", padding: 0,
            EditRow {
                icon: rsx! { SquarePlus { size: 14.0 } }, title: t!("Edited {filesCount, plural, one {# file} other {# files}}", filesCount = count as i64),
                added: edit_summary_added(&summary), removed: edit_summary_removed(&summary), expanded: show_all(), on_click: move |()| show_all.toggle(),
            }
            {files}
            if count > COLLAPSED_FILES && !show_all() {
                EditRow { title: t!("Show {filesCount} more", filesCount = (count - COLLAPSED_FILES) as i64), on_click: move |()| show_all.set(true) }
            }
        }
    }
}

#[component]
fn EditRow(
    icon: Option<Element>,
    title: String,
    hint: Option<String>,
    added: Option<i64>,
    removed: Option<i64>,
    #[props(default)] expanded: bool,
    on_click: EventHandler<()>,
) -> Element {
    rsx! {
        button { r#type: "button", class: "ss-edits-row", title: hint, "aria-expanded": expanded.to_string(), onclick: move |_| on_click.call(()),
            span { class: "ss-edits-icon", {icon} }
            span { class: "truncate ss-edits-title", "{title}" }
            span { class: "spacer" }
            if let Some((added, removed)) = added.zip(removed) {
                span { class: "ss-edits-stats",
                    span { class: "ss-added", "+{added}" }
                    " "
                    span { class: "ss-removed", "−{removed}" }
                }
            }
            span { class: "ss-tool-chevron", {small_icon(IconName::ChevronDown)} }
        }
    }
}
