use serde::{Deserialize, Serialize};

pub mod calendar;
pub mod knowledge;
pub mod meeting;
pub mod remote;
pub mod server;
pub mod session;

pub use calendar::*;
pub use knowledge::*;
pub use meeting::*;
pub use remote::*;
pub use server::*;
pub use session::*;

pub const APP_ENDPOINT_FILE: &str = "cli-endpoint.json";
pub const SERVER_SESSION_ENV: &str = "SOGUEM_SERVER_SESSION";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppEndpoint {
    pub port: i64,
    pub token: String,
    pub pid: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct AppOperations {
    pub calendar_events: &'static str,
    pub meeting_list: &'static str,
    pub meeting_show: &'static str,
    pub meeting_export: &'static str,
    pub meeting_rename: &'static str,
    pub meeting_rename_speaker: &'static str,
    pub meeting_delete: &'static str,
    pub knowledge_search: &'static str,
    pub knowledge_get: &'static str,
    pub knowledge_status: &'static str,
    pub knowledge_links: &'static str,
    pub knowledge_pairs: &'static str,
    pub knowledge_sync: &'static str,
    pub knowledge_library_add: &'static str,
    pub knowledge_library_remove: &'static str,
    pub knowledge_library_list: &'static str,
    pub server_setup: &'static str,
    pub packs_status: &'static str,
    pub packs_link: &'static str,
    pub session_gate: &'static str,
    pub remote_status: &'static str,
    pub remote_serve: &'static str,
    pub remote_pair: &'static str,
    pub remote_pair_reset: &'static str,
}

pub const APP_OPERATIONS: AppOperations = AppOperations {
    calendar_events: "calendar.events",
    meeting_list: "meeting.list",
    meeting_show: "meeting.show",
    meeting_export: "meeting.export",
    meeting_rename: "meeting.rename",
    meeting_rename_speaker: "meeting.renameSpeaker",
    meeting_delete: "meeting.delete",
    knowledge_search: "knowledge.search",
    knowledge_get: "knowledge.get",
    knowledge_status: "knowledge.status",
    knowledge_links: "knowledge.links",
    knowledge_pairs: "knowledge.pairs",
    knowledge_sync: "knowledge.sync",
    knowledge_library_add: "knowledge.library.add",
    knowledge_library_remove: "knowledge.library.remove",
    knowledge_library_list: "knowledge.library.list",
    server_setup: "server.setup",
    packs_status: "packs.status",
    packs_link: "packs.link",
    session_gate: "session.gate",
    remote_status: "remote.status",
    remote_serve: "remote.serve",
    remote_pair: "remote.pair",
    remote_pair_reset: "remote.pair.reset",
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IDArgs {
    pub id: String,
}
