use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCompanionValue {
    pub rel_path: String,
    pub file_path: String,
    pub size_label: String,
}

jskit::string_enum! {
    pub enum PluginDocumentKind { Agent = "agent", Skill = "skill" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginDocumentList {
    pub label: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginUnknownField {
    pub key: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDocumentSummaryValue {
    pub id: String,
    #[serde(rename = "packID")]
    pub pack_id: String,
    pub kind: PluginDocumentKind,
    pub kind_label: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub file_path: String,
    pub modified_at: String,
    pub chips: Vec<String>,
    pub lists: Vec<PluginDocumentList>,
    pub unknown: Vec<PluginUnknownField>,
    pub companions: Vec<PluginCompanionValue>,
}

jskit::string_enum! {
    pub enum PluginPackScope { Pack = "pack", User = "user" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPackValue {
    pub id: String,
    pub scope: PluginPackScope,
    pub title: String,
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub counts_label: String,
    pub agents: Vec<PluginDocumentSummaryValue>,
    pub skills: Vec<PluginDocumentSummaryValue>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginsStateValue {
    pub catalog: Option<Vec<PluginPackValue>>,
    pub users: Vec<PluginPackValue>,
    pub refreshing: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginDocumentArgs {
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginDocumentValue {
    pub id: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginSearchArgs {
    pub query: String,
}
