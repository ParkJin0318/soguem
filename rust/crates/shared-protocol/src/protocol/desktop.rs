use serde::{Deserialize, Serialize};

pub const DESKTOP_STATUS_TOPIC: &str = "desktop.status";

pub fn desktop_session_topic(session_id: &str) -> String {
    format!("desktop.session:{session_id}")
}

pub fn desktop_open_topic(session_id: &str) -> String {
    format!("desktop.open:{session_id}")
}

jskit::string_enum! {
    pub enum DesktopReadiness { Ready = "ready", Missing = "missing", Denied = "denied", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesktopStatusValue {
    pub state: DesktopReadiness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopAppView {
    pub key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub policy: String,
    pub running: bool,
}

jskit::string_enum! {
    pub enum DesktopActivityTone { Neutral = "neutral", Error = "error" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DesktopActivityView {
    pub id: String,
    pub at: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    pub tone: DesktopActivityTone,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopSessionValue {
    pub apps: Vec<DesktopAppView>,
    pub activity: Vec<DesktopActivityView>,
    pub cursor: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopAppChoice {
    pub name: String,
    pub attached: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopAttachArgs {
    pub id: String,
    pub app: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopDetachArgs {
    pub id: String,
    pub app: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopCursorArgs {
    pub id: String,
    pub on: bool,
}

pub fn empty_desktop_session() -> DesktopSessionValue {
    DesktopSessionValue { apps: Vec::new(), activity: Vec::new(), cursor: true }
}
