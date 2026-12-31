use serde::{Deserialize, Serialize};
use shared_content::wiki::{WIKI_FILE_KINDS, WikiFileKind};
use zodlite::{Schema, enumeration, number, object, shape, string};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiPageSummary {
    pub id: String,
    pub title: String,
    pub modified_at: f64,
    pub size: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiFileSummary {
    pub id: String,
    pub name: String,
    pub kind: WikiFileKind,
    pub modified_at: f64,
    pub size: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiFolderNode {
    pub name: String,
    pub rel_path: String,
    pub folders: Vec<WikiFolderNode>,
    pub pages: Vec<WikiPageSummary>,
    pub files: Vec<WikiFileSummary>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiSearchHit {
    pub id: String,
    pub title: String,
    pub snippet: String,
    pub score: f64,
}

pub fn wiki_page_summary_schema() -> Schema {
    object(shape! { "id": string(), "title": string(), "modifiedAt": number(), "size": number() })
}

pub fn wiki_file_summary_schema() -> Schema {
    object(shape! {
        "id": string(),
        "name": string(),
        "kind": enumeration(WIKI_FILE_KINDS.iter().map(|kind| kind.as_str())),
        "modifiedAt": number(),
        "size": number(),
    })
}

pub fn wiki_search_hit_schema() -> Schema {
    object(shape! { "id": string(), "title": string(), "snippet": string(), "score": number() })
}
