use indexmap::IndexMap;
use jskit::Num;
use serde::{Deserialize, Serialize};

pub const KNOWLEDGE_TOPIC: &str = "knowledge";

jskit::string_enum! {
    pub enum KnowledgeSourceName { Wiki = "wiki", Meeting = "meeting", Session = "session", Library = "library" }
}

pub const KNOWLEDGE_SOURCES: &[KnowledgeSourceName] = KnowledgeSourceName::ALL;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeSearchArgs {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<KnowledgeSourceName>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub k: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerank: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_weight: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeSourceStatus {
    pub name: KnowledgeSourceName,
    pub label: String,
    pub documents: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeIndexing {
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeIndexStatus {
    pub sources: Vec<KnowledgeSourceStatus>,
    pub chunks: i64,
    pub dense_chunks: i64,
    pub embedded_chunks: i64,
    pub embedding: bool,
    pub rerank: bool,
    pub indexing: KnowledgeIndexing,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeTextPart {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeTarget {
    pub section: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<IndexMap<String, String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeHitValue {
    pub id: String,
    pub source: KnowledgeSourceName,
    pub source_label: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    pub snippet: Vec<KnowledgeTextPart>,
    pub excerpt: Vec<KnowledgeTextPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<KnowledgeTarget>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGroupValue {
    pub source: KnowledgeSourceName,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub hits: Vec<KnowledgeHitValue>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeSearchValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<KnowledgeHitValue>,
    pub groups: Vec<KnowledgeGroupValue>,
    pub mode_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeStateSource {
    pub name: KnowledgeSourceName,
    pub label: String,
    pub documents: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_request: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeStateStatus {
    pub sources: Vec<KnowledgeStateSource>,
    pub chunks: i64,
    pub dense_chunks: i64,
    pub embedded_chunks: i64,
    pub embedding: bool,
    pub rerank: bool,
    pub indexing: KnowledgeIndexing,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeStateValue {
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<KnowledgeStateStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeGetArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeDocumentValue {
    pub id: String,
    pub source: KnowledgeSourceName,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub text: String,
    pub offset: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<i64>,
    pub total: i64,
}
