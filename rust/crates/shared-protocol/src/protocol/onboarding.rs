use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use shared_content::A2UISurface;

use crate::models::{IntegrationSettings, IntegrationSettingsPatch};
use crate::onboarding::OnboardingField;
use crate::wire::names;

pub const ONBOARDING_DRAFT_TOPIC: &str = "onboarding.draft";
pub const ONBOARDING_CHAT_TOPIC: &str = "onboarding.chat";
pub const ONBOARDING_CHAT_STREAM_EVENT: &str = "onboarding.chat.stream";

names! {
    pub const ONBOARDING_INTENTS: OnboardingIntentNames {
        open: "onboarding.open",
        patch: "onboarding.draft.patch",
        chat_start: "onboarding.chat.start",
        chat_send: "onboarding.chat.send",
        chat_action: "onboarding.chat.action",
        chat_stop: "onboarding.chat.stop",
        start: "onboarding.start",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OnboardingChatAvailability {
    Checking,
    Ready {
        account: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    Unavailable {
        reason: String,
    },
}

jskit::string_enum! {
    pub enum OnboardingSurfaceState { Open = "open", Answered = "answered", Closed = "closed" }
    pub enum OnboardingNoticeTone { Info = "info", Error = "error" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OnboardingChatItem {
    Agent { id: String, text: String },
    Human { id: String, text: String },
    Action { id: String, label: String, changes: Vec<String> },
    Surface { id: String, surface: A2UISurface, state: OnboardingSurfaceState },
    Notice { id: String, text: String, tone: OnboardingNoticeTone },
}

impl OnboardingChatItem {
    pub fn id(&self) -> &str {
        match self {
            Self::Agent { id, .. } | Self::Human { id, .. } | Self::Action { id, .. } | Self::Surface { id, .. } | Self::Notice { id, .. } => id,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingDraftValue {
    pub draft: IntegrationSettings,
    pub checklist: Vec<OnboardingChecklistRow>,
}

jskit::string_enum! {
    pub enum OnboardingChecklistState { Filled = "filled", Empty = "empty", Optional = "optional", Fallback = "fallback" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingChecklistRow {
    pub field: OnboardingField,
    pub label: String,
    pub uses: String,
    pub state: OnboardingChecklistState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingDraftPatchArgs {
    pub patch: IntegrationSettingsPatch,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardingDraftFields {
    pub patch: Map<String, Value>,
}

jskit::string_enum! {
    pub enum OnboardingChatStatus { Idle = "idle", Thinking = "thinking", Waiting = "waiting", Failed = "failed" }
}

jskit::string_enum! {
    pub enum OnboardingStepID { Work = "work", Modules = "modules", Values = "values", Ready = "ready", Start = "start" }
}

jskit::string_enum! {
    pub enum OnboardingStepState { Done = "done", Current = "current", Todo = "todo", Skipped = "skipped" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingStep {
    pub id: OnboardingStepID,
    pub title: String,
    pub state: OnboardingStepState,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardingChatProgress {
    pub modules: i64,
    pub filled: i64,
    pub fields: i64,
    pub steps: Vec<OnboardingStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingChatValue {
    pub availability: OnboardingChatAvailability,
    pub status: OnboardingChatStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    pub items: Vec<OnboardingChatItem>,
    pub progress: OnboardingChatProgress,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardingStreamText {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OnboardingStreamSurface {
    pub id: String,
    pub surface: A2UISurface,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardingChatStreamEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<OnboardingStreamText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<OnboardingStreamSurface>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardingChatSendArgs {
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingChatActionArgs {
    pub surface_id: String,
    pub component_id: String,
    pub data_model: Value,
}
