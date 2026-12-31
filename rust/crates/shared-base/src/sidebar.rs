use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::catalog::{MODULE_CATALOG, ModuleID, SECTION_GROUPS, SectionGroup};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidebarGroup {
    pub id: String,
    pub title: String,
    pub sections: Vec<String>,
}

pub const SIDEBAR_TITLE_MAX: usize = 24;

pub const SESSION_SECTION: &str = "session";

const DEFAULT_GROUP: &str = "main";
const DEFAULT_SECTIONS: &[&str] = &["calendar", "meetings", "wiki", "session", "git", "plugins", "usage"];

struct SectionHome {
    module: ModuleID,
    group: SectionGroup,
}

static SECTION_HOME: LazyLock<IndexMap<String, SectionHome>> = LazyLock::new(|| {
    let homes = MODULE_CATALOG
        .iter()
        .flat_map(|spec| spec.sections.iter().map(|section| (section.id.clone(), SectionHome { module: spec.id.clone(), group: section.group })));
    homes.collect()
});

pub fn default_sidebar() -> Vec<SidebarGroup> {
    let sections = DEFAULT_SECTIONS.iter().map(|&section| section.to_owned()).collect();
    normalize_sidebar(Some(&[SidebarGroup { id: DEFAULT_GROUP.to_owned(), title: String::new(), sections }]))
}

pub fn normalize_sidebar(saved: Option<&[SidebarGroup]>) -> Vec<SidebarGroup> {
    let mut seen_groups = IndexSet::new();
    let mut seen_sections = IndexSet::new();
    let mut groups = Vec::new();
    for group in saved.unwrap_or_default() {
        if group.id.is_empty() || !seen_groups.insert(&group.id) {
            continue;
        }
        let sections = group.sections.iter().filter(|id| SECTION_HOME.contains_key(*id) && seen_sections.insert(*id)).cloned().collect();
        groups.push(SidebarGroup { id: group.id.clone(), title: jskit::text::slice(&group.title, 0, SIDEBAR_TITLE_MAX as i64).to_owned(), sections });
    }
    let Some(last) = groups.len().checked_sub(1) else { return default_sidebar() };
    for (id, home) in SECTION_HOME.iter().filter(|(id, _)| !seen_sections.contains(id)) {
        let index = groups.iter().position(|group| group.id == home.group.as_str()).unwrap_or(last);
        groups[index].sections.push(id.clone());
    }
    groups
}

pub fn visible_sidebar(groups: &[SidebarGroup], enabled: &[ModuleID]) -> Vec<SidebarGroup> {
    let is_visible = |id: &&String| SECTION_HOME.get(*id).is_some_and(|home| enabled.contains(&home.module));
    groups
        .iter()
        .map(|group| SidebarGroup { sections: group.sections.iter().filter(is_visible).cloned().collect(), ..group.clone() })
        .filter(|group| !group.sections.is_empty())
        .collect()
}

pub fn move_section(groups: &[SidebarGroup], section_id: &str, group_id: &str, before: Option<&str>) -> Vec<SidebarGroup> {
    let mut moved = groups.to_vec();
    if before == Some(section_id) || !groups.iter().any(|group| group.id == group_id) {
        return moved;
    }
    for group in &mut moved {
        group.sections.retain(|id| id != section_id);
        if group.id == group_id {
            let at = before.and_then(|before| group.sections.iter().position(|id| id == before)).unwrap_or(group.sections.len());
            group.sections.insert(at, section_id.to_owned());
        }
    }
    moved
}

pub fn move_group(groups: &[SidebarGroup], group_id: &str, before: Option<&str>) -> Vec<SidebarGroup> {
    let mut rest = groups.to_vec();
    if before == Some(group_id) {
        return rest;
    }
    let Some(moving) = groups.iter().find(|group| group.id == group_id) else { return rest };
    rest.retain(|group| group.id != group_id);
    let at = before.and_then(|before| rest.iter().position(|group| group.id == before)).unwrap_or(rest.len());
    rest.insert(at, moving.clone());
    rest
}

pub fn remove_group(groups: &[SidebarGroup], group_id: &str) -> Vec<SidebarGroup> {
    let mut rest = groups.to_vec();
    let Some(index) = groups.iter().position(|group| group.id == group_id).filter(|_| groups.len() > 1) else { return rest };
    let heir = &groups[if index == 0 { 1 } else { index - 1 }].id;
    rest.retain(|group| group.id != group_id);
    for group in rest.iter_mut().filter(|group| group.id == *heir) {
        group.sections.extend_from_slice(&groups[index].sections);
    }
    rest
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureNode {
    pub module: ModuleID,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub children: Vec<ModuleID>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureGroup {
    pub id: String,
    pub title: String,
    pub features: Vec<FeatureNode>,
}

pub fn feature_tree(groups: &[SidebarGroup]) -> Vec<FeatureGroup> {
    let children = |id: &str| -> Vec<ModuleID> {
        MODULE_CATALOG.iter().filter(|spec| spec.parent.as_deref() == Some(id) && spec.sections.is_empty()).map(|spec| spec.id.clone()).collect()
    };
    let mut tree: Vec<FeatureGroup> = normalize_sidebar(Some(groups))
        .into_iter()
        .map(|group| FeatureGroup {
            id: group.id,
            title: group.title,
            features: group
                .sections
                .into_iter()
                .map(|section| {
                    let module = SECTION_HOME[&section].module.clone();
                    FeatureNode { children: children(&module), module, section: Some(section) }
                })
                .collect(),
        })
        .collect();
    let is_placed =
        |id: &str| tree.iter().flat_map(|group| &group.features).any(|feature| feature.module == id || feature.children.iter().any(|child| child == id));
    let left: Vec<FeatureNode> = MODULE_CATALOG
        .iter()
        .filter(|spec| !is_placed(&spec.id))
        .map(|spec| FeatureNode { module: spec.id.clone(), section: None, children: Vec::new() })
        .collect();
    if let Some(last) = tree.last_mut() {
        last.features.extend(left);
    }
    tree.retain(|group| !group.features.is_empty());
    tree
}

pub fn category_sidebar() -> Vec<SidebarGroup> {
    let order: Vec<String> = default_sidebar().into_iter().flat_map(|group| group.sections).collect();
    SECTION_GROUPS
        .iter()
        .map(|spec| SidebarGroup {
            id: spec.id.to_string(),
            title: spec.title(),
            sections: order.iter().filter(|section| SECTION_HOME[*section].group == spec.id).cloned().collect(),
        })
        .collect()
}
