use serde::{Deserialize, Serialize};
use shared_base::t;

jskit::string_enum! {
    pub enum ClaudeSessionStatus { Busy = "busy", Idle = "idle" }
    pub enum ClaudeSessionOrigin { TabOwned = "tabOwned", External = "external", AppHeadless = "appHeadless" }
}

pub const CLAUDE_SESSION_STATUSES: &[ClaudeSessionStatus] = ClaudeSessionStatus::ALL;
pub const CLAUDE_SESSION_ORIGINS: &[ClaudeSessionOrigin] = ClaudeSessionOrigin::ALL;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeSessionRecord {
    pub pid: i64,
    #[serde(rename = "sessionID")]
    pub session_id: String,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ClaudeSessionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrypoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proc_start: Option<String>,
}

pub fn new_claude_session_record(init: ClaudeSessionRecord) -> ClaudeSessionRecord {
    init
}

pub fn origin_display_name(origin: ClaudeSessionOrigin) -> String {
    match origin {
        ClaudeSessionOrigin::TabOwned => t!("Opened in this tab"),
        ClaudeSessionOrigin::External => t!("External sessions"),
        ClaudeSessionOrigin::AppHeadless => t!("Run by the app"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeSessionRow {
    pub record: ClaudeSessionRecord,
    pub origin: ClaudeSessionOrigin,
    pub display_name: String,
    pub directory_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeSessionGroup {
    pub origin: ClaudeSessionOrigin,
    pub rows: Vec<ClaudeSessionRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClaudeSessionAction {
    ShowTabSession,
    Handoff,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClaudeSessionCloseAction {
    CloseTabSession,
    SignalProcess,
}
