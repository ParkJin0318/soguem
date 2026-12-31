use std::sync::LazyLock;

use indexmap::IndexSet;
use jskit::{json, text};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared_base::{DEFAULT_LOCALE, LOCALES, Locale, MODULE_IDS, ModuleID, SidebarGroup, default_sidebar, normalize_sidebar, resolve_modules};
use shared_session::{LEGACY_AGENT_KIND, LimitRange, ModelRef, WORKER_LIMIT, parse_model_key};
use zodlite::{Schema, array, boolean, enumeration, number, object, shape, string};

use super::claude_model::{CLAUDE_MODELS, ClaudeModel, DEFAULT_CLAUDE_MODEL};

pub const INTEGRATION_SETTINGS_ID: &str = "integration-settings";

const DEFAULT_HOLIDAY_ICS_URL: &str = "https://calendar.google.com/calendar/ical/ko.south_korea%23holiday%40group.v.calendar.google.com/public/basic.ics";

jskit::string_enum! {
    pub enum ThemeMode { System = "system", Light = "light", Dark = "dark" }
    pub enum SessionNotificationLevel { Off = "off", Badge = "badge", Banner = "banner" }
    pub enum SessionNotificationKind { Permission = "permission", Idle = "idle", Question = "question" }
}

pub const THEME_MODES: &[ThemeMode] = ThemeMode::ALL;
pub const SESSION_NOTIFICATION_LEVELS: &[SessionNotificationLevel] = SessionNotificationLevel::ALL;
pub const SESSION_NOTIFICATION_KINDS: &[SessionNotificationKind] = SessionNotificationKind::ALL;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeSettings {
    pub mode: ThemeMode,
}

const DEFAULT_THEME: ThemeSettings = ThemeSettings { mode: ThemeMode::System };

impl Default for ThemeSettings {
    fn default() -> Self {
        DEFAULT_THEME
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionNotificationLevels {
    pub permission: SessionNotificationLevel,
    pub idle: SessionNotificationLevel,
    pub question: SessionNotificationLevel,
}

const DEFAULT_SESSION_NOTIFICATIONS: SessionNotificationLevels = SessionNotificationLevels {
    permission: SessionNotificationLevel::Banner,
    idle: SessionNotificationLevel::Banner,
    question: SessionNotificationLevel::Banner,
};

impl Default for SessionNotificationLevels {
    fn default() -> Self {
        DEFAULT_SESSION_NOTIFICATIONS
    }
}

impl SessionNotificationLevels {
    pub fn get(&self, kind: SessionNotificationKind) -> SessionNotificationLevel {
        match kind {
            SessionNotificationKind::Permission => self.permission,
            SessionNotificationKind::Idle => self.idle,
            SessionNotificationKind::Question => self.question,
        }
    }

    pub fn with(mut self, kind: SessionNotificationKind, level: SessionNotificationLevel) -> Self {
        match kind {
            SessionNotificationKind::Permission => self.permission = level,
            SessionNotificationKind::Idle => self.idle = level,
            SessionNotificationKind::Question => self.question = level,
        }
        self
    }
}

pub const SESSION_TEXT_SIZE: LimitRange = LimitRange { min: 12, max: 18, default: 15 };

pub const DEFAULT_LOCAL_MODEL_URL: &str = "http://127.0.0.1:8181/v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduledPromptMinutes {
    pub lead_minutes: i64,
    pub trail_minutes: i64,
}

pub const DEFAULT_SCHEDULED_PROMPT: ScheduledPromptMinutes = ScheduledPromptMinutes { lead_minutes: 1, trail_minutes: 3 };
pub const SCHEDULED_PROMPT_MAX_MINUTES: i64 = 120;

macro_rules! settings {
    ($($(#[$meta:meta])* $name:ident: $kind:ty = $default:expr;)+) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct IntegrationSettings {
            pub id: String,
            $($(#[$meta])* pub $name: $kind,)+
        }

        impl Default for IntegrationSettings {
            fn default() -> Self {
                IntegrationSettings { id: INTEGRATION_SETTINGS_ID.to_owned(), $($name: $default,)+ }
            }
        }

        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct IntegrationSettingsPatch {
            $($(#[$meta])* #[serde(skip_serializing_if = "Option::is_none")] pub $name: Option<$kind>,)+
        }

        impl IntegrationSettings {
            pub fn patched(mut self, patch: IntegrationSettingsPatch) -> Self {
                $(if let Some(value) = patch.$name {
                    self.$name = value;
                })+
                self
            }
        }
    };
}

settings! {
    soguem_repo_path: String = String::new();
    claude_executable: String = "claude".to_owned();
    agy_executable: String = "agy".to_owned();
    local_executable: String = String::new();
    #[serde(rename = "localModelURL")]
    local_model_url: String = DEFAULT_LOCAL_MODEL_URL.to_owned();
    claude_model: ClaudeModel = DEFAULT_CLAUDE_MODEL;
    summary_model: String = String::new();
    transcription_language: String = "ko".to_owned();
    transcription_glossary: String = String::new();
    boost_input_volume: bool = true;
    scheduled_prompt_enabled: bool = true;
    scheduled_prompt_lead_minutes: i64 = DEFAULT_SCHEDULED_PROMPT.lead_minutes;
    scheduled_prompt_trail_minutes: i64 = DEFAULT_SCHEDULED_PROMPT.trail_minutes;
    #[serde(rename = "calendarICSURL")]
    calendar_ics_url: String = String::new();
    #[serde(rename = "holidayICSURL")]
    holiday_ics_url: String = DEFAULT_HOLIDAY_ICS_URL.to_owned();
    modules: Vec<ModuleID> = MODULE_IDS.clone();
    locale: Locale = DEFAULT_LOCALE;
    theme: ThemeSettings = DEFAULT_THEME;
    sidebar: Vec<SidebarGroup> = default_sidebar();
    vault_path: String = String::new();
    voice_skill: String = String::new();
    session_notifications: SessionNotificationLevels = DEFAULT_SESSION_NOTIFICATIONS;
    session_prewarm: bool = true;
    session_worker_limit: i64 = WORKER_LIMIT.default;
    session_text_size: i64 = SESSION_TEXT_SIZE.default;
    packs_off: Vec<String> = Vec::new();
    remote_allowed_logins: Vec<String> = Vec::new();
    remote_allow_localhost: bool = true;
}

pub fn new_integration_settings(init: IntegrationSettingsPatch) -> IntegrationSettings {
    IntegrationSettings::default().patched(init)
}

pub fn summary_model_ref(settings: &IntegrationSettings) -> ModelRef {
    parse_model_key(text::trim(&settings.summary_model)).unwrap_or_else(|| ModelRef { agent: LEGACY_AGENT_KIND, model: settings.claude_model.to_string() })
}

fn current_pack_name(name: &str) -> String {
    match name {
        "calendar" | "meeting" | "knowledge" | "genui" => format!("soguem-{name}"),
        name => name.to_owned(),
    }
}

fn complete(saved: Value) -> Value {
    let mut patch: IntegrationSettingsPatch = serde_json::from_value(saved).expect("the shape is checked before the transform");
    patch.modules = patch.modules.map(|modules| resolve_modules(&modules));
    patch.sidebar = Some(normalize_sidebar(patch.sidebar.as_deref()));
    patch.packs_off = patch.packs_off.map(|names| {
        let names: IndexSet<String> = names.iter().map(|name| text::trim(name)).filter(|name| !name.is_empty()).map(current_pack_name).collect();
        names.into_iter().collect()
    });
    json::to_value(new_integration_settings(patch))
}

static INTEGRATION_SETTINGS: LazyLock<Schema> = LazyLock::new(|| {
    let text = || string().optional();
    let minutes = |least: i32| number().int().min(least).max(SCHEDULED_PROMPT_MAX_MINUTES as f64).optional().catch_absent();
    let range = |limit: LimitRange| number().int().min(limit.min as f64).max(limit.max as f64).optional().catch_absent();
    let names = || array(string()).optional().catch_absent();
    let level = |fallback: SessionNotificationLevel| enumeration(SESSION_NOTIFICATION_LEVELS).catch(fallback.as_str());
    object(shape! {
        "soguemRepoPath": text(),
        "claudeExecutable": text(),
        "agyExecutable": text(),
        "localExecutable": text(),
        "localModelURL": text(),
        "claudeModel": enumeration(CLAUDE_MODELS).optional().catch_absent(),
        "summaryModel": text().catch_absent(),
        "transcriptionLanguage": text(),
        "transcriptionGlossary": text(),
        "boostInputVolume": boolean().optional(),
        "scheduledPromptEnabled": boolean().optional(),
        "scheduledPromptLeadMinutes": minutes(0),
        "scheduledPromptTrailMinutes": minutes(1),
        "calendarICSURL": text(),
        "holidayICSURL": text(),
        "modules": array(string()).optional(),
        "locale": enumeration(LOCALES).optional().catch_absent(),
        "theme": object(shape! { "mode": enumeration(THEME_MODES).catch(DEFAULT_THEME.mode.as_str()) }).optional().catch_absent(),
        "sidebar": array(object(shape! { "id": string(), "title": string(), "sections": array(string()) })).optional().catch_absent(),
        "vaultPath": text(),
        "voiceSkill": text(),
        "sessionNotifications": object(shape! {
            "permission": level(DEFAULT_SESSION_NOTIFICATIONS.permission),
            "idle": level(DEFAULT_SESSION_NOTIFICATIONS.idle),
            "question": level(DEFAULT_SESSION_NOTIFICATIONS.question),
        }).partial().optional().catch_absent(),
        "sessionPrewarm": boolean().optional().catch_absent(),
        "sessionWorkerLimit": range(WORKER_LIMIT),
        "sessionTextSize": range(SESSION_TEXT_SIZE),
        "packsOff": names(),
        "remoteAllowedLogins": names(),
        "remoteAllowLocalhost": boolean().optional().catch_absent(),
    })
    .transform(complete)
});

pub fn integration_settings_schema() -> Schema {
    INTEGRATION_SETTINGS.clone()
}
