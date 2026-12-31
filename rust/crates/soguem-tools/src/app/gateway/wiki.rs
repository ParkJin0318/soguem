use indexmap::IndexMap;
use jskit::{Num, Value, string_enum};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct WikiOperations {
    pub check: &'static str,
    pub index: &'static str,
    pub verify: &'static str,
    pub lint: &'static str,
    pub add: &'static str,
    pub extract: &'static str,
    pub transcribe: &'static str,
    pub setup: &'static str,
    pub hook_page: &'static str,
    pub hook_git: &'static str,
    pub hook_agent: &'static str,
}

pub const WIKI_OPERATIONS: WikiOperations = WikiOperations {
    check: "wiki.check",
    index: "wiki.index",
    verify: "wiki.verify",
    lint: "wiki.lint",
    add: "wiki.add",
    extract: "wiki.extract",
    transcribe: "wiki.transcribe",
    setup: "wiki.setup",
    hook_page: "wiki.hookPage",
    hook_git: "wiki.hookGit",
    hook_agent: "wiki.hookAgent",
};

pub const WIKI_VAULT_FILE: &str = "vault.json";

string_enum! {
    pub enum WikiSetupGroup {
        Extract = "extract",
        Transcribe = "transcribe",
        Web = "web",
    }
}

pub const WIKI_SETUP_GROUPS: &[WikiSetupGroup] = WikiSetupGroup::ALL;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiVaultArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiCheckArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiProblem {
    pub path: String,
    pub line: i64,
    pub msg: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiCheckReply {
    pub problems: Vec<WikiProblem>,
    pub rendered: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiIndexReply {
    pub path: String,
    pub pages: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiVerifyArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiFinding {
    pub path: String,
    pub line: i64,
    pub layer: String,
    pub level: String,
    pub msg: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiVerifyReply {
    pub pages: i64,
    pub findings: Vec<WikiFinding>,
    pub rendered: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiLintArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Num>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiLintPair {
    pub a: String,
    pub b: String,
    pub score: Num,
    pub a_heading: String,
    pub b_heading: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiLintMention {
    pub src: String,
    pub dst: String,
    pub title: String,
    pub count: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiLintReport {
    pub orphans: Vec<String>,
    pub unsourced: Vec<String>,
    pub mentions: Vec<WikiLintMention>,
    pub one_way: Vec<(String, String)>,
    pub same_title: Vec<(String, String)>,
    pub duplicates: Vec<WikiLintPair>,
    pub near: Vec<WikiLintPair>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiLintReply {
    pub report: WikiLintReport,
    pub rendered: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiAddArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename: Option<IndexMap<String, String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiAddResult {
    pub item: String,
    pub files: Vec<String>,
    pub record: IndexMap<String, Value>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiAddReply {
    pub result: WikiAddResult,
    pub rendered: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiToolArgs {
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiToolReply {
    pub code: i64,
    pub stdout: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiSetupArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<WikiSetupGroup>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiSetupReply {
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiPageHookToolInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiPageHookEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_input: Option<WikiPageHookToolInput>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookPageArgs {
    pub event: WikiPageHookEvent,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookReply {
    pub code: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
}

string_enum! {
    pub enum WikiHookAgentEvent {
        Page = "page",
        Report = "report",
    }

    pub enum WikiGitHookState {
        NotVault = "not-vault",
        NotGit = "not-git",
        Current = "current",
        Installed = "installed",
        Updated = "updated",
        Foreign = "foreign",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookAgentArgs {
    pub agent: String,
    pub event: WikiHookAgentEvent,
    pub payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookAgentDefer {
    pub key: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookAgentReply {
    pub code: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defer: Option<WikiHookAgentDefer>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookGitArgs {
    pub start: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHookGitReply {
    pub state: WikiGitHookState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
