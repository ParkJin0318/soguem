use std::cmp::Ordering;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::intl::Collator;
use shared_base::{deleting_path_extension, split_omitting_empty, swift_compare};
use shared_content::wiki::{normalize, stem_key};

use super::models::{WikiFileSummary, WikiFolderNode, WikiPageSummary};

pub type WikiPages = IndexMap<String, Rc<WikiPageSummary>>;
pub type WikiFiles = IndexMap<String, WikiFileSummary>;
pub type WikiLinks = IndexMap<String, Vec<String>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DerivedState {
    pub backlinks: WikiLinks,
    pub lowercase: IndexMap<String, String>,
    pub tree: WikiFolderNode,
    pub link_targets: WikiLinks,
    pub unresolved_wikilinks: WikiLinks,
}

pub fn derive_state(pages: &WikiPages, files: &WikiFiles, outgoing: &WikiLinks, wikilinks: &WikiLinks, collator: &Collator) -> DerivedState {
    let mut stem_index = WikiLinks::new();
    for id in pages.keys() {
        stem_index.entry(stem_key(deleting_path_extension(id))).or_default().push(id.clone());
    }
    for bucket in stem_index.values_mut() {
        bucket.sort_by(|left, right| swift_compare(left, right));
    }

    let mut link_targets = outgoing.clone();
    let mut unresolved_wikilinks = WikiLinks::new();
    for (source, targets) in wikilinks {
        if !pages.contains_key(source) {
            continue;
        }
        let merged = link_targets.entry(source.clone()).or_default();
        let mut seen: IndexSet<String> = merged.iter().cloned().collect();
        let mut missing = Vec::new();
        for target in targets {
            match resolve_wikilink(target, source, pages, &stem_index) {
                None => missing.push(target.clone()),
                Some(hit) => {
                    if hit != *source && seen.insert(hit.clone()) {
                        merged.push(hit);
                    }
                }
            }
        }
        if !missing.is_empty() {
            unresolved_wikilinks.insert(source.clone(), missing);
        }
    }

    let mut backlinks = WikiLinks::new();
    for (source, targets) in &link_targets {
        for target in targets {
            if pages.contains_key(target) && target != source {
                backlinks.entry(target.clone()).or_default().push(source.clone());
            }
        }
    }
    let mut lowercase = IndexMap::new();
    for id in pages.keys() {
        lowercase.entry(id.to_lowercase()).or_insert_with(|| id.clone());
    }
    DerivedState { backlinks, lowercase, tree: build_tree(pages, files, collator), link_targets, unresolved_wikilinks }
}

fn resolve_wikilink(target: &str, source: &str, pages: &WikiPages, stem_index: &WikiLinks) -> Option<String> {
    if pages.contains_key(target) {
        return Some(target.to_owned());
    }
    let with_extension = format!("{target}.md");
    if pages.contains_key(&with_extension) {
        return Some(with_extension);
    }
    let sibling = normalize(&with_extension, source);
    if pages.contains_key(&sibling) {
        return Some(sibling);
    }
    let candidates = stem_index.get(&stem_key(target))?;
    let source_dirs = directories(source);
    let rank = |id: &str| {
        let parts = split_omitting_empty(id, "/");
        let shared = parts[..parts.len().saturating_sub(1)].iter().zip(&source_dirs).take_while(|(left, right)| left == right).count();
        (shared, parts.len())
    };
    let closer = |left: &String, right: &String| -> Ordering {
        let ((left_shared, left_length), (right_shared, right_length)) = (rank(left), rank(right));
        right_shared.cmp(&left_shared).then(left_length.cmp(&right_length)).then_with(|| swift_compare(left, right))
    };
    candidates.iter().min_by(|left, right| closer(left, right)).cloned()
}

fn directories(id: &str) -> Vec<&str> {
    let mut parts = split_omitting_empty(id, "/");
    parts.pop();
    parts
}

#[derive(Default)]
struct Builder<'a> {
    folders: IndexMap<&'a str, Builder<'a>>,
    pages: Vec<&'a WikiPageSummary>,
    files: Vec<&'a WikiFileSummary>,
}

impl<'a> Builder<'a> {
    fn folder_of(&mut self, id: &'a str) -> &mut Builder<'a> {
        directories(id).into_iter().fold(self, |node, directory| node.folders.entry(directory).or_default())
    }

    fn convert(mut self, name: &str, rel_path: &str, collator: &Collator) -> WikiFolderNode {
        self.folders.sort_by(|left, _, right, _| collator.compare(left, right));
        self.pages.sort_by(|left, right| collator.compare(&left.title, &right.title));
        self.files.sort_by(|left, right| collator.compare(&left.name, &right.name));
        let folders = self.folders.into_iter().map(|(key, builder)| {
            let path = if rel_path.is_empty() { key.to_owned() } else { format!("{rel_path}/{key}") };
            builder.convert(key, &path, collator)
        });
        WikiFolderNode {
            name: name.to_owned(),
            rel_path: rel_path.to_owned(),
            folders: folders.collect(),
            pages: self.pages.into_iter().cloned().collect(),
            files: self.files.into_iter().cloned().collect(),
        }
    }
}

fn build_tree(pages: &WikiPages, files: &WikiFiles, collator: &Collator) -> WikiFolderNode {
    let mut root = Builder::default();
    for page in pages.values() {
        root.folder_of(&page.id).pages.push(page);
    }
    for file in files.values() {
        root.folder_of(&file.id).files.push(file);
    }
    root.convert("", "", collator)
}
