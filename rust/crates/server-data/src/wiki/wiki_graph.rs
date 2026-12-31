use indexmap::{IndexMap, IndexSet};
use shared_base::{last_path_component, nfc, swift_compare};
use shared_content::wiki::{WikiGraphEdge, WikiGraphNode, WikiGraphNodeKind, WikiGraphSnapshot, WikiScope};

use super::derived_state::{WikiLinks, WikiPages};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WikiGraphFilter {
    pub only: Option<IndexSet<String>>,
    pub include_orphans: Option<bool>,
}

#[derive(Clone, Copy)]
pub struct WikiGraphLinks<'a> {
    pub pages: &'a WikiPages,
    pub link_targets: &'a WikiLinks,
    pub unresolved_wikilinks: &'a WikiLinks,
}

pub fn graph_snapshot(links: WikiGraphLinks<'_>, scope: Option<&[String]>, include_unresolved: bool, filter: &WikiGraphFilter) -> WikiGraphSnapshot {
    let WikiGraphLinks { pages, link_targets, unresolved_wikilinks } = links;
    let prefixes: Option<Vec<String>> = scope.map(|scope| scope.iter().map(|folder| format!("{}/", nfc(folder))).collect());
    let in_scope = |id: &str| prefixes.as_ref().is_none_or(|prefixes| prefixes.iter().any(|prefix| id.starts_with(prefix)));
    let picked = |id: &str| filter.only.as_ref().is_none_or(|only| only.contains(id));

    let mut scoped: Vec<&str> = pages.values().map(|page| page.id.as_str()).filter(|id| in_scope(id) && picked(id)).collect();
    scoped.sort_by(|left, right| swift_compare(left, right));
    let mut raw_edges: Vec<(String, String)> = Vec::new();
    let mut unresolved_titles: IndexMap<String, String> = IndexMap::new();

    for source in &scoped {
        for target in link_targets.get(*source).into_iter().flatten() {
            if target == source {
                continue;
            }
            if in_scope(target) {
                if pages.contains_key(target) && picked(target) {
                    raw_edges.push(((*source).to_owned(), target.clone()));
                }
            } else if include_unresolved && let Some(outside) = pages.get(target) {
                unresolved_titles.insert(target.clone(), outside.title.clone());
                raw_edges.push(((*source).to_owned(), target.clone()));
            }
        }
        if !include_unresolved {
            continue;
        }
        for stem in unresolved_wikilinks.get(*source).into_iter().flatten() {
            let id = format!("{}{stem}", WikiScope::UNRESOLVED_ID_PREFIX);
            unresolved_titles.insert(id.clone(), last_path_component(stem).to_owned());
            raw_edges.push(((*source).to_owned(), id));
        }
    }

    let mut outside: Vec<&str> = unresolved_titles.keys().map(String::as_str).collect();
    outside.sort_by(|left, right| swift_compare(left, right));
    let mut ids: Vec<&str> = scoped.into_iter().chain(outside).collect();
    if filter.include_orphans == Some(false) {
        let linked: IndexSet<&str> = raw_edges.iter().flat_map(|(source, target)| [source.as_str(), target.as_str()]).collect();
        ids.retain(|id| linked.contains(id));
    }
    let index_by_id: IndexMap<&str, usize> = ids.iter().enumerate().map(|(index, id)| (*id, index)).collect();

    let mut pairs: IndexMap<(usize, usize), (bool, bool)> = IndexMap::new();
    for (source, target) in &raw_edges {
        let (Some(&from), Some(&to)) = (index_by_id.get(source.as_str()), index_by_id.get(target.as_str())) else { continue };
        if from == to {
            continue;
        }
        let (up, down) = pairs.entry((from.min(to), from.max(to))).or_default();
        if from < to { *up = true } else { *down = true }
    }
    pairs.sort_keys();

    let mut degrees = vec![0; ids.len()];
    let edges = pairs.into_iter().map(|((low, high), (up, down))| {
        degrees[low] += 1;
        degrees[high] += 1;
        let (source, target) = if up { (low, high) } else { (high, low) };
        WikiGraphEdge { source: source as i64, target: target as i64, mutual: (up && down).then_some(true) }
    });
    let edges = edges.collect();
    let nodes = ids.iter().zip(degrees).map(|(id, degree)| match pages.get(*id) {
        Some(page) if in_scope(id) => WikiGraphNode { id: (*id).to_owned(), title: page.title.clone(), degree, kind: WikiGraphNodeKind::Page },
        _ => {
            let title = unresolved_titles.get(*id).map_or(*id, String::as_str).to_owned();
            WikiGraphNode { id: (*id).to_owned(), title, degree, kind: WikiGraphNodeKind::Unresolved }
        }
    });
    WikiGraphSnapshot { nodes: nodes.collect(), edges }
}
