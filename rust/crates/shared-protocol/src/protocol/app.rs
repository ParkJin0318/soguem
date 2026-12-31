use serde::{Deserialize, Serialize};
use shared_base::{Locale, SidebarGroup};
pub use shared_base::{ModuleID, SectionGroup};

use crate::models::IntegrationSettings;

pub const LOCALE_TOPIC: &str = "locale";
pub const NOTIFICATION_RETRACT_TOPIC: &str = "notification.retract";

pub type SettingsStateValue = IntegrationSettings;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppModuleValue {
    pub id: ModuleID,
    pub title: String,
    pub description: String,
    pub requires: Vec<ModuleID>,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSectionValue {
    pub id: String,
    pub group: SectionGroup,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateValue {
    pub bootstrapped: bool,
    pub onboarding: bool,
    pub modules: Vec<AppModuleValue>,
    pub sections: Vec<AppSectionValue>,
    pub sidebar: Vec<SidebarGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_notice: Option<String>,
    pub meeting_notices: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocaleStateValue {
    pub locale: Locale,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSaveArgs {
    pub settings: IntegrationSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsCheckArgs {
    pub settings: IntegrationSettings,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsCheckItem {
    pub modules: Vec<ModuleID>,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<SettingsSetupOffer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsTerminalArgs {
    pub settings: IntegrationSettings,
    pub command: String,
}

jskit::string_enum! {
    pub enum SettingsSetupID {
        Transcription = "transcription", Diarization = "diarization", ScreenCapture = "screenCapture", Knowledge = "knowledge", WikiTools = "wikiTools", Desktop = "desktop", DesktopAccess = "desktopAccess", Browser = "browser",
    }
}

pub const SETTINGS_SETUP_IDS: &[SettingsSetupID] = SettingsSetupID::ALL;

jskit::string_enum! {
    pub enum SettingsSetupOfferState { Running = "running", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSetupOffer {
    pub id: SettingsSetupID,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SettingsSetupOfferState>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSetupArgs {
    pub id: SettingsSetupID,
}

jskit::string_enum! {
    pub enum SettingsSetupJobState { Running = "running", Done = "done", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsSetupJob {
    pub id: SettingsSetupID,
    pub state: SettingsSetupJobState,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsSetupStateValue {
    pub jobs: Vec<SettingsSetupJob>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsCheckValue {
    pub items: Vec<SettingsCheckItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsPacksValue {
    pub root: String,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    pub packs: Vec<SettingsPackItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsPackItem {
    pub name: String,
    pub title: String,
    pub description: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsOption {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsSuggestArgs {
    pub modules: Vec<ModuleID>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSuggestValue {
    pub skills: Vec<SettingsOption>,
    pub claude_executable: Vec<SettingsOption>,
    pub agy_executable: Vec<SettingsOption>,
}

jskit::string_enum! {
    pub enum AppUpdateStatus { Off = "off", Idle = "idle", Checking = "checking", Downloading = "downloading", Ready = "ready", Failed = "failed" }
}

pub const APP_UPDATE_STATUSES: &[AppUpdateStatus] = AppUpdateStatus::ALL;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateStateValue {
    pub current: String,
    pub status: AppUpdateStatus,
    pub detail: String,
    pub can_check: bool,
    pub can_restart: bool,
}

jskit::string_enum! {
    pub enum NotificationKind { Notice = "notice", Session = "session" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotificationEvent {
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NotificationRetractEvent {
    pub group: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsFormOption {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsFormHelpOption {
    pub value: String,
    pub label: String,
    pub help: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsFormStateValue {
    pub recording: bool,
    pub model_options: Vec<SettingsFormOption>,
    pub language_options: Vec<SettingsFormOption>,
    pub scheduled_prompt_lead_options: Vec<SettingsFormOption>,
    pub scheduled_prompt_trail_options: Vec<SettingsFormOption>,
    pub theme_mode_options: Vec<SettingsFormOption>,
    pub session_notification_kinds: Vec<SettingsFormHelpOption>,
    pub session_notification_levels: Vec<SettingsFormOption>,
}

pub fn session_notification_group(session_id: &str) -> String {
    format!("session:{session_id}")
}
