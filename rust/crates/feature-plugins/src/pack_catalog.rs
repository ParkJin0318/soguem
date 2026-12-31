use std::os::unix::fs::MetadataExt;

use agent_drivers::AgentUserScope;
use jskit::json;
use server_data::sys;
use shared_base::{compare_code_units, frontmatter_name, frontmatter_summary, parse_frontmatter, split_frontmatter, to_iso};

use crate::pack_models::{
    PackCompanionFile, PackDocumentKind, PackDocumentSummary, PackManifest, PackScope, PackSnapshot, USER_SCOPE_ID, pack_manifest_schema,
};

const DISTANT_PAST: &str = "0001-01-01T00:00:00Z";

pub fn scan_packs(packs_root: &str) -> Vec<PackSnapshot> {
    let mut packs: Vec<PackSnapshot> = visible_entries(packs_root)
        .into_iter()
        .map(|name| (sys::join(&[packs_root, &name]), name))
        .filter(|(root, _)| sys::lstat(root).is_ok_and(|entry| entry.is_dir()))
        .filter_map(|(root, name)| scan_pack(&root, &name, PackScope::Pack))
        .collect();
    packs.sort_by(|left, right| compare_code_units(&left.id, &right.id));
    packs
}

pub fn scan_user_scope(home: &str) -> Option<PackSnapshot> {
    scan_pack(&sys::join(&[home, ".claude"]), USER_SCOPE_ID, PackScope::User)
}

pub fn scan_user_scopes(scopes: &[AgentUserScope]) -> Vec<PackSnapshot> {
    let titled = |scope: &AgentUserScope| Some(PackSnapshot { title: Some(scope.title.clone()), ..scan_pack(&scope.root, &scope.id, PackScope::User)? });
    scopes.iter().filter_map(titled).collect()
}

fn scan_pack(root: &str, pack_id: &str, scope: PackScope) -> Option<PackSnapshot> {
    let (agents_dir, skills_dir) = (sys::join(&[root, "agents"]), sys::join(&[root, "skills"]));
    let (has_agents, has_skills) = (sys::is_directory(&agents_dir), sys::is_directory(&skills_dir));
    if !has_agents && !has_skills {
        return None;
    }
    Some(PackSnapshot {
        id: pack_id.to_owned(),
        scope,
        root: root.to_owned(),
        title: None,
        manifest: load_manifest(root),
        agents: if has_agents { scan_agents(&agents_dir, pack_id) } else { Vec::new() },
        skills: if has_skills { scan_skills(&skills_dir, pack_id) } else { Vec::new() },
    })
}

fn scan_agents(dir: &str, pack_id: &str) -> Vec<PackDocumentSummary> {
    let found = visible_entries(dir).into_iter().filter(|name| sys::extname(name) == ".md").filter_map(|name| {
        summary(Document {
            file: sys::join(&[dir, &name]),
            id: format!("{pack_id}/agents/{name}"),
            pack_id,
            kind: PackDocumentKind::Agent,
            fallback_name: name.strip_suffix(".md").unwrap_or(&name),
            companions: Vec::new(),
        })
    });
    by_name(found)
}

fn scan_skills(dir: &str, pack_id: &str) -> Vec<PackDocumentSummary> {
    let found = visible_entries(dir).into_iter().filter_map(|skill_name| {
        let skill_dir = sys::join(&[dir, &skill_name]);
        let file = sys::join(&[&skill_dir, "SKILL.md"]);
        if !sys::is_directory(&skill_dir) || !sys::exists(&file) {
            return None;
        }
        summary(Document {
            file,
            id: format!("{pack_id}/skills/{skill_name}/SKILL.md"),
            pack_id,
            kind: PackDocumentKind::Skill,
            fallback_name: &skill_name,
            companions: companion_files(&skill_dir),
        })
    });
    by_name(found)
}

fn by_name(found: impl Iterator<Item = PackDocumentSummary>) -> Vec<PackDocumentSummary> {
    let mut documents: Vec<PackDocumentSummary> = found.collect();
    documents.sort_by(|left, right| compare_code_units(&left.name, &right.name));
    documents
}

struct Document<'a> {
    file: String,
    id: String,
    pack_id: &'a str,
    kind: PackDocumentKind,
    fallback_name: &'a str,
    companions: Vec<PackCompanionFile>,
}

fn summary(input: Document<'_>) -> Option<PackDocumentSummary> {
    let text = read_strict_text(&input.file)?;
    let frontmatter = split_frontmatter(&text).frontmatter_text.map(|text| parse_frontmatter(&text)).unwrap_or_default();
    let modified_at = sys::stat(&input.file).map_or_else(|_| DISTANT_PAST.to_owned(), |entry| to_iso(entry.mtime() * 1000));
    Some(PackDocumentSummary {
        id: input.id,
        pack_id: input.pack_id.to_owned(),
        kind: input.kind,
        name: frontmatter_name(&frontmatter).unwrap_or(input.fallback_name).to_owned(),
        summary: frontmatter_summary(&frontmatter).map(str::to_owned),
        frontmatter,
        file_path: input.file,
        modified_at,
        companions: input.companions,
    })
}

fn companion_files(skill_dir: &str) -> Vec<PackCompanionFile> {
    let mut files = Vec::new();
    walk(skill_dir, "", &mut files);
    files.sort_by(|left, right| compare_code_units(&left.rel_path, &right.rel_path));
    files
}

fn walk(dir: &str, prefix: &str, files: &mut Vec<PackCompanionFile>) {
    for name in visible_entries(dir) {
        let file_path = sys::join(&[dir, &name]);
        let rel_path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        let Ok(entry) = sys::lstat(&file_path) else { continue };
        if entry.is_dir() {
            walk(&file_path, &rel_path, files);
        } else if entry.is_file() && rel_path != "SKILL.md" {
            files.push(PackCompanionFile { rel_path, file_path, size: entry.len() });
        }
    }
}

fn load_manifest(root: &str) -> Option<PackManifest> {
    let text = sys::read_text(&sys::join(&[root, ".claude-plugin/plugin.json"])).ok()?;
    pack_manifest_schema().decode(&json::parse(&text)?).ok()
}

fn visible_entries(dir: &str) -> Vec<String> {
    sys::read_dir(dir).unwrap_or_default().into_iter().filter(|name| !name.starts_with('.')).collect()
}

pub(crate) fn read_strict_text(file: &str) -> Option<String> {
    String::from_utf8(sys::read_bytes(file).ok()?).ok()
}
