use std::cell::RefCell;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use shared_base::new_id;

use crate::attachments::{AttachedFile, AttachedSnippet, compose_attachments, split_attachments};
use crate::command_card::CommandCard;
use crate::pending_interaction::PendingInteraction;
use crate::task_entry::TaskEntry;
use crate::{
    AgentKind, BackgroundTask, ContextUsage, ImageAttachment, McpServerState, RateLimit, SessionCommand, SessionConfigOption, SessionCost, SessionMode,
    SubagentLaunch, ToolDiff, ToolInputFacts, ToolKind, ToolLocation, ToolProgress,
};

pub type ImageStore = Rc<RefCell<IndexMap<String, Rc<StoredImage>>>>;

#[derive(Clone, Debug, Default)]
pub struct ConversationModel {
    pub items: Vec<Rc<ConversationItem>>,
    pub pending: Vec<Rc<PendingInteraction>>,
    pub tasks: Vec<TaskEntry>,
    pub status: LiveSessionStatus,
    pub queued: Vec<Rc<QueuedMessage>>,
    pub background: Rc<Vec<BackgroundTask>>,
    pub revision: i64,

    pub index_by_id: Rc<IndexMap<String, usize>>,
    pub streaming_item_id: Option<String>,
    pub streaming_message_id: Option<String>,
    pub streaming_parent_id: Option<String>,
    pub compaction_id: Option<String>,
    pub images: ImageStore,
    pub asked_tool_ids: IndexSet<String>,
    pub turn_tool_ids: Option<IndexSet<String>>,
    pub replaying: bool,
}

pub const USER_SHELL_TOOL: &str = "UserShell";

pub fn new_conversation_model() -> ConversationModel {
    ConversationModel::default()
}

pub fn clone_model(model: &ConversationModel) -> ConversationModel {
    model.clone()
}

pub fn item_by_id<'a>(model: &'a ConversationModel, id: &str) -> Option<&'a Rc<ConversationItem>> {
    model.items.get(*model.index_by_id.get(id)?)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageRef {
    pub id: String,
    pub media_type: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredImage {
    pub media_type: String,
    pub data: String,
}

const IMAGE_BUDGET: usize = 64 * 1024 * 1024;

pub fn store_image(model: &ConversationModel, id: &str, image: impl Into<Rc<StoredImage>>) -> ImageRef {
    let image = image.into();
    let reference = ImageRef { id: id.to_owned(), media_type: image.media_type.clone() };
    let mut images = model.images.borrow_mut();
    images.insert(id.to_owned(), image);
    let mut total: usize = images.values().map(|stored| stored.data.len()).sum();
    let mut evicted = 0;
    for (key, stored) in images.iter() {
        if total <= IMAGE_BUDGET || key == id {
            break;
        }
        total -= stored.data.len();
        evicted += 1;
    }
    images.drain(..evicted);
    reference
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ConversationContent {
    User { text: String },
    Assistant { text: String, is_streaming: bool },
    Thinking { text: String, is_streaming: bool },
    Tool { call: Rc<ToolCall> },
    Notice { notice: Notice },
    Card { card: Box<CommandCard> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationItem {
    pub id: String,
    pub content: ConversationContent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    pub image_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<ImageRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<AttachedFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippets: Option<Vec<AttachedSnippet>>,
    #[serde(default, rename = "messageID", skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, rename = "parentToolUseID", skip_serializing_if = "Option::is_none")]
    pub parent_tool_use_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<bool>,
}

impl ConversationItem {
    pub fn call(&self) -> Option<&Rc<ToolCall>> {
        match &self.content {
            ConversationContent::Tool { call } => Some(call),
            _ => None,
        }
    }

    pub fn is_user(&self) -> bool {
        matches!(self.content, ConversationContent::User { .. })
    }

    pub fn is_carried(&self) -> bool {
        self.carried == Some(true)
    }
}

pub fn has_own_user_turn<T: AsRef<ConversationItem>>(items: &[T]) -> bool {
    items.iter().map(AsRef::as_ref).any(|item| item.is_user() && !item.is_carried())
}

pub fn new_conversation_item(id: impl Into<String>, content: ConversationContent) -> ConversationItem {
    ConversationItem {
        id: id.into(),
        content,
        started_at: None,
        finished_at: None,
        image_count: 0,
        images: None,
        files: None,
        snippets: None,
        message_id: None,
        parent_tool_use_id: None,
        carried: None,
    }
}

pub fn item_duration(item: &ConversationItem) -> Option<f64> {
    Some(((item.finished_at? - item.started_at?) as f64 / 1000.0).max(0.0))
}

jskit::string_enum! {
    pub enum ToolCallState {
        Composing = "composing", Running = "running", AwaitingDecision = "awaitingDecision", Succeeded = "succeeded", Failed = "failed",
    }
    pub enum NoticeKind {
        Interrupted = "interrupted", Compacted = "compacted", Info = "info", Warning = "warning", Error = "error", Denied = "denied",
        TurnStats = "turnStats", Ended = "ended",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    #[serde(rename = "toolUseID")]
    pub tool_use_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ToolKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub input: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<ToolInputFacts>,
    pub partial_input: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, deserialize_with = "jskit::json::present", skip_serializing_if = "Option::is_none")]
    pub result_meta: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_images: Option<Vec<ImageRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diffs: Option<Vec<ToolDiff>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locations: Option<Vec<ToolLocation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<ToolProgress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<SubagentLaunch>,
    pub state: ToolCallState,
}

pub fn new_tool_call(tool_use_id: impl Into<String>, name: impl Into<String>) -> ToolCall {
    ToolCall {
        tool_use_id: tool_use_id.into(),
        name: name.into(),
        kind: None,
        title: None,
        input: Value::Object(Map::new()),
        facts: None,
        partial_input: String::new(),
        result: None,
        result_meta: None,
        result_images: None,
        diffs: None,
        locations: None,
        progress: None,
        subagent: None,
        state: ToolCallState::Running,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<String>,
    pub modes: Rc<Vec<SessionMode>>,
    pub config_options: Rc<Vec<SessionConfigOption>>,
    pub commands: Rc<Vec<SessionCommand>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<ContextUsage>,
    pub is_turn_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_starting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<SessionCost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<RateLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_compacting: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Rc<Vec<McpServerState>>>,
}

pub fn new_live_session_status() -> LiveSessionStatus {
    LiveSessionStatus::default()
}

pub fn has_exited(status: &LiveSessionStatus) -> bool {
    status.exit_code.is_some()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    pub images: Vec<ImageAttachment>,
}

pub fn new_queued_message(text: impl Into<String>) -> QueuedMessage {
    QueuedMessage { id: new_id(), text: text.into(), images: Vec::new() }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergedQueued {
    pub text: String,
    pub images: Vec<ImageAttachment>,
}

pub fn merged_queued<T: AsRef<QueuedMessage>>(messages: &[T]) -> MergedQueued {
    let parts: Vec<_> = messages.iter().map(|message| split_attachments(&message.as_ref().text)).collect();
    let texts: Vec<&str> = parts.iter().map(|part| part.text.as_str()).filter(|text| !text.is_empty()).collect();
    let files: Vec<AttachedFile> = parts.iter().flat_map(|part| part.files.iter().cloned()).collect();
    let snippets: Vec<AttachedSnippet> = parts.iter().flat_map(|part| part.snippets.iter().cloned()).collect();
    MergedQueued {
        text: compose_attachments(&texts.join("\n\n"), &files, &snippets),
        images: messages.iter().flat_map(|message| message.as_ref().images.iter().cloned()).collect(),
    }
}

impl AsRef<ConversationItem> for ConversationItem {
    fn as_ref(&self) -> &ConversationItem {
        self
    }
}

impl AsRef<QueuedMessage> for QueuedMessage {
    fn as_ref(&self) -> &QueuedMessage {
        self
    }
}
