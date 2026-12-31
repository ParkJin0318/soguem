use jskit::regex::RegexExt;
use jskit::{re, text};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::wire::names;

pub const SERVER_SERVICE: &str = "soguem.server";

names! {
    pub const SERVER_APP: ServerApp {
        bundle: "soguem-server.app",
        executable: "soguem-server",
    }
}

pub fn server_app_executable(app: &str) -> String {
    format!("{app}/Contents/MacOS/{}", SERVER_APP.executable)
}

pub const SERVER_BUILD_STAMP: &str = "build-id";

pub fn parse_build_stamp(stamp: &str) -> Option<String> {
    let id = text::trim(stamp);
    re!("^[0-9a-f]{12}$").test(id).then(|| id.to_owned())
}

#[derive(Clone, Copy, Debug)]
pub struct ServerExit {
    pub stop: i32,
    pub config: i32,
    pub restart: i32,
}

pub const SERVER_EXIT: ServerExit = ServerExit { stop: 0, config: 2, restart: 75 };

const SOCKET_PATH_LIMIT: usize = 100;

pub fn folder_key(path: &str) -> String {
    let hash = path.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    format!("{hash:08x}")
}

pub fn service_label(home: &str, live_home: &str) -> String {
    if home == live_home { SERVER_SERVICE.to_owned() } else { format!("{SERVER_SERVICE}.{}", folder_key(home)) }
}

pub fn control_socket_path(home: &str, temporary_directory: &str) -> String {
    let inside = format!("{home}/server.sock");
    if inside.len() <= SOCKET_PATH_LIMIT {
        return inside;
    }
    format!("{}/soguem-server-{}.sock", temporary_directory.strip_suffix('/').unwrap_or(temporary_directory), folder_key(home))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum ControlRequest {
    Hello,
    Ping,
    Quitting {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relaunch: Option<bool>,
    },
    Restart,
    #[serde(rename = "helper.stdout")]
    HelperStdout {
        id: String,
        data: String,
    },
    #[serde(rename = "helper.exit")]
    HelperExit {
        id: String,
        code: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ControlMessage {
    Welcome {
        port: u16,
        token: String,
        pid: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build: Option<String>,
    },
    Refused {
        reason: String,
    },
    Pong {
        pid: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        build: Option<String>,
        attended: i64,
        started_at: String,
    },
    #[serde(rename = "quit-ready")]
    QuitReady,
    Restart {
        accepted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    #[serde(rename = "helper.spawn")]
    HelperSpawn {
        id: String,
        args: Vec<String>,
    },
    #[serde(rename = "helper.stdin")]
    HelperStdin {
        id: String,
        data: String,
    },
    #[serde(rename = "helper.close")]
    HelperClose {
        id: String,
    },
}

pub fn parse_control_line<T: DeserializeOwned>(line: &str) -> Option<T> {
    serde_json::from_value(jskit::json::parse(line).filter(serde_json::Value::is_object)?).ok()
}
