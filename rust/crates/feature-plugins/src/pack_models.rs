use std::sync::LazyLock;

use serde::Deserialize;
use shared_base::{ISODate, PackFrontmatter, nfc, t};
use shared_protocol::{PluginDocumentKind, PluginPackScope};
use zodlite::{Schema, object, shape, string};

pub fn pack_manifest_schema() -> Schema {
    static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
        let optional = || string().nullish();
        object(shape! {
            "name": string(),
            "description": optional(),
            "version": optional(),
            "author": object(shape! { "name": optional(), "email": optional() }).nullish(),
        })
    });
    SCHEMA.clone()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PackAuthor {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct PackManifest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub author: Option<PackAuthor>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackCompanionFile {
    pub rel_path: String,
    pub file_path: String,
    pub size: u64,
}

pub type PackDocumentKind = PluginDocumentKind;
pub type PackScope = PluginPackScope;

pub const PACK_DOCUMENT_KINDS: &[PackDocumentKind] = PackDocumentKind::ALL;

pub fn pack_document_kind_display_name(kind: PackDocumentKind) -> String {
    match kind {
        PackDocumentKind::Agent => t!("Agent"),
        PackDocumentKind::Skill => t!("Skill"),
    }
}

pub const USER_SCOPE_ID: &str = "~/.claude";

pub fn user_scope_title() -> String {
    t!("Global")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackDocumentSummary {
    pub id: String,
    pub pack_id: String,
    pub kind: PackDocumentKind,
    pub name: String,
    pub summary: Option<String>,
    pub frontmatter: PackFrontmatter,
    pub file_path: String,
    pub modified_at: ISODate,
    pub companions: Vec<PackCompanionFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackSnapshot {
    pub id: String,
    pub scope: PackScope,
    pub root: String,
    pub title: Option<String>,
    pub manifest: Option<PackManifest>,
    pub agents: Vec<PackDocumentSummary>,
    pub skills: Vec<PackDocumentSummary>,
}

impl PackSnapshot {
    pub fn documents(&self) -> impl Iterator<Item = &PackDocumentSummary> {
        self.agents.iter().chain(&self.skills)
    }
}

pub fn search_hits<'a>(packs: &'a [PackSnapshot], query: &str) -> Vec<&'a PackDocumentSummary> {
    let folded = |text: &str| nfc(&text.to_lowercase());
    let wanted = folded(query);
    if wanted.is_empty() {
        return Vec::new();
    }
    let hit = |document: &&PackDocumentSummary| {
        folded(&document.name).contains(&wanted) || document.summary.as_deref().is_some_and(|summary| folded(summary).contains(&wanted))
    };
    packs.iter().flat_map(PackSnapshot::documents).filter(hit).collect()
}

pub fn find_document<'a>(id: &str, packs: &'a [PackSnapshot]) -> Option<&'a PackDocumentSummary> {
    let wanted = nfc(id);
    packs.iter().flat_map(PackSnapshot::documents).find(|document| nfc(&document.id) == wanted)
}
