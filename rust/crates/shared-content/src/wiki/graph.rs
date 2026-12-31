use serde::{Deserialize, Serialize};
use zodlite::{Schema, array, boolean, enumeration, number, object, shape, string};

pub struct WikiScope;

impl WikiScope {
    pub const ROOT: &'static str = "wiki";
    pub const UNRESOLVED_ID_PREFIX: &'static str = "?";
}

jskit::string_enum! {
    pub enum WikiGraphNodeKind { Page = "page", Unresolved = "unresolved" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiGraphNode {
    pub id: String,
    pub title: String,
    pub degree: i64,
    pub kind: WikiGraphNodeKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiGraphEdge {
    pub source: i64,
    pub target: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutual: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiGraphSnapshot {
    pub nodes: Vec<WikiGraphNode>,
    pub edges: Vec<WikiGraphEdge>,
}

pub fn wiki_graph_node_schema() -> Schema {
    object(shape! {
        "id": string(),
        "title": string(),
        "degree": number(),
        "kind": enumeration(WikiGraphNodeKind::ALL),
    })
}

pub fn wiki_graph_edge_schema() -> Schema {
    object(shape! { "source": number(), "target": number(), "mutual": boolean().optional() })
}

pub fn wiki_graph_snapshot_schema() -> Schema {
    object(shape! { "nodes": array(wiki_graph_node_schema()), "edges": array(wiki_graph_edge_schema()) })
}
