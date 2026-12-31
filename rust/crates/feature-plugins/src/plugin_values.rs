use jskit::{num, re};
use shared_base::{
    FrontmatterValue, PackFrontmatterKey, frontmatter_key_display_name, frontmatter_max_turns, frontmatter_mcp_servers, frontmatter_model,
    frontmatter_permission_mode, frontmatter_skills, frontmatter_tools, t, unknown_fields,
};
use shared_protocol::{PluginCompanionValue, PluginDocumentList, PluginDocumentSummaryValue, PluginPackValue, PluginUnknownField};

use crate::pack_models::{PackDocumentSummary, PackScope, PackSnapshot, pack_document_kind_display_name, user_scope_title};

pub fn plugin_pack_value(pack: &PackSnapshot) -> PluginPackValue {
    let manifest = pack.manifest.as_ref();
    PluginPackValue {
        id: pack.id.clone(),
        scope: pack.scope,
        title: match pack.scope {
            PackScope::User => pack.title.clone().unwrap_or_else(user_scope_title),
            PackScope::Pack => pack.id.clone(),
        },
        root: pack.root.clone(),
        version: manifest.and_then(|manifest| manifest.version.clone()),
        description: manifest.and_then(|manifest| manifest.description.clone()),
        counts_label: t!(
            "{agentsCount, plural, one {# agent} other {# agents}} · {skillsCount, plural, one {# skill} other {# skills}}",
            agentsCount = pack.agents.len(),
            skillsCount = pack.skills.len()
        ),
        agents: pack.agents.iter().map(document_value).collect(),
        skills: pack.skills.iter().map(document_value).collect(),
    }
}

fn document_value(document: &PackDocumentSummary) -> PluginDocumentSummaryValue {
    let frontmatter = &document.frontmatter;
    let chips = [
        (PackFrontmatterKey::Model, frontmatter_model(frontmatter).map(str::to_owned)),
        (PackFrontmatterKey::MaxTurns, frontmatter_max_turns(frontmatter).map(|turns| turns.to_string())),
        (PackFrontmatterKey::PermissionMode, frontmatter_permission_mode(frontmatter).map(str::to_owned)),
    ];
    let lists = [
        (PackFrontmatterKey::Tools, frontmatter_tools(frontmatter)),
        (PackFrontmatterKey::Skills, frontmatter_skills(frontmatter)),
        (PackFrontmatterKey::McpServers, frontmatter_mcp_servers(frontmatter)),
    ];
    PluginDocumentSummaryValue {
        id: document.id.clone(),
        pack_id: document.pack_id.clone(),
        kind: document.kind,
        kind_label: pack_document_kind_display_name(document.kind),
        name: document.name.clone(),
        summary: document.summary.clone(),
        file_path: document.file_path.clone(),
        modified_at: document.modified_at.clone(),
        chips: chips.into_iter().filter_map(|(key, value)| Some(format!("{} {}", frontmatter_key_display_name(key), value?))).collect(),
        lists: lists
            .into_iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(key, items)| PluginDocumentList { label: frontmatter_key_display_name(key), items })
            .collect(),
        unknown: unknown_fields(frontmatter)
            .into_iter()
            .map(|field| PluginUnknownField {
                key: field.key,
                text: match field.value {
                    FrontmatterValue::Scalar { value } => value,
                    FrontmatterValue::List { items } => items.join(", "),
                },
            })
            .collect(),
        companions: document
            .companions
            .iter()
            .map(|file| PluginCompanionValue { rel_path: file.rel_path.clone(), file_path: file.file_path.clone(), size_label: byte_count_label(file.size) })
            .collect(),
    }
}

pub fn byte_count_label(bytes: u64) -> String {
    let size = bytes as f64;
    match bytes {
        0..1000 => t!("{bytes, plural, one {# byte} other {# bytes}}", bytes = bytes),
        1000..1_000_000 => format!("{}KB", num::round(size / 1000.0)),
        1_000_000..1_000_000_000 => format!("{}MB", trim_zero(&num::to_fixed(size / 1_000_000.0, 1))),
        _ => format!("{}GB", trim_zero(&num::to_fixed(size / 1_000_000_000.0, 2))),
    }
}

fn trim_zero(text: &str) -> String {
    re!(r"\.0+$").replace(text, "").into_owned()
}
