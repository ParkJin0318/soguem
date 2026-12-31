use jskit::string_enum;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerSetupArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modules: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<bool>,
}

string_enum! {
    pub enum AppServerSetupJobState {
        Running = "running",
        Done = "done",
        Failed = "failed",
    }

    pub enum AppPackLinkState {
        Linked = "linked",
        Missing = "missing",
        Off = "off",
        AppOnly = "appOnly",
        Blocked = "blocked",
        Unknown = "unknown",
    }

    pub enum AppAgentPackState {
        Linked = "linked",
        Missing = "missing",
        Stale = "stale",
        Blocked = "blocked",
    }
}

pub const APP_PACK_LINK_STATES: &[AppPackLinkState] = AppPackLinkState::ALL;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppServerSetupJob {
    pub id: String,
    pub state: AppServerSetupJobState,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppServerSetup {
    pub saved: bool,
    pub restarting: bool,
    pub vault_path: String,
    pub modules: Vec<String>,
    pub jobs: Vec<AppServerSetupJob>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPackLinkRow {
    pub name: String,
    pub state: AppPackLinkState,
    pub label: String,
    pub link: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppAgentPackRow {
    pub name: String,
    pub state: AppAgentPackState,
    pub label: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppAgentPacks {
    pub agent: String,
    pub directory: String,
    pub rows: Vec<AppAgentPackRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPackLinks {
    pub skills_dir: String,
    pub packs_root: String,
    pub rows: Vec<AppPackLinkRow>,
    pub stale: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<AppAgentPacks>>,
}
