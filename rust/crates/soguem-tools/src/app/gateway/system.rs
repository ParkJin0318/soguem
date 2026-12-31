use indexmap::IndexMap;
use jskit::string_enum;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct SystemOperations {
    pub doctor: &'static str,
    pub server_status: &'static str,
    pub server_stop: &'static str,
    pub server_restart: &'static str,
    pub voice: &'static str,
}

pub const SYSTEM_OPERATIONS: SystemOperations = SystemOperations {
    doctor: "system.doctor",
    server_status: "system.server.status",
    server_stop: "system.server.stop",
    server_restart: "system.server.restart",
    voice: "system.voice",
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSkill {
    pub skill: Option<String>,
    pub path: Option<String>,
}

pub const DOCTOR_GROUPS: &[&str] = &["env"];

string_enum! {
    pub enum DoctorStatus {
        Ok = "ok",
        Warn = "warn",
        Fail = "fail",
        Skip = "skip",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheck {
    pub name: String,
    pub status: DoctorStatus,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<IndexMap<String, String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoctorShellEnv {
    pub names: &'static [&'static str],
    pub secret: bool,
}

pub const DOCTOR_SHELL_ENV: &[DoctorShellEnv] = &[
    DoctorShellEnv { names: &["HTTPS_PROXY", "https_proxy"], secret: false },
    DoctorShellEnv { names: &["HTTP_PROXY", "http_proxy"], secret: false },
    DoctorShellEnv { names: &["NO_PROXY", "no_proxy"], secret: false },
    DoctorShellEnv { names: &["NODE_TLS_REJECT_UNAUTHORIZED"], secret: false },
    DoctorShellEnv { names: &["NODE_EXTRA_CA_CERTS"], secret: false },
    DoctorShellEnv { names: &["SOGUEM_CLI_CA_BUNDLE"], secret: false },
    DoctorShellEnv { names: &["SOGUEM_CLI_CA_AUTO"], secret: false },
    DoctorShellEnv { names: &["SOGUEM_CLI_CACHE_DIR"], secret: false },
];

pub fn doctor_env_snapshot(env: &IndexMap<String, String>) -> IndexMap<String, String> {
    DOCTOR_SHELL_ENV
        .iter()
        .filter_map(|entry| {
            let value = entry.names.iter().filter_map(|name| env.get(*name)).find(|found| !found.is_empty())?;
            Some((entry.names[0].to_owned(), if entry.secret { "set".to_owned() } else { value.clone() }))
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub label: String,
    pub installed: bool,
    pub loaded: bool,
    pub home: String,
    pub reachable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attended: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfirmArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerLeaving {
    pub label: String,
    pub pid: i64,
}
