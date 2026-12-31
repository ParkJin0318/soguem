use serde::{Deserialize, Serialize};
use shared_content::{WikiFileKind, WikiGraphNode};
pub use shared_content::{WikiGraphEdge, WikiGraphNodeKind};

use super::knowledge::KnowledgeTextPart;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum WikiLinkResolution {
    Page {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fragment: Option<String>,
    },
    Reveal {
        path: String,
    },
    Open {
        path: String,
    },
    Broken {
        message: String,
    },
    External,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiImageValue {
    pub src: String,
}
pub type WikiGraphNodeValue = WikiGraphNode;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiPageRef {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WikiFileRef {
    pub id: String,
    pub title: String,
    pub kind: WikiFileKind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiTreeNode {
    pub name: String,
    pub rel_path: String,
    pub folders: Vec<WikiTreeNode>,
    pub pages: Vec<WikiPageRef>,
    pub files: Vec<WikiFileRef>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiStateValue {
    pub available: bool,
    pub refreshing: bool,
    pub tree: Option<WikiTreeNode>,
    pub revision: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiPageArgs {
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiPageText {
    pub content: String,
    pub language: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiMetadataRow {
    pub key: String,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiPageValue {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<WikiImageValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<WikiPageText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Vec<WikiOutlineItem>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html_plain: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable_reason: Option<String>,
    pub metadata: Vec<WikiMetadataRow>,
    pub backlinks: Vec<WikiPageRef>,
    pub outgoing: Vec<WikiPageRef>,
    pub broken: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiOutlineItem {
    pub level: i64,
    pub text: String,
    pub anchor: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiLinkPreview {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiImageArgs {
    pub from: String,
    pub href: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiSearchArgs {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerank: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiSearchHitValue {
    pub id: String,
    pub title: String,
    pub snippet: Vec<KnowledgeTextPart>,
}

jskit::string_enum! {
    pub enum WikiGraphScope { Wiki = "wiki", Vault = "vault" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiGraphArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<WikiGraphScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_unresolved: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_orphans: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiGraphValue {
    pub nodes: Vec<WikiGraphNodeValue>,
    pub edges: Vec<WikiGraphEdge>,
    pub stats_label: String,
    pub empty_title: String,
    pub empty_message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WikiResolveLinkArgs {
    pub from: String,
    pub href: String,
}
