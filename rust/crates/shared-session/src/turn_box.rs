use jskit::text;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json_value::{jarr, jbool, jget, jint, jstr};
use crate::task_entry::{TaskEntry, TaskStatus, task_status};

pub const TURN_MCP_SERVER: &str = "turn";
pub const UPDATE_PLAN_TOOL: &str = "update_plan";
pub const WRAP_UP_TOOL: &str = "wrap_up";
pub const UPDATE_PLAN_FULL_NAME: &str = "mcp__turn__update_plan";
pub const WRAP_UP_FULL_NAME: &str = "mcp__turn__wrap_up";

pub struct TurnLimits {
    pub steps: usize,
    pub recap: usize,
    pub ask: usize,
    pub actions: usize,
    pub label: usize,
    pub message: usize,
}

pub const TURN_LIMITS: TurnLimits = TurnLimits { steps: 12, recap: 300, ask: 180, actions: 2, label: 24, message: 300 };

jskit::string_enum! {
    pub enum TurnAppAction { Commit = "commit" }
}

pub const TURN_APP_ACTIONS: &[TurnAppAction] = TurnAppAction::ALL;

pub const UPDATE_PLAN_DESCRIPTION: &str = r#"Keep the task list the app shows under your latest message while you work: the user follows your progress by it and will never ask for it, so it is part of the task. Every request that edits files or runs more than one command gets one (implement-and-test, investigate-then-fix, anything the user listed); only a single-command answer or pure conversation does not.

Never spend a message on this tool alone: send it IN THE SAME MESSAGE as another tool call (in parallel), so it costs no extra round trip.
- First call: with the VERY FIRST tool call of the turn, even one that only reads or lists files: {"items": [...]}, the whole plan in order, short imperative phrases in the language the user writes in (at most ~7 words, no numbering), the step you are starting "in_progress", the rest "pending". If you must look around first, make "Look at how X is set up" step one and refine the list once you know.
- Next step: {"advance": true} alongside the call that begins it (completes the in_progress step, starts the next pending one); after the last step, advance alongside wrap_up.
- Out of order: {"done": [2], "start": 4} (1-based).
- Plan changed, including right after the user interrupts or sends a new instruction mid-task: {"items": [...]} again, the new whole list, so the pinned list never shows an abandoned plan.
- Every {"items"} call says in "scope" what this request is to the session: "first_task" (nothing finished here yet); after that, "new_task" (unrelated work: it builds on nothing done, found or decided here) or "continuation" (everything else; when unsure, this one).
Keep exactly one step in_progress while working and none when everything is done. Do not also write the plan as a numbered list in your message: the pinned list is the plan."#;

pub const WRAP_UP_DELIVERABLE: &str = r#"What the user asked to read (a draft, an answer, a list) is not detail: if your messages do not show it yet, write it out in full, whatever its length — text that is only inside a command, a file you wrote or a tool's input stays folded away and the user never reads it."#;

pub const WRAP_UP_DESCRIPTION: &str = r#"Fill the "next step" box the app shows at the end of your turn: a two-or-three-sentence recap and, when this turn leaves the user a decision to make or a step to take, one question and buttons that answer it; a turn with nothing pending ends with the recap alone, and the app then draws no box. Call it once in EVERY turn in which you kept a task list, changed files, ran commands, or completed multi-step work: when this turn's work is done and before your closing message (it also checks off the task list; no closing update_plan is needed). Skip it for short answers, pure conversation, or a brief read-and-explain turn — a reply that names a follow-up is not brief: propose it and call this.

Your closing message is ordinary text right after this call, the last thing you say this turn. Box drawn: only detail the recap does not carry — what changed and how to check it, what failed and what you did about it, what you did not run or verify; files, commands, numbers, most important first, about 120 words at most — or, with none, the turn ends on the call. No box: your answer to the user, in full.
What the user asked to read (a draft, an answer, a list) is not detail: if your messages do not show it yet, write it out in full, whatever its length — text that is only inside a command, a file you wrote or a tool's input stays folded away and the user never reads it.

Fields — recap and ask are said to the user, in the second person; a reply button's label and message are the user's words back to you. Write every field in the language the user writes in:
- recap: what is now true or changed, then where it stands (for example: nothing committed, or not verified in the app). Two or three short sentences, about 40 words / 300 characters, in the project's own words. No recommendation here.
- ask (with actions, only when the next move is the user's call — a choice of approach, a go-ahead to commit, push, post or send, an approval): that ONE question in one sentence, never two joined by "and", naming your pick (it must be actions[0]) and its one-clause reason ("Start with fix 1, since fix 2 builds on it?"). At most 180 characters.
Every field is a top-level parameter holding plain prose (actions: a JSON array); none contains markup or another field."#;

pub const TURN_SYSTEM_PROMPT: &str = r#"This app shows a pinned task list and an end-of-turn "next step" box for this session. Keep the task list with mcp__turn__update_plan (instead of TodoWrite) and close every turn that changed files, ran commands or did multi-step work with mcp__turn__wrap_up before your closing message."#;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TurnAction {
    Reply { label: String, message: String },
    App { action: TurnAppAction },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnWrapUp {
    pub recap: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<bool>,
    pub actions: Vec<TurnAction>,
}

pub fn apply_plan_update(tasks: &mut Vec<TaskEntry>, input: &Value) -> Result<String, String> {
    if let Some(items) = jarr(jget(input, &["items"])) {
        let steps: Vec<TaskEntry> = items
            .iter()
            .filter_map(|item| {
                let content = jstr(jget(item, &["content"])).map(text::trim).filter(|content| !content.is_empty())?;
                Some((content, jstr(jget(item, &["status"])).and_then(task_status).unwrap_or(TaskStatus::Pending)))
            })
            .take(TURN_LIMITS.steps)
            .enumerate()
            .map(|(index, (content, status))| TaskEntry { id: format!("plan-{}", index + 1), subject: content.to_owned(), status, active_form: None })
            .collect();
        if steps.is_empty() {
            return Err("items needs at least one step with content and status.".to_owned());
        }
        let working = steps.iter().filter(|step| step.status == TaskStatus::InProgress).count();
        let warning = if working > 1 { " Keep only one step in_progress." } else { "" };
        let summary = format!("Plan shown ({} steps).{warning}", steps.len());
        *tasks = steps;
        return Ok(summary);
    }
    let done: Vec<Option<f64>> = jarr(jget(input, &["done"])).into_iter().flatten().map(Value::as_f64).collect();
    let start = jint(jget(input, &["start"]));
    let advance = jget(input, &["advance"]);
    let advance = jbool(advance) == Some(true) || jstr(advance) == Some("true");
    if !advance && done.is_empty() && start.is_none() {
        return Err(r#"Pass {"items": [...]} (whole plan), {"advance": true}, or {"done": [n], "start": m}."#.to_owned());
    }
    let count = tasks.len();
    let limit = if count == 0 { TURN_LIMITS.steps } else { count };
    let step = |value: f64| (value.fract() == 0.0 && value >= 1.0 && value <= limit as f64).then(|| value as usize - 1);
    let done: Option<Vec<usize>> = done.into_iter().map(|value| step(value?)).collect();
    let start = start.map(|value| step(value as f64));
    let (Some(done), false) = (done, start == Some(None)) else {
        return Err(r#"Nothing changed: done and start take whole step numbers counted from 1. Send the update again with numbers that name a step, or the whole list ({"items": [...]}) if the plan changed."#.to_owned());
    };
    let mut mark = |index: usize, status: TaskStatus| {
        if let Some(task) = tasks.get_mut(index) {
            task.status = status;
        }
    };
    for index in done {
        mark(index, TaskStatus::Completed);
    }
    if let Some(index) = start.flatten() {
        mark(index, TaskStatus::InProgress);
    }
    if advance {
        let current = tasks.iter().position(|task| task.status == TaskStatus::InProgress);
        if let Some(index) = current {
            tasks[index].status = TaskStatus::Completed;
        }
        let from = current.map_or(0, |index| index + 1);
        let pending = |task: &TaskEntry| task.status == TaskStatus::Pending;
        let next = tasks[from..].iter().position(pending).map(|index| index + from).or_else(|| tasks.iter().position(pending));
        if let Some(index) = next {
            tasks[index].status = TaskStatus::InProgress;
        }
    }
    let working: Vec<usize> = (0..count).filter(|index| tasks[*index].status == TaskStatus::InProgress).collect();
    let finished = tasks.iter().filter(|task| task.status == TaskStatus::Completed).count();
    let place = match working.as_slice() {
        [only] => format!("step {} of {count} is in progress", only + 1),
        _ if finished == count => "every step is done".to_owned(),
        _ => format!("no step is in progress ({finished} of {count} done)"),
    };
    Ok(format!("Plan updated: {place}."))
}

pub fn complete_plan(tasks: &mut [TaskEntry]) {
    for task in tasks.iter_mut().filter(|task| task.id.starts_with("plan-")) {
        task.status = TaskStatus::Completed;
    }
}

fn clip(value: Option<&str>, limit: usize) -> Option<String> {
    let words: Vec<&str> = value?.split(text::is_space).filter(|word| !word.is_empty()).collect();
    let trimmed = words.join(" ");
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().count() <= limit {
        return Some(trimmed);
    }
    let mut clipped: String = trimmed.chars().take(limit - 1).collect();
    clipped.push('…');
    Some(clipped)
}

pub fn wrap_up_content(input: &Value) -> Option<TurnWrapUp> {
    let recap = clip(jstr(jget(input, &["recap"])), TURN_LIMITS.recap)?;
    let ask = clip(jstr(jget(input, &["ask"])), TURN_LIMITS.ask);
    let actions = jarr(jget(input, &["actions"])).filter(|_| ask.is_some()).into_iter().flatten();
    let actions = actions
        .filter_map(|entry| {
            if let Some(action) = jstr(jget(entry, &["action"])) {
                return TurnAppAction::parse(action).map(|action| TurnAction::App { action });
            }
            let label = clip(jstr(jget(entry, &["label"])), TURN_LIMITS.label)?;
            let message = clip(jstr(jget(entry, &["message"])), TURN_LIMITS.message).unwrap_or_else(|| label.clone());
            Some(TurnAction::Reply { label, message })
        })
        .take(TURN_LIMITS.actions)
        .collect();
    Some(TurnWrapUp { recap, ask, blocked: (jbool(jget(input, &["blocked"])) == Some(true)).then_some(true), actions })
}
