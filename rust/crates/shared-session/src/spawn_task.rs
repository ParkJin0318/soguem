use jskit::regex::RegexExt;
use jskit::text::trim;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json_value::{jget, jstr, jstring};

pub const SESSION_MCP_SERVER: &str = "session";
pub const SPAWN_TASK_TOOL: &str = "spawn_task";
pub const DISMISS_TASK_TOOL: &str = "dismiss_task";
pub const SPAWN_TASK_FULL_NAME: &str = "mcp__session__spawn_task";
pub const DISMISS_TASK_FULL_NAME: &str = "mcp__session__dismiss_task";

pub const SPAWN_TASK_DESCRIPTION: &str = "Flag an out-of-scope issue for a separate background task.\n\nCall this when you notice something worth fixing that would bloat the current change — dead code, stale docs, missing coverage, a confirmed TODO, or a security issue spotted in passing. Don't flag vague code-smell observations, trivial fixes you can do inline, or low-confidence hunches. A chip appears for the user; one click spins it off into its own session. Your current turn continues uninterrupted.\n\nThe prompt must stand alone — include file paths and enough context to act without this conversation.\n\nThe result includes a task_id; call dismiss_task with it if the suggestion later becomes stale.";
pub const DISMISS_TASK_DESCRIPTION: &str = "Withdraw a background-task chip you previously created with spawn_task.\n\nCall this when a suggestion you flagged is now stale, superseded, or irrelevant — e.g. you (or the user) already fixed it in this session, or you spawned a better-scoped replacement. To replace a chip: call spawn_task with the new suggestion first, then dismiss the old task_id.\n\nOnly chips the user hasn't acted on can be withdrawn. If the user already started the task, the result says so — do not retry.";

pub fn spawned_task_id(result: Option<&str>) -> Option<String> {
    jskit::re!(r"(?-u:\b)task_[0-9a-z]{8}(?-u:\b)").group(result?, 0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnedTask {
    pub title: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tldr: Option<String>,
}

pub fn spawned_task(input: &Value) -> Option<SpawnedTask> {
    Some(SpawnedTask { title: trimmed_text(input, "title")?, prompt: trimmed_text(input, "prompt")?, tldr: trimmed_text(input, "tldr") })
}

pub(crate) fn trimmed_text(input: &Value, key: &str) -> Option<String> {
    let text = trim(jstr(jget(input, &[key]))?);
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn dismissed_task_id(input: &Value) -> Option<String> {
    jstring(jget(input, &["task_id"]))
}

pub const LIST_SESSIONS_TOOL: &str = "list_sessions";
pub const READ_SESSION_TOOL: &str = "read_session";
pub const SEND_MESSAGE_TOOL: &str = "send_message";

pub const SESSION_ALLOWED_TOOLS: &[&str] = &[SPAWN_TASK_FULL_NAME, DISMISS_TASK_FULL_NAME, "mcp__session__list_sessions", "mcp__session__read_session"];

pub const LIST_SESSIONS_DESCRIPTION: &str = "List the other agent sessions open in this app, whichever agent runs them (up to 20 by default), one per line, tab-separated: id, title, agent, folder, whether it is working, waiting on the user, or idle, and — for a worker started with delegate — whose worker it is. Use it before read_session or send_message; never guess an id.";
pub const READ_SESSION_DESCRIPTION: &str =
    "Read the recent conversation of another session in this app (its user and assistant messages, newest last). Read-only.";
pub const SEND_MESSAGE_DESCRIPTION: &str = "Send a message to another session in this app, as a new turn for it. A busy session gets it when its current work ends. Say who you are and what you need; the other session can answer with send_message to your id. Do not use it for the user: talk to the user in this conversation.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSender {
    pub id: String,
    pub title: String,
}

pub fn peer_message_prompt(from: &SessionSender, message: &str) -> String {
    format!("Message from another session in this app (\"{}\", id {}):\n\n{message}", from.title, from.id)
}

pub fn peer_message_display(title: &str, message: &str) -> String {
    format!("↪ {title}: {message}")
}

pub fn peer_prompt_display(text: &str) -> Option<String> {
    let captures = jskit::re!(r#"^Message from another session in this app \("((?s:.)*?)", id [^)\n]*\):\n\n((?s:.)*)$"#).captures(text).ok()??;
    Some(peer_message_display(captures.get(1)?.as_str(), captures.get(2)?.as_str()))
}

pub const SPAWN_TASK_SYSTEM_PROMPT: &str = "When you notice an out-of-scope issue worth its own change, flag it with mcp__session__spawn_task instead of fixing it here; the user can start it as a separate session with one click. Other sessions open in this app can be listed, read and messaged with the session tools (list_sessions, read_session, send_message).";
