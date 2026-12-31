use std::rc::Rc;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
pub use shared_session::ReviewSide;
use shared_session::{
    AgentCapabilities, AgentKind, AttachedFile, AttachedSnippet, BackgroundTask, BackgroundTaskList, CommandEntry, ConversationItem, ElicitationAction,
    FieldValue, KeyBindingBlock, LiveSessionPhase, LiveSessionStatus, Notice, PendingInteraction, RewindScope, SessionCardName, SessionExtraOption,
    SessionGrouping, SessionHistoryEntry, SessionListView, SessionModelMenu, SessionPanelName, SessionRowAction, SessionRowIndicator, SessionSearchHit,
    SessionSort, SessionStatusFilter, SideExchange, TaskEntry, TerminalLaunchTarget,
};

pub const SESSIONS_LIVE_TOPIC: &str = "sessions.live";
pub const SESSIONS_ATTENTION_TOPIC: &str = "sessions.attention";
pub const SESSIONS_MOOD_TOPIC: &str = "sessions.mood";
pub const SESSIONS_INPUT_TOPIC: &str = "sessions.input";
pub const SESSIONS_REGISTRY_TOPIC: &str = "sessions.registry";
pub const SESSIONS_LIST_TOPIC: &str = "sessions.list";

pub fn session_topic(id: &str) -> String {
    format!("session:{id}")
}

pub fn session_items_topic(id: &str) -> String {
    format!("session.items:{id}")
}

pub fn session_composer_topic(id: &str) -> String {
    format!("session.composer:{id}")
}

pub fn session_changes_topic(id: &str) -> String {
    format!("session.changes:{id}")
}

pub type SessionCloseReply = Option<SessionCloseConfirmation>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SessionRowTarget {
    Live {
        id: String,
    },
    Past {
        hit: SessionSearchHit,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archived: Option<bool>,
    },
    Registry {
        row: ExternalSessionRow,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SessionPermissionAnswer {
    Allow,
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
    },
    Option {
        option_id: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireImage {
    pub id: String,
    pub media_type: String,
    pub data: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WireQueuedMessage {
    pub id: String,
    pub text: String,
    pub images: Vec<WireImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<AttachedFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippets: Option<Vec<AttachedSnippet>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionsState {
    pub sessions: Vec<LiveSessionSummary>,
    #[serde(default, rename = "focusedSessionID", skip_serializing_if = "Option::is_none")]
    pub focused_session_id: Option<String>,
    pub launch_targets: Vec<TerminalLaunchTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_targets_title: Option<String>,
    pub dormant: Vec<SessionSearchHit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<Vec<SessionSearchHit>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionSummary {
    pub id: String,
    pub title: String,
    pub target: TerminalLaunchTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
    pub is_running: bool,
    pub phase: LiveSessionPhase,
    pub phase_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_error: Option<String>,
    pub pending_count: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_running: Option<i64>,
    pub agent: AgentKind,
    #[serde(default, rename = "parentID", skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionAttentionState {
    pub unseen: Vec<String>,
}

jskit::string_enum! {
    pub enum SessionMoodKind { Needs = "needs", Failed = "failed", Working = "working", Done = "done", Resting = "resting" }
}

pub const SESSION_MOODS: &[SessionMoodKind] = SessionMoodKind::ALL;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMood {
    pub kind: SessionMoodKind,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputPreferences {
    pub vim: bool,
    pub vim_insert_remaps: IndexMap<String, String>,
    pub keybindings: Vec<KeyBindingBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionItemsPatch {
    pub seq: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    pub upsert: Vec<Rc<ConversationItem>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposerInjection {
    pub draft: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prepend: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub images: Option<Vec<WireImage>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<AttachedFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippets: Option<Vec<AttachedSnippet>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_empty: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pastes: Option<IndexMap<i64, String>>,
}

jskit::string_enum! {
    pub enum ExternalSessionOrigin { External = "external", AppHeadless = "appHeadless" }
}

jskit::string_enum! {
    pub enum ExternalSessionStatus { Busy = "busy", Idle = "idle" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSessionRow {
    pub key: String,
    pub agent: AgentKind,
    #[serde(rename = "sessionID")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
    pub origin: ExternalSessionOrigin,
    pub display_name: String,
    pub cwd: String,
    pub directory_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ExternalSessionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    pub can_handoff: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_confirmation: Option<String>,
    pub can_close: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_confirmation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryState {
    pub rows: Vec<ExternalSessionRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionListState {
    pub view: SessionListView,
    pub filtered: bool,
    pub pinned: Vec<SessionListRow>,
    pub groups: Vec<SessionListGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<Vec<SessionListRow>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionListGroup {
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    pub rows: Vec<SessionListRow>,
    pub archivable: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListRow {
    pub key: String,
    pub target: SessionRowTarget,
    pub title: String,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
    pub indicator: SessionRowIndicator,
    pub status_label: String,
    pub badge: i64,
    #[serde(default, rename = "liveID", skip_serializing_if = "Option::is_none")]
    pub live_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    pub actions: Vec<SessionRowAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_key: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionWorktreeList {
    pub groups: Vec<SessionWorktreeGroup>,
    pub removable: i64,
    pub dirty: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionWorktreeGroup {
    pub title: String,
    pub directory: String,
    pub worktrees: Vec<SessionWorktreeRow>,
}

jskit::string_enum! {
    pub enum SessionWorktreeOwnerState { Open = "open", Dormant = "dormant", Archived = "archived" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionWorktreeOwner {
    pub title: String,
    pub state: SessionWorktreeOwnerState,
    pub target: SessionRowTarget,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorktreeRow {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<SessionWorktreeOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionItemsSnapshot {
    pub seq: i64,
    pub items: Vec<Rc<ConversationItem>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionTranscript {
    pub head: SessionHead,
    pub items: Vec<Rc<ConversationItem>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionMentionCandidate {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PromptHistoryItem {
    pub display: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pastes: Option<IndexMap<i64, String>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHead {
    pub pending: Vec<Rc<PendingInteraction>>,
    pub tasks: Vec<TaskEntry>,
    pub status: LiveSessionStatus,
    pub revision: i64,
    pub queued: Vec<WireQueuedMessage>,
    pub background: Vec<BackgroundTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_tasks: Option<BackgroundTaskList>,
    pub id: String,
    pub title: String,
    pub phase: LiveSessionPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_error: Option<String>,
    pub items_seq: i64,
    pub item_count: i64,
    pub commands: Vec<CommandEntry>,
    pub agent: AgentKind,
    pub capabilities: AgentCapabilities,
    pub models: SessionModelMenu,
    pub extra_options: Vec<SessionExtraOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asides: Option<Vec<SideExchange>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionAnswer {
    pub action: ElicitationAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<IndexMap<String, FieldValue>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ComposerCarry {
    pub draft: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<AttachedFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippets: Option<Vec<AttachedSnippet>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pastes: Option<IndexMap<i64, String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionCloseConfirmation {
    pub confirmation: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListViewPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_by: Option<SessionGrouping>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort_by: Option<SessionSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SessionStatusFilter>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsOpenArgs {
    pub directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionOpened {
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsCloseArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard_worktree: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsViewingArgs {
    pub viewer: String,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsFocusArgs {
    pub focused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSubmitArgs {
    pub id: String,
    pub text: String,
    pub images: Vec<WireImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pastes: Option<IndexMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippets: Option<Vec<AttachedSnippet>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSendArgs {
    pub id: String,
    pub text: String,
    pub images: Vec<WireImage>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionAddDirectoryArgs {
    pub id: String,
    pub path: String,
}

jskit::string_enum! {
    pub enum McpApprovalChoice { Use = "use", UseAll = "useAll", Reject = "reject" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMcpApprovalArgs {
    pub id: String,
    #[serde(rename = "requestID")]
    pub request_id: String,
    pub choice: McpApprovalChoice,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionExternalEditorArgs {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionRespondArgs {
    pub id: String,
    #[serde(rename = "requestID")]
    pub request_id: String,
    pub answer: SessionPermissionAnswer,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionAnswerArgs {
    pub id: String,
    #[serde(rename = "requestID")]
    pub request_id: String,
    pub answer: SessionAnswer,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSetModelArgs {
    pub id: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<ComposerCarry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSetOptionArgs {
    pub id: String,
    #[serde(rename = "configID")]
    pub config_id: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSetEffortArgs {
    pub id: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSetPermissionModeArgs {
    pub id: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRenameArgs {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSendQueuedNowArgs {
    pub id: String,
    #[serde(rename = "messageID")]
    pub message_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionEditQueuedArgs {
    pub id: String,
    #[serde(rename = "messageID")]
    pub message_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionDropQueuedArgs {
    pub id: String,
    #[serde(rename = "messageID")]
    pub message_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionAddNoticeArgs {
    pub id: String,
    pub notice: Notice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionResumeArgs {
    pub id: String,
    pub entry: SessionHistoryEntry,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionForkArgs {
    pub id: String,
    #[serde(default, rename = "beforeItemID", skip_serializing_if = "Option::is_none")]
    pub before_item_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRewindPreviewArgs {
    pub id: String,
    #[serde(rename = "itemID")]
    pub item_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionRewindArgs {
    pub id: String,
    #[serde(rename = "itemID")]
    pub item_id: String,
    pub scope: RewindScope,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionCardArgs {
    pub id: String,
    pub card: SessionCardName,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionPanelArgs {
    pub id: String,
    pub panel: SessionPanelName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argument: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionPanelActionArgs {
    pub id: String,
    pub panel: SessionPanelName,
    #[serde(rename = "rowID")]
    pub row_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionStopBackgroundArgs {
    pub id: String,
    #[serde(rename = "taskID")]
    pub task_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionBackgroundOutputArgs {
    pub id: String,
    #[serde(rename = "taskID")]
    pub task_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionBackgroundOutputReply {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionSubagentTranscriptArgs {
    pub id: String,
    #[serde(rename = "toolUseID")]
    pub tool_use_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionFilesArgs {
    pub id: String,
    pub query: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionAsideArgs {
    pub id: String,
    pub question: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPeersArgs {
    pub id: String,
    pub query: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPeerSnippetArgs {
    pub id: String,
    #[serde(rename = "peerID")]
    pub peer_id: String,
}

jskit::string_enum! {
    pub enum PromptHistoryScope { Project = "project", Everywhere = "everywhere" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPromptHistoryArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<PromptHistoryScope>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionImageArgs {
    pub id: String,
    #[serde(rename = "imageID")]
    pub image_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPreviewStartArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPreviewStopArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionChangesWatchArgs {
    pub id: String,
    pub viewer: String,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionFileDiffArgs {
    pub id: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionFileArgs {
    pub id: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFileSaveArgs {
    pub id: String,
    pub path: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_stamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionChangesScopeArgs {
    pub id: String,
    pub scope: String,
}

jskit::string_enum! {
    pub enum SessionGitActionKind { Commit = "commit" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionGitActionArgs {
    pub id: String,
    pub action: SessionGitActionKind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionReviewAddArgs {
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ReviewSide>,
    pub line_text: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionReviewEditArgs {
    pub id: String,
    #[serde(rename = "commentID")]
    pub comment_id: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionReviewRemoveArgs {
    pub id: String,
    #[serde(rename = "commentID")]
    pub comment_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsArchiveArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard_worktree: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsArchiveGroupArgs {
    pub group_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsArchiveGroupReply {
    pub archived: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsPinArgs {
    #[serde(rename = "sessionID")]
    pub session_id: String,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsListViewArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<SessionListViewPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsWorktreeRemoveArgs {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsWorktreesCleanupArgs {
    pub include_dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsWorktreesCleanupReply {
    pub removed: i64,
    pub kept: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsSpawnTaskArgs {
    #[serde(rename = "taskID")]
    pub task_id: String,
    pub title: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsUnarchiveArgs {
    #[serde(rename = "sessionID")]
    pub session_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsDormantDismissArgs {
    #[serde(rename = "sessionID")]
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard_worktree: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsSearchArgs {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsContinueArgs {
    pub directory: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsResumePastArgs {
    #[serde(rename = "sessionID")]
    pub session_id: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsTranscriptArgs {
    #[serde(rename = "sessionID")]
    pub session_id: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
}

jskit::string_enum! {
    pub enum RegistryViewer { Session = "session", Phone = "phone" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionsRegistryWatchArgs {
    pub viewer: RegistryViewer,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsRegistryHandoffArgs {
    pub key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsRegistryCloseArgs {
    pub key: String,
}
