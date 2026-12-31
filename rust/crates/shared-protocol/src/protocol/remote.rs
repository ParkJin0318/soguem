use std::sync::LazyLock;

use jskit::regex::{Regex, js};
use serde::{Deserialize, Serialize};

use super::app::LOCALE_TOPIC;
use crate::wire::names;

pub const REMOTE_PORT: u16 = 47615;
pub const REMOTE_SOCKET_PATH: &str = "/api/stream";
pub const REMOTE_TOPIC: &str = "remote";
pub const REMOTE_PAIR_PATH: &str = "/api/pair";
pub const REMOTE_VIEWING_LEASE_MS: i64 = 45_000;

pub static REMOTE_PAIR_CODE: LazyLock<Regex> = LazyLock::new(|| js("^[0-9]{6}$", ""));

names! {
    pub const REMOTE_INTENTS: RemoteIntentNames {
        refresh: "remote.refresh",
        serve: "remote.serve",
        device_remove: "remote.device.remove",
        push_key: "remote.push.key",
        push_subscribe: "remote.push.subscribe",
        push_test: "remote.push.test",
        viewing: "remote.viewing",
        pair_start: "remote.pair.start",
        pair_reset: "remote.pair.reset",
    }
}

names! {
    pub const REMOTE_PUSH_PATHS: RemotePushPaths {
        key: "/api/push/key",
        resubscribe: "/api/push/resubscribe",
    }
}

const TOPIC_PREFIXES: [&str; 3] = ["sessions.", "session:", "session."];
const TOPIC_NAMES: [&str; 1] = [LOCALE_TOPIC];
const INTENT_PREFIXES: [&str; 3] = ["sessions.", "session.", "remote.push."];
const INTENT_NAMES: [&str; 1] = [REMOTE_INTENTS.viewing];
const INTENT_DENIED: [&str; 1] = ["sessions.focus"];

pub fn remote_allows_topic(topic: &str) -> bool {
    TOPIC_NAMES.contains(&topic) || TOPIC_PREFIXES.iter().any(|prefix| topic.starts_with(prefix))
}

pub fn remote_allows_intent(name: &str) -> bool {
    !INTENT_DENIED.contains(&name) && (INTENT_NAMES.contains(&name) || INTENT_PREFIXES.iter().any(|prefix| name.starts_with(prefix)))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemotePhone {
    pub name: String,
    pub online: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTailscale {
    pub installed: bool,
    pub logged_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_name: Option<String>,
    pub https_enabled: bool,
    pub phones: Vec<RemotePhone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteServe {
    pub configured: bool,
    pub funnel: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDevice {
    pub id: String,
    pub label: String,
    pub subscribed: bool,
    pub last_seen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePairCode {
    pub code: String,
    pub expires_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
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
    pub pairing: Option<RemotePairCode>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemotePairState {
    pub paired: bool,
}

jskit::string_enum! {
    pub enum RemotePairResult { Paired = "paired", Wrong = "wrong", Expired = "expired" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemotePushKeys {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemotePushSubscription {
    pub endpoint: String,
    pub keys: RemotePushKeys,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePushSubscribeArgs {
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub subscription: RemotePushSubscription,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemotePushTestReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteViewingArgs {
    pub device_id: String,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemotePushPayload {
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    pub url: String,
    #[serde(default, rename = "sessionID", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteServeReply {
    pub ok: bool,
    pub output: String,
    pub status: RemoteStatus,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDeviceArgs {
    pub device_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePushKeyReply {
    pub public_key: String,
}
