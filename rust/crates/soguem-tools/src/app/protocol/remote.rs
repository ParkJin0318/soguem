use serde::{Deserialize, Serialize};
use shared_protocol::{RemoteDevice, RemoteServe, RemoteTailscale};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConfirmArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRemotePairing {
    pub expires_at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRemoteStatus {
    pub listening: bool,
    pub port: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub pwa_available: bool,
    pub tailscale: RemoteTailscale,
    pub serve: RemoteServe,
    pub allowed_logins: Vec<String>,
    pub devices: Vec<RemoteDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<AppRemotePairing>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRemoteServe {
    pub ok: bool,
    pub output: String,
    pub status: AppRemoteStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRemotePair {
    pub code: String,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}
