use indexmap::IndexMap;
use jskit::json;
use jskit::text::trim_start;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared_base::t;
use url::Url;

use crate::json_value::{jarr, jbool, jget, jint, jobj, jstr, jstring, jstrings};

pub const LAUNCH_FILE: &str = ".claude/launch.json";
pub const PREVIEW_MCP_SERVER: &str = "preview";
pub const PREVIEW_SERVER_LIMIT: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchConfiguration {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_executable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_port: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_verify: Option<bool>,
    pub configurations: Vec<LaunchConfiguration>,
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        let next = rest.clone().next();
        if in_string {
            out.push(c);
            if c == '\\' {
                out.extend(rest.next());
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '/' && next == Some('/') {
            rest.by_ref().find(|c| *c == '\n');
            out.push('\n');
        } else if c == '/' && next == Some('*') {
            rest.next();
            let comment = rest.as_str();
            rest = comment.find("*/").map_or("", |end| &comment[end + 2..]).chars();
        } else {
            in_string = c == '"';
            out.push(c);
        }
    }
    out
}

fn strip_trailing_commas(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (comma, _) in text.match_indices(',') {
        if trim_start(&text[comma + 1..]).starts_with(['}', ']']) {
            out.push_str(&text[at..comma]);
            at = comma + 1;
        }
    }
    out.push_str(&text[at..]);
    out
}

fn launch_configuration(entry: &Value, index: usize) -> Option<LaunchConfiguration> {
    jobj(entry)?;
    let text = |key: &str| jstring(jget(entry, &[key]));
    let strings = |key: &str| jarr(jget(entry, &[key])).map(|_| jstrings(jget(entry, &[key])));
    let config = LaunchConfiguration {
        name: text("name").unwrap_or_else(|| format!("server-{}", index + 1)),
        runtime_executable: text("runtimeExecutable"),
        runtime_args: strings("runtimeArgs"),
        port: jint(jget(entry, &["port"])),
        cwd: text("cwd"),
        env: jobj(jget(entry, &["env"])).map(|env| env.iter().filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect()),
        auto_port: jbool(jget(entry, &["autoPort"])),
        program: text("program"),
        args: strings("args"),
        url: text("url"),
    };
    (config.runtime_executable.is_some() || config.program.is_some() || config.url.is_some()).then_some(config)
}

pub fn parse_launch_file(text: &str) -> Result<LaunchFile, String> {
    let parsed = json::read(&strip_trailing_commas(&strip_comments(text))).map_err(|error| t!("Couldn't read launch.json: {error}", error = error))?;
    Ok(LaunchFile {
        version: jstr(jget(&parsed, &["version"])).map(str::to_owned),
        auto_verify: jbool(jget(&parsed, &["autoVerify"])),
        configurations: jarr(jget(&parsed, &["configurations"]))
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, entry)| launch_configuration(entry, index))
            .collect(),
    })
}

pub fn is_local_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]" | "::1")))
}

jskit::string_enum! {
    pub enum PreviewServerStatus { Starting = "starting", Running = "running", Stopped = "stopped", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewServerState {
    pub name: String,
    pub status: PreviewServerStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewState {
    pub configurations: Vec<String>,
    pub detected: bool,
    pub servers: Vec<PreviewServerState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

pub fn preview_topic(session_id: &str) -> String {
    format!("session.preview:{session_id}")
}
