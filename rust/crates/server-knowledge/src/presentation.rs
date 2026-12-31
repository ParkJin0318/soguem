use indexmap::IndexMap;
use server_data::{DocumentInfo, mark_parts};
use server_host::KnowledgeSource;
use shared_base::t;
use shared_protocol::{KnowledgeGroupValue, KnowledgeHitValue, KnowledgeSearchValue, KnowledgeSourceName, KnowledgeTarget};
use soguem_tools::{AppKnowledgeHit, AppKnowledgeMode, AppKnowledgeSearch};

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

pub fn hit_value(hit: &AppKnowledgeHit, source: Option<&dyn KnowledgeSource>, terms: &[String]) -> KnowledgeHitValue {
    let reference = hit.id.get(hit.source.as_str().len() + 1..).unwrap_or_default();
    let info = DocumentInfo { location: hit.location.clone(), r#type: hit.r#type.clone(), updated: hit.updated.clone(), description: hit.description.clone() };
    KnowledgeHitValue {
        id: hit.id.clone(),
        source: hit.source,
        source_label: hit.source_label.clone(),
        title: hit.title.clone(),
        heading: hit.heading.strip_prefix(&format!("{} > ", hit.title)).map(str::to_owned),
        meta: filled(source.and_then(|source| source.describe(reference, &info))),
        snippet: mark_parts(&hit.snippet, terms),
        excerpt: mark_parts(hit.excerpt.as_ref().unwrap_or(&hit.snippet), terms),
        description: filled(hit.description.clone()),
        target: source.and_then(|source| source.target(reference)).map(|target| KnowledgeTarget { section: target.section, args: target.args }),
    }
}

pub fn search_value(
    found: &AppKnowledgeSearch,
    hits: Vec<KnowledgeHitValue>,
    narrowed: bool,
    section: impl Fn(KnowledgeSourceName) -> Option<String>,
) -> KnowledgeSearchValue {
    let mut hits = hits.into_iter();
    let top = if narrowed { None } else { hits.next() };
    let mut groups: IndexMap<KnowledgeSourceName, KnowledgeGroupValue> = IndexMap::new();
    for hit in hits {
        let group = groups.entry(hit.source).or_insert_with(|| KnowledgeGroupValue {
            source: hit.source,
            label: hit.source_label.clone(),
            section: section(hit.source),
            hits: Vec::new(),
        });
        group.hits.push(hit);
    }
    KnowledgeSearchValue {
        top,
        groups: groups.into_values().collect(),
        mode_label: match (found.mode, found.reranked) {
            (AppKnowledgeMode::Lexical, _) => t!("Matched words only"),
            (_, true) => t!("Searched by meaning and reranked"),
            (_, false) => t!("Searched by meaning"),
        },
        note: found.note.clone(),
    }
}
