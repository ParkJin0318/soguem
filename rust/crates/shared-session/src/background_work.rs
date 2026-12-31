use indexmap::{IndexMap, IndexSet};
use jskit::text::{slice, trim};
use serde::{Deserialize, Serialize};
use shared_base::t;

use crate::conversation_model::{ConversationContent, ConversationItem, ConversationModel, ToolCall, ToolCallState};
use crate::tool_catalog::ToolCatalog;
use crate::{BackgroundTask, BackgroundTaskState};

jskit::string_enum! {
    pub enum BackgroundWorkState { Running = "running", Done = "done", Stopped = "stopped", Failed = "failed" }
    pub enum BackgroundWorkKind { Subagent = "subagent", Task = "task" }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundWorkSpan {
    pub start: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundWorkRow {
    pub id: String,
    #[serde(default, rename = "toolUseID", skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
    #[serde(default, rename = "parentToolUseID", skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
    pub kind: BackgroundWorkKind,
    pub badge: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub state: BackgroundWorkState,
    pub opens_transcript: bool,
    pub can_stop: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<BackgroundWorkSpan>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundTaskList {
    pub running: Vec<BackgroundWorkRow>,
    pub finished: Vec<BackgroundWorkRow>,
}

impl BackgroundTaskList {
    fn add(&mut self, row: BackgroundWorkRow) {
        if row.state == BackgroundWorkState::Running { self.running.push(row) } else { self.finished.push(row) }
    }
}

pub fn is_subagent_call(call: &ToolCall) -> bool {
    call.subagent.is_some()
}

fn subagent_title(call: &ToolCall) -> String {
    let task = call.subagent.as_ref().and_then(|launch| launch.task.as_deref()).map(trim).filter(|task| !task.is_empty());
    match task {
        Some(task) => slice(task.split('\n').next().unwrap_or_default(), 0, 120).to_owned(),
        None => ToolCatalog::display(call).target.or_else(|| call.title.clone()).unwrap_or_else(|| t!("Subagent")),
    }
}

fn tool_state_to_work_state(call: &ToolCall) -> BackgroundWorkState {
    match call.state {
        ToolCallState::Composing | ToolCallState::Running | ToolCallState::AwaitingDecision => BackgroundWorkState::Running,
        ToolCallState::Failed => BackgroundWorkState::Failed,
        ToolCallState::Succeeded => BackgroundWorkState::Done,
    }
}

fn task_state_to_work_state(state: BackgroundTaskState) -> BackgroundWorkState {
    match state {
        BackgroundTaskState::Running => BackgroundWorkState::Running,
        BackgroundTaskState::Completed => BackgroundWorkState::Done,
        BackgroundTaskState::Failed => BackgroundWorkState::Failed,
        BackgroundTaskState::Stopped => BackgroundWorkState::Stopped,
    }
}

fn subagent_row(item: &ConversationItem, call: &ToolCall, child_count: i64) -> BackgroundWorkRow {
    BackgroundWorkRow {
        id: format!("agent:{}", call.tool_use_id),
        tool_use_id: Some(call.tool_use_id.clone()),
        parent_tool_use_id: item.parent_tool_use_id.clone(),
        kind: BackgroundWorkKind::Subagent,
        badge: call.subagent.as_ref().and_then(|launch| launch.kind.clone()).unwrap_or_else(|| t!("Subagent")),
        title: subagent_title(call),
        detail: (child_count > 0).then(|| t!("{childCount, plural, one {# item} other {# items}}", childCount = child_count)),
        state: tool_state_to_work_state(call),
        opens_transcript: true,
        can_stop: false,
        span: item.started_at.map(|start| BackgroundWorkSpan { start, end: item.finished_at }),
    }
}

fn background_row(task: &BackgroundTask, parent_by_tool_id: &IndexMap<&str, &str>) -> BackgroundWorkRow {
    let state = task_state_to_work_state(task.state);
    let parent = task.tool_use_id.as_deref().and_then(|id| parent_by_tool_id.get(id));
    BackgroundWorkRow {
        id: task.id.clone(),
        tool_use_id: task.tool_use_id.clone(),
        parent_tool_use_id: parent.map(|parent| (*parent).to_owned()),
        kind: BackgroundWorkKind::Task,
        badge: t!("Background"),
        title: task.title.clone(),
        detail: task.summary.clone().filter(|summary| !summary.is_empty()),
        state,
        opens_transcript: false,
        can_stop: state == BackgroundWorkState::Running,
        span: Some(BackgroundWorkSpan { start: task.started_at, end: task.finished_at }),
    }
}

pub fn background_task_list(model: &ConversationModel) -> Option<BackgroundTaskList> {
    let mut child_counts: IndexMap<&str, i64> = IndexMap::new();
    let mut parent_by_tool_id: IndexMap<&str, &str> = IndexMap::new();
    for item in &model.items {
        if let Some(parent) = item.parent_tool_use_id.as_deref() {
            *child_counts.entry(parent).or_default() += 1;
            parent_by_tool_id.insert(&item.id, parent);
        }
    }
    let mut list = BackgroundTaskList::default();
    let mut seen_tool_ids: IndexSet<&str> = IndexSet::new();
    for item in &model.items {
        let ConversationContent::Tool { call } = &item.content else { continue };
        let children = child_counts.get(call.tool_use_id.as_str()).copied();
        if !is_subagent_call(call) && children.is_none() {
            continue;
        }
        seen_tool_ids.insert(&call.tool_use_id);
        list.add(subagent_row(item, call, children.unwrap_or(0)));
    }
    for task in model.background.iter() {
        if !task.backgrounded || task.tool_use_id.as_deref().is_some_and(|id| seen_tool_ids.contains(id)) {
            continue;
        }
        list.add(background_row(task, &parent_by_tool_id));
    }
    if list.running.is_empty() && list.finished.is_empty() {
        return None;
    }
    list.finished.reverse();
    Some(list)
}

pub fn running_background_count(model: &ConversationModel) -> i64 {
    background_task_list(model).map_or(0, |list| list.running.len() as i64)
}
