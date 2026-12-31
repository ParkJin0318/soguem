use indexmap::IndexMap;
use jskit::{json, regex};
use serde::{Deserialize, Serialize};
use serde_json::json;
use zodlite::{Schema, array, number, object, record, shape, string};

pub const VAULT_RULES_FILE: &str = "vault.json";

pub type VaultAttributes = IndexMap<String, Vec<String>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawRules {
    pub dir: String,
    pub manifest: String,
    pub item: String,
    pub manifest_fields: Vec<String>,
    pub kinds: Vec<String>,
    pub vias: Vec<String>,
    pub forbidden_extensions: Vec<String>,
    pub image_extensions: Vec<String>,
    pub image_max_bytes: i64,
    pub image_max_edge: i64,
    pub file_max_bytes: i64,
    pub ignore: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SvgRules {
    pub tags: VaultAttributes,
    pub paint_attributes: Vec<String>,
    pub paint: String,
    pub classes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiMetaRules {
    pub r#type: String,
    pub created: String,
    pub updated: String,
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHtmlRules {
    pub global_attributes: Vec<String>,
    pub tags: VaultAttributes,
    pub code_class: String,
    pub svg: SvgRules,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiFrameRules {
    pub headings: Vec<String>,
    pub head_types: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiLintRules {
    pub duplicate: f64,
    pub near: f64,
    pub mention_types: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiStructureRules {
    pub sections: VaultAttributes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_section: Option<String>,
    pub title_colon_types: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiRules {
    pub dir: String,
    pub index: String,
    pub stylesheet: String,
    pub lang: String,
    pub types: IndexMap<String, String>,
    pub type_labels: IndexMap<String, String>,
    pub index_title: String,
    pub slug: String,
    pub meta: WikiMetaRules,
    pub required_meta: Vec<String>,
    pub source_type: String,
    pub rels: Vec<String>,
    pub html: WikiHtmlRules,
    pub frame: WikiFrameRules,
    pub lint: WikiLintRules,
    pub structure: WikiStructureRules,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<RawRules>,
    pub wiki: WikiRules,
    pub vaults: IndexMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultFrame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_headings: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_head_types: Option<Vec<String>>,
}

fn strings() -> Schema {
    array(string())
}

fn attributes() -> Schema {
    record(strings())
}

fn text(fallback: &str) -> Schema {
    string().default(fallback)
}

fn pattern() -> Schema {
    string().refine(|value| value.as_str().is_some_and(|value| regex::try_js(value, "").is_some()), "정규식이 아닙니다")
}

fn count() -> Schema {
    number().int().positive()
}

fn raw_rules_schema() -> Schema {
    object(shape! {
        "dir": text("raw"),
        "manifest": text("manifest.jsonl"),
        "item": pattern(),
        "manifestFields": strings(),
        "kinds": strings(),
        "vias": strings(),
        "forbiddenExtensions": strings(),
        "imageExtensions": strings(),
        "imageMaxBytes": count(),
        "imageMaxEdge": count(),
        "fileMaxBytes": count(),
        "ignore": strings().default(json!([".DS_Store"])),
    })
}

fn svg_rules_schema() -> Schema {
    object(shape! {
        "tags": attributes(),
        "paintAttributes": strings(),
        "paint": pattern(),
        "classes": strings(),
    })
}

fn wiki_rules_schema() -> Schema {
    object(shape! {
        "dir": text("wiki"),
        "index": text("index.html"),
        "stylesheet": string(),
        "lang": text("ko"),
        "types": record(string()),
        "typeLabels": record(string()),
        "indexTitle": text("위키 목록"),
        "slug": pattern(),
        "meta": object(shape! { "type": string(), "created": string(), "updated": string(), "raw": string() }),
        "requiredMeta": strings(),
        "sourceType": string(),
        "rels": strings(),
        "html": object(shape! {
            "globalAttributes": strings(),
            "tags": attributes(),
            "codeClass": pattern(),
            "svg": svg_rules_schema(),
        }),
        "frame": object(shape! {
            "headings": strings().default(json!([])),
            "headTypes": strings().default(json!([])),
        }).default(json!({ "headings": [], "headTypes": [] })),
        "lint": object(shape! {
            "duplicate": number().default(0.94),
            "near": number().default(0.8),
            "mentionTypes": strings().default(json!([])),
        }).default(json!({ "duplicate": 0.94, "near": 0.8, "mentionTypes": [] })),
        "structure": object(shape! {
            "sections": attributes().default(json!({})),
            "linkSection": string().optional(),
            "titleColonTypes": strings().default(json!([])),
        }).default(json!({ "sections": {}, "titleColonTypes": [] })),
    })
}

pub fn vault_rules_schema() -> Schema {
    object(shape! {
        "raw": raw_rules_schema().optional(),
        "wiki": wiki_rules_schema(),
        "vaults": record(string()).default(json!({})),
    })
}

pub fn parse_vault_rules(text: &str) -> Result<VaultRules, String> {
    let json = json::read(text).map_err(|error| format!("{VAULT_RULES_FILE} 가 JSON 이 아닙니다: {error}"))?;
    vault_rules_schema().decode(&json).map_err(|error| {
        let issue = &error.issues[0];
        let at = issue.at();
        format!("{VAULT_RULES_FILE} 의 {}: {}", if at.is_empty() { "(뿌리)" } else { &at }, issue.message)
    })
}

pub fn vault_frame(rules: &VaultRules) -> Option<VaultFrame> {
    let some = |values: &[String]| (!values.is_empty()).then(|| values.to_vec());
    let frame = VaultFrame { frame_headings: some(&rules.wiki.frame.headings), frame_head_types: some(&rules.wiki.frame.head_types) };
    (frame != VaultFrame::default()).then_some(frame)
}
