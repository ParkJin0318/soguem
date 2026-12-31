use serde::{Deserialize, Serialize};
use shared_base::t;

use crate::PlanStatus;
use crate::conversation_model::ConversationModel;

jskit::string_enum! {
    pub enum TaskStatus { Pending = "pending", InProgress = "in_progress", Completed = "completed" }
}

impl From<PlanStatus> for TaskStatus {
    fn from(status: PlanStatus) -> Self {
        match status {
            PlanStatus::Pending => TaskStatus::Pending,
            PlanStatus::InProgress => TaskStatus::InProgress,
            PlanStatus::Completed => TaskStatus::Completed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskEntry {
    pub id: String,
    pub subject: String,
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_form: Option<String>,
}

pub fn task_status(raw: &str) -> Option<TaskStatus> {
    TaskStatus::parse(raw)
}

pub fn task_progress_label(model: &ConversationModel) -> Option<String> {
    if model.tasks.is_empty() {
        return None;
    }
    let done = model.tasks.iter().filter(|task| task.status == TaskStatus::Completed).count();
    Some(t!("{done}/{tasksCount} done", done = done, tasksCount = model.tasks.len()))
}
