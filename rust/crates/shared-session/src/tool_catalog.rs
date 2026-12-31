use serde::Serialize;
use serde_json::Value;
use shared_base::{last_path_component, prefix_characters, split_omitting_empty, t, tc, trim_whitespaces, trim_whitespaces_and_newlines};
use url::Url;

use crate::conversation_model::{ToolCall, USER_SHELL_TOOL, new_tool_call};
use crate::delegate::{CONSULT_FULL_NAME, DELEGATE_FULL_NAME, STOP_WORKER_FULL_NAME};
use crate::generated_ui::{GENERATED_UI_TOOL, TABLE_TOOL, genui_tool_name};
use crate::json_value::{jget, jstr, jstring};
use crate::spawn_task::{DISMISS_TASK_FULL_NAME, SPAWN_TASK_FULL_NAME};
use crate::tool_presentation::{DiffLine, DiffLineKind, ToolPresentation};
use crate::turn_box::{UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME};
use crate::{AgentKind, PermissionRequest, ToolKind, agent_label};

jskit::string_enum! {
    pub enum ToolDisplayBody {
        Shell = "shell", Diff = "diff", Read = "read", Search = "search", Tasks = "tasks", Web = "web", Generic = "generic",
        GeneratedUi = "generatedUI", Table = "table", WrapUp = "wrapUp", TaskChip = "taskChip", WorkerChip = "workerChip",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDisplay {
    pub icon: &'static str,
    pub verb: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub body: ToolDisplayBody,
    pub is_exploration: bool,
    pub expands_by_default: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequestHead {
    pub verb: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct DiffStats {
    pub added: i64,
    pub removed: i64,
}

fn shown(icon: &'static str, verb: String, target: Option<String>, body: ToolDisplayBody) -> ToolDisplay {
    ToolDisplay { icon, verb, target, body, is_exploration: false, expands_by_default: false, badge: None }
}

impl ToolDisplay {
    fn exploring(self) -> Self {
        ToolDisplay { is_exploration: true, ..self }
    }

    fn expanded(self) -> Self {
        ToolDisplay { expands_by_default: true, ..self }
    }
}

const READ_ONLY_COMMANDS: &[&str] = &[
    "ls", "cat", "head", "tail", "rg", "grep", "find", "wc", "pwd", "which", "tree", "file", "stat", "du", "less", "bat", "fd", "jq", "sort", "uniq", "cut",
    "diff", "date", "env", "echo", "realpath",
];
const READ_ONLY_GIT_SUBCOMMANDS: &[&str] = &["status", "log", "diff", "show", "branch", "rev-parse", "ls-files", "blame", "remote", "describe"];

pub struct ToolCatalog;

impl ToolCatalog {
    pub fn display(call: &ToolCall) -> ToolDisplay {
        app_tool(call).unwrap_or_else(|| agent_tool(call))
    }

    pub fn request_head(request: &PermissionRequest) -> RequestHead {
        let mut call = new_tool_call(&request.tool_use_id, &request.tool_name);
        call.input = request.input.clone();
        call.kind = request.kind;
        call.title = request.title.clone();
        call.diffs = request.diffs.clone();
        call.facts = request.facts.clone();
        let ToolDisplay { verb, target, .. } = Self::display(&call);
        RequestHead { verb, target: target.filter(|target| !target.is_empty()) }
    }

    pub fn is_answer_body(call: &ToolCall) -> bool {
        matches!(genui_tool_name(&call.name).as_deref(), Some(GENERATED_UI_TOOL | TABLE_TOOL))
            || matches!(call.name.as_str(), WRAP_UP_FULL_NAME | SPAWN_TASK_FULL_NAME | DELEGATE_FULL_NAME)
    }

    pub fn is_read_only_shell(command: &str) -> bool {
        let trimmed = trim_whitespaces_and_newlines(command);
        if trimmed.contains(['>', '`']) || trimmed.contains("$(") {
            return false;
        }
        let segments: Vec<&str> = trimmed.split(['|', ';', '&', '\n']).map(trim_whitespaces).filter(|segment| !segment.is_empty()).collect();
        !segments.is_empty()
            && segments.into_iter().all(|segment| {
                let words: Vec<&str> = segment.split(' ').filter(|word| !word.is_empty()).skip_while(|word| matches!(*word, "rtk" | "proxy")).collect();
                match words.as_slice() {
                    [] | ["cd", ..] => true,
                    ["git", rest @ ..] => rest.first().is_some_and(|name| READ_ONLY_GIT_SUBCOMMANDS.contains(name)),
                    ["sed", rest @ ..] => rest.contains(&"-n") && !rest.contains(&"-i"),
                    [head, ..] => READ_ONLY_COMMANDS.contains(&last_path_component(head)),
                }
            })
    }

    pub fn diff_stats(call: &ToolCall) -> Option<DiffStats> {
        let lines = Self::diff_lines(call).filter(|lines| !lines.is_empty())?;
        let count = |kind| lines.iter().filter(|line| line.kind == kind).count() as i64;
        Some(DiffStats { added: count(DiffLineKind::Added), removed: count(DiffLineKind::Removed) })
    }

    pub fn diff_lines(call: &ToolCall) -> Option<Vec<DiffLine>> {
        ToolPresentation::diff(call.diffs.as_deref(), ToolPresentation::DIFF_LINES)
    }

    pub fn edited_path(call: &ToolCall) -> Option<String> {
        if call.kind == Some(ToolKind::Edit) || call.diffs.is_some() { Self::call_path(call) } else { None }
    }

    pub fn call_path(call: &ToolCall) -> Option<String> {
        let diff = call.diffs.as_ref().and_then(|diffs| diffs.first()).map(|diff| &diff.path);
        let location = || call.locations.as_ref().and_then(|locations| locations.first()).map(|location| &location.path);
        diff.or_else(location).cloned().or_else(|| ToolPresentation::file_path(&call.input, call.facts.as_ref()))
    }

    pub fn call_line(call: &ToolCall) -> Option<i64> {
        let path = Self::call_path(call)?;
        call.locations.as_ref()?.iter().find(|location| location.path == path)?.line.filter(|line| *line > 1)
    }
}

fn input_text(input: &Value, key: &str) -> Option<String> {
    jstring(jget(input, &[key]))
}

fn app_tool(call: &ToolCall) -> Option<ToolDisplay> {
    use ToolDisplayBody::{GeneratedUi, Generic, Shell, Table, TaskChip, Tasks, WorkerChip, WrapUp};
    let input = &call.input;
    let first = |key: &str| first_line(jstr(jget(input, &[key])).unwrap_or_default());
    Some(match call.name.as_str() {
        USER_SHELL_TOOL => shown("terminal", t!("You ran"), first("command"), Shell).expanded(),
        UPDATE_PLAN_FULL_NAME => shown("checklist", t!("Update tasks"), None, Tasks).exploring(),
        WRAP_UP_FULL_NAME => shown("flag.checkered", t!("Next step"), None, WrapUp).expanded(),
        SPAWN_TASK_FULL_NAME => shown("sparkles", t!("Suggest new task"), input_text(input, "title"), TaskChip).expanded(),
        DISMISS_TASK_FULL_NAME => shown("checklist", t!("Withdraw task suggestion"), None, Generic).exploring(),
        DELEGATE_FULL_NAME => shown("person.2", t!("Delegate"), input_text(input, "title"), WorkerChip).expanded(),
        STOP_WORKER_FULL_NAME => shown("stop.circle", t!("Stop delegated work"), None, Generic),
        CONSULT_FULL_NAME => {
            let asked = jstr(jget(input, &["agent"])).and_then(AgentKind::parse);
            let verb = asked.map_or_else(|| t!("Ask another agent"), |asked| t!("Ask {asked}", asked = agent_label(asked)));
            shown("bubble.left.and.bubble.right", verb, first("prompt"), Generic)
        }
        name => match genui_tool_name(name).as_deref()? {
            GENERATED_UI_TOOL => shown("sparkles", t!("Generate UI"), None, GeneratedUi).expanded(),
            TABLE_TOOL => shown("tablecells", t!("Table"), input_text(input, "title"), Table).expanded(),
            _ => return None,
        },
    })
}

fn agent_tool(call: &ToolCall) -> ToolDisplay {
    use ToolDisplayBody::{Diff, Generic, Read, Search, Shell, Web};
    let input = &call.input;
    let facts = call.facts.as_ref();
    let title = || call.title.clone();
    let file = || ToolCatalog::call_path(call).map(|path| last_path_component(&path).to_owned()).or_else(title);
    let summary = || ToolPresentation::summary(&call.name, input, facts);
    let changed = if call.diffs.is_some() { Diff } else { Generic };
    if let Some(subagent) = &call.subagent {
        let verb = subagent.task.as_deref().and_then(first_line).or_else(title).unwrap_or_else(|| tc!("tool-catalog", "Subagent"));
        return shown("brain", verb, None, changed);
    }
    match call.kind {
        Some(ToolKind::Execute) => {
            let command = ToolPresentation::command(input, facts).unwrap_or_default();
            let read_only = ToolCatalog::is_read_only_shell(&command);
            let target = input_text(input, "description").or_else(|| first_line(&command)).or_else(title);
            ToolDisplay { is_exploration: read_only, ..shown("terminal", if read_only { t!("Check") } else { t!("Run") }, target, Shell) }
        }
        Some(ToolKind::Read) => shown("doc.text", t!("Read"), file(), Read).exploring(),
        Some(ToolKind::Edit) => {
            let writes = call.diffs.as_ref().is_some_and(|diffs| diffs.first().is_none_or(|diff| diff.old_text.is_none()));
            ToolDisplay {
                expands_by_default: call.diffs.is_some(),
                badge: ToolCatalog::diff_stats(call).map(|stats| format!("+{} −{}", stats.added, stats.removed)),
                ..shown("pencil", if writes { t!("Write") } else { t!("Edit") }, file(), changed)
            }
        }
        Some(ToolKind::Delete) => shown("trash", tc!("meetings", "Delete"), file(), Generic),
        Some(ToolKind::Move) => shown("arrow.right.doc.on.clipboard", tc!("tool-catalog", "Move"), file(), Generic),
        Some(ToolKind::Search) => shown("magnifyingglass", t!("Search"), summary().or_else(title), Search).exploring(),
        Some(ToolKind::Fetch) => {
            let url = ToolPresentation::url(input, facts);
            let verb = if url.is_some() { t!("Fetch") } else { t!("Web search") };
            shown("globe", verb, url.map(host).or_else(summary).or_else(title), Web).exploring()
        }
        Some(ToolKind::Think) => shown("brain", title().unwrap_or_else(|| t!("Thinking")), None, Generic),
        Some(ToolKind::SwitchMode) => shown("list.bullet.clipboard", t!("Switch mode"), title(), Generic),
        Some(ToolKind::Other) | None if call.name.starts_with("mcp__") => {
            shown("puzzlepiece.extension", ToolPresentation::title(&call.name), summary(), changed)
        }
        Some(ToolKind::Other) | None => shown("wrench", title().unwrap_or_else(|| call.name.clone()), None, changed),
    }
}

fn first_line(text: &str) -> Option<String> {
    split_omitting_empty(text, "\n").first().map(|line| prefix_characters(line, 120).to_owned())
}

fn host(url: String) -> String {
    match Url::parse(&url).ok().and_then(|parsed| parsed.host_str().filter(|host| !host.is_empty()).map(str::to_owned)) {
        Some(host) => host,
        None => url,
    }
}
