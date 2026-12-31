use agent_protocol::JsonObject;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared_base::{character_count, prefix_characters};

use crate::json_value::{jget, jobj, jstr, jstring};

jskit::string_enum! {
    pub enum HookEventName {
        SessionStart = "SessionStart", UserPromptSubmit = "UserPromptSubmit", PreToolUse = "PreToolUse", PostToolUse = "PostToolUse",
        Notification = "Notification", Stop = "Stop", SubagentStop = "SubagentStop", PreCompact = "PreCompact", SessionEnd = "SessionEnd",
    }
}

pub const HOOK_EVENT_NAMES: &[HookEventName] = HookEventName::ALL;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookEvent {
    pub name: HookEventName,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_input_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl HookEvent {
    pub fn new(name: HookEventName) -> Self {
        HookEvent {
            name,
            session_id: None,
            cwd: None,
            transcript_path: None,
            tool_name: None,
            tool_input_summary: None,
            tool_command: None,
            tool_action: None,
            prompt: None,
            message: None,
            source: None,
        }
    }
}

pub fn new_hook_event(init: HookEvent) -> HookEvent {
    init
}

pub fn hook_event_from_input(name: HookEventName, input: &Value) -> HookEvent {
    let text = |path: &[&str]| jstring(jget(input, path));
    HookEvent {
        name,
        session_id: text(&["session_id"]),
        cwd: text(&["cwd"]),
        transcript_path: text(&["transcript_path"]),
        tool_name: text(&["tool_name"]),
        tool_input_summary: summarize_tool_input(jobj(jget(input, &["tool_input"]))),
        tool_command: text(&["tool_input", "command"]),
        tool_action: text(&["tool_input", "action"]),
        prompt: text(&["prompt"]),
        message: text(&["message"]),
        source: text(&["source"]),
    }
}

fn flatten_and_clip(value: &str) -> String {
    let flattened = value.replace('\n', " ");
    if character_count(&flattened) > 80 { format!("{}…", prefix_characters(&flattened, 79)) } else { flattened }
}

pub fn summarize_tool_input(input: Option<&JsonObject>) -> Option<String> {
    let input = input?;
    ["description", "command", "file_path", "path", "pattern", "url", "prompt", "query", "skill"]
        .iter()
        .find_map(|key| jstr(input.get(*key)).filter(|value| !value.is_empty()))
        .map(flatten_and_clip)
}

pub fn hook_event_display_detail(event: &HookEvent) -> String {
    let name = event.name.as_str();
    match event.name {
        HookEventName::PreToolUse | HookEventName::PostToolUse => match (&event.tool_name, &event.tool_input_summary) {
            (None, _) => name.to_owned(),
            (Some(tool), None) => tool.clone(),
            (Some(tool), Some(summary)) => format!("{tool} — {summary}"),
        },
        HookEventName::UserPromptSubmit => match event.prompt.as_deref() {
            None | Some("") => name.to_owned(),
            Some(prompt) => flatten_and_clip(prompt),
        },
        HookEventName::Notification => event.message.clone().unwrap_or_else(|| name.to_owned()),
        HookEventName::SessionStart => match &event.source {
            None => name.to_owned(),
            Some(source) => format!("{name} ({source})"),
        },
        _ => name.to_owned(),
    }
}
