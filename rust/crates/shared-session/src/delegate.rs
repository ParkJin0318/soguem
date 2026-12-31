use jskit::regex::RegexExt;
use jskit::text::trim;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared_base::t;

use crate::AgentKind;
use crate::json_value::{jget, jstr};
use crate::spawn_task::{READ_SESSION_TOOL, SessionSender, trimmed_text};

pub const DELEGATE_TOOL: &str = "delegate";
pub const STOP_WORKER_TOOL: &str = "stop_worker";
pub const CONSULT_TOOL: &str = "consult";
pub const DELEGATE_FULL_NAME: &str = "mcp__session__delegate";
pub const STOP_WORKER_FULL_NAME: &str = "mcp__session__stop_worker";
pub const CONSULT_FULL_NAME: &str = "mcp__session__consult";

jskit::string_enum! {
    pub enum WorkerIsolation { Shared = "shared", Worktree = "worktree" }
    pub enum WorkerOutcome { Finished = "finished", Stopped = "stopped", Failed = "failed", Ended = "ended" }
}

pub const WORKER_ISOLATIONS: &[WorkerIsolation] = WorkerIsolation::ALL;
pub const WORKER_OUTCOMES: &[WorkerOutcome] = WorkerOutcome::ALL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitRange {
    pub min: i64,
    pub max: i64,
    pub default: i64,
}

pub const WORKER_LIMIT: LimitRange = LimitRange { min: 1, max: 8, default: 3 };

pub const WORKER_RESULT_LIMIT: usize = 8_000;

pub const CONSULT_TIMEOUT: LimitRange = LimitRange { min: 30, max: 170, default: 120 };

pub const DELEGATE_DESCRIPTION: &str = "Hand a task to an agent in this app: opens a new worker session with the agent you pick and sends your prompt as its first turn. Use it to have a different agent do real work (an implementation, an independent review, a second attempt) or to split work that can run side by side.\n\nAgents: \"claude\" (Claude), \"agy\" (Antigravity), \"local\" (Local model). Omit agent to use the same agent as this session (or, when you name a model, the agent that offers it).\n\nThe call returns at once with the worker's session_id. Do not poll or wait in a loop: when the worker finishes, the app delivers its final answer to you as a new message in this conversation. Until then continue with other work or end your turn.\n\nThe prompt must stand alone — the worker sees none of this conversation. Include file paths, what to do, what done looks like, and what to report back. The worker runs in this session's folder with this session's permission mode, and the user answers its permission prompts in its own tab. Pass isolation \"worktree\" when it will edit files while you or another worker edit the same tree.\n\nFollow up with send_message to the worker's session_id (its next answer comes back the same way), look at its conversation with read_session, stop it with stop_worker. A worker cannot delegate further.";
pub const STOP_WORKER_DESCRIPTION: &str = "Stop a worker session you started with delegate: interrupts its current turn and tells the app you no longer wait for its result. The session stays open for the user. Only your own workers can be stopped.";
pub const CONSULT_DESCRIPTION: &str = "Ask another agent one question and get its answer as this call's result. The other agent runs once, without tools and without this conversation: it cannot read files, run commands or see anything you do not put in the prompt. Use it for a second opinion, a review of text or a diff you paste in, or a quick comparison between models.\n\nAgents: \"claude\" (Claude), \"agy\" (Antigravity), \"local\" (Local model). Omit agent to ask the same agent as this session (or, when you name a model, the agent that offers it).\n\nThe call blocks until the answer arrives (up to timeout_seconds, default 120). When the other agent has to read or change the project, use delegate instead.";
pub const DELEGATE_SYSTEM_PROMPT: &str = "You can hand work to other agents in this app (Claude, Antigravity, Local model): mcp__session__delegate starts a worker session whose result comes back to you as a message, and mcp__session__consult asks another agent one tool-less question and returns its answer. Delegate only when the user asks for another agent or when independent work clearly gains from it; do the rest yourself. After delegating, do not poll the worker — carry on or end your turn, and act on the result when it arrives.";
pub const WORKER_SYSTEM_PROMPT: &str = "This session may be a worker started by another session in this app. When a message begins with \"Task from another session\", do that task and end the turn with a self-contained report (what you did, what you found, what is left): the app sends your final answer of that turn back to the session that asked. Do not message that session yourself, and ask the user (not that session) when you need a decision.";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegatedTask {
    pub title: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<WorkerIsolation>,
}

pub fn delegated_task(input: &Value) -> Option<DelegatedTask> {
    Some(DelegatedTask {
        title: trimmed_text(input, "title")?,
        prompt: trimmed_text(input, "prompt")?,
        agent: agent_of(input),
        model: trimmed_text(input, "model"),
        isolation: jstr(jget(input, &["isolation"])).and_then(WorkerIsolation::parse),
    })
}

fn agent_of(input: &Value) -> Option<AgentKind> {
    jstr(jget(input, &["agent"])).and_then(AgentKind::parse)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartedWorker {
    pub id: String,
    pub agent: AgentKind,
    pub directory: String,
}

pub fn delegate_started_text(worker: &StartedWorker) -> String {
    format!(
        "Worker started (session_id: {}, agent: {}, folder: {}). Its final answer will be delivered to you as a message when it finishes — do not poll. Continue with other work or end your turn.",
        worker.id, worker.agent, worker.directory
    )
}

pub fn delegated_worker_id(result: Option<&str>) -> Option<String> {
    let result = result.filter(|text| text.starts_with("Worker started"))?;
    jskit::re!(r"(?-u:\b)session_id: ([0-9A-Za-z-]{8,})(?-u:\b)").group(result, 1)
}

pub fn worker_task_prompt(from: &SessionSender, prompt: &str) -> String {
    format!(
        "Task from another session in this app (\"{}\", id {}). You are its worker: do the task below, then end your turn with a self-contained report — the app sends your final answer back to that session, so do not message it yourself.\n\n{prompt}",
        from.title, from.id
    )
}

pub fn worker_task_display(title: &str, prompt: &str) -> String {
    t!("↪ Delegated from {title}: {prompt}", title = title, prompt = prompt)
}

fn outcome_label(outcome: WorkerOutcome) -> String {
    match outcome {
        WorkerOutcome::Finished => t!("result"),
        WorkerOutcome::Stopped => t!("stopped"),
        WorkerOutcome::Failed => t!("failed"),
        WorkerOutcome::Ended => t!("ended"),
    }
}

fn empty_result(outcome: WorkerOutcome) -> String {
    match outcome {
        WorkerOutcome::Finished => {
            format!("(The worker ended its turn without a text answer. Read its conversation with {READ_SESSION_TOOL}.)")
        }
        WorkerOutcome::Stopped => {
            format!("(The worker's turn was stopped before it gave an answer — by the user or by you. Its conversation so far is in {READ_SESSION_TOOL}.)")
        }
        WorkerOutcome::Failed => {
            format!("(The worker's turn failed without a text answer. Read its conversation with {READ_SESSION_TOOL}.)")
        }
        WorkerOutcome::Ended => "(The worker session ended without a text answer.)".to_owned(),
    }
}

pub fn worker_result_body(text: &str, worker_id: &str, outcome: impl Into<Option<WorkerOutcome>>) -> String {
    let trimmed = trim(text);
    if trimmed.is_empty() {
        return empty_result(outcome.into().unwrap_or(WorkerOutcome::Finished));
    }
    match trimmed.char_indices().nth(WORKER_RESULT_LIMIT) {
        None => trimmed.to_owned(),
        Some((end, _)) => {
            format!("{}\n\n[Truncated at {WORKER_RESULT_LIMIT} characters — read the rest with {READ_SESSION_TOOL} (session_id {worker_id}).]", &trimmed[..end])
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedWorker {
    pub id: String,
    pub title: String,
    pub agent: AgentKind,
}

pub fn worker_result_prompt(worker: &FinishedWorker, outcome: WorkerOutcome, body: &str) -> String {
    format!("Result from worker session \"{}\" (id {}, agent {}) — {outcome}:\n\n{body}", worker.title, worker.id, worker.agent)
}

pub fn worker_result_display(title: &str, outcome: WorkerOutcome, body: &str) -> String {
    format!("↩ {title} {}: {body}", outcome_label(outcome))
}

pub fn worker_prompt_display(text: &str) -> Option<String> {
    let task = jskit::re!(r#"^Task from another session in this app \("((?s:.)*?)", id [^)\n]*\)\. [^\n]*\n\n((?s:.)*)$"#);
    if let Some(found) = task.captures(text).ok()? {
        return Some(worker_task_display(found.get(1)?.as_str(), found.get(2)?.as_str()));
    }
    let result = jskit::re!(r#"^Result from worker session "((?s:.)*?)" \(id [^)\n]*\) — (finished|stopped|failed|ended):\n\n((?s:.)*)$"#);
    let found = result.captures(text).ok()??;
    Some(worker_result_display(found.get(1)?.as_str(), WorkerOutcome::parse(found.get(2)?.as_str())?, found.get(3)?.as_str()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsultQuestion {
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

pub fn consult_question(input: &Value) -> Option<ConsultQuestion> {
    Some(ConsultQuestion { prompt: trimmed_text(input, "prompt")?, agent: agent_of(input), model: trimmed_text(input, "model") })
}

pub const CONSULT_SYSTEM_PROMPT: &str = "You are answering one question from another AI agent's session. You have no tools and no access to its files or conversation — everything you get is in the message. Answer directly and completely in one reply; say plainly what you cannot judge from what was given.";
