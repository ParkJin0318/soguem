use dioxus::prelude::*;
use shared_base::ModuleID;
use shared_protocol::{AppStateValue, IntegrationSettingsPatch, SettingsFormStateValue, SettingsStateValue};

use super::pickers::Suggestions;

pub type Settings = SettingsStateValue;
pub type SettingsPatch = IntegrationSettingsPatch;

pub const GENERAL_PAGE_IDS: &[&str] = &["general", "sidebar", "common"];

pub type PageID = String;

#[derive(Clone, PartialEq)]
pub struct PageContext {
    pub settings: Settings,
    pub change: Callback<SettingsPatch>,
    pub form: Option<SettingsFormStateValue>,
    pub app: Option<AppStateValue>,
    pub suggest: Suggestions,
    pub open: Callback<PageID>,
}

pub fn enabled(settings: &Settings, ids: &[&str]) -> bool {
    ids.iter().any(|id| settings.modules.iter().any(|module: &ModuleID| module == id))
}

pub fn uses_agents(settings: &Settings) -> bool {
    enabled(settings, &["sessions", "meetings"])
}
