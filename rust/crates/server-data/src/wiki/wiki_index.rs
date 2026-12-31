use std::cell::{Cell, RefCell};
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use jskit::intl::{Collator, canonical_locale};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Result, err, text};
use shared_base::{deleting_path_extension, last_path_component, nfc, split_on_whitespace, t, trim_whitespaces, trim_whitespaces_and_newlines};
use shared_content::wiki::{WIKI_TREE_FILE_KINDS, WikiGraphSnapshot, WikiScope, wiki_document_format, wiki_file_kind};

use super::derived_state::{DerivedState, WikiFiles, WikiLinks, WikiPages, derive_state};
use super::models::{WikiFileSummary, WikiFolderNode, WikiPageSummary, WikiSearchHit};
use super::page_parser::parse_document;
use super::paths::{resolve_symlinks, stable_key};
use super::store::{WikiCacheTarget, WikiPageRow, WikiStore};
use super::wiki_graph::{WikiGraphFilter, WikiGraphLinks, graph_snapshot};
use crate::home_path::expand_tilde;
use crate::postgres::distribution::process_env;
use crate::postgres::temporary::temporary_schema;
use crate::sys::{exists, is_absolute, read_bytes, resolve};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefreshDelta {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub files: usize,
    pub is_empty: bool,
}

impl RefreshDelta {
    fn new(added: usize, updated: usize, removed: usize, files: usize) -> Self {
        RefreshDelta { added, updated, removed, files, is_empty: added == 0 && updated == 0 && removed == 0 && files == 0 }
    }
}

struct DiskEntry {
    path: String,
    mtime: f64,
    size: i64,
}

struct ParsedPage {
    row: WikiPageRow,
    headings: String,
    body: String,
}

struct Changes {
    to_parse: Vec<DiskEntry>,
    added: usize,
    updated: usize,
}

const REFRESH_SLICE_SIZE: usize = 16;
const REFRESH_SLICE_BUDGET: Duration = Duration::from_millis(20);
const SAME_TIME: f64 = 0.0005;
const SEARCH_LIMIT: usize = 40;
const SNIPPET_RADIUS: usize = 60;

#[derive(Clone, Debug, Default)]
pub struct WikiIndexOptions {
    pub locale: Option<String>,
}

pub fn environment_locale(env: &IndexMap<String, String>) -> Option<String> {
    let raw = ["LC_ALL", "LC_COLLATE", "LANG"].into_iter().filter_map(|name| env.get(name)).find(|value| !value.is_empty())?;
    let tag = raw.split('.').next()?.split('@').next()?.replace('_', "-");
    if matches!(tag.as_str(), "" | "C" | "POSIX") {
        return None;
    }
    canonical_locale(&tag)
}

fn strict_utf8(bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes).map_err(|_| err!("The encoded data was not valid for encoding utf-8"))
}

#[derive(Default)]
struct Held {
    pages: WikiPages,
    outgoing: WikiLinks,
    wikilinks: WikiLinks,
    files: WikiFiles,
    derived: DerivedState,
}

pub struct WikiIndex {
    pub vault_root: String,
    store: Option<WikiStore>,
    held: RefCell<Held>,
    files_generation: Cell<u64>,
    yielding_queue: RefCell<Deferred<RefreshDelta>>,
    closed: Cell<bool>,
    collator: Collator,
}

impl WikiIndex {
    pub fn new(vault_root: &str, cache: Option<&WikiCacheTarget>, options: WikiIndexOptions) -> Rc<WikiIndex> {
        let locale = options.locale.or_else(|| environment_locale(&process_env()));
        let plain = resolve(&[vault_root]);
        let store = open_store(cache, &stable_key(&plain));
        let mut held = Held::default();
        for row in store.as_ref().map(WikiStore::load_all).unwrap_or_default() {
            let path = nfc(&row.path);
            let page = WikiPageSummary { id: path.clone(), title: row.title, modified_at: row.mtime, size: row.size };
            held.pages.insert(path.clone(), Rc::new(page));
            held.outgoing.insert(path.clone(), all_nfc(&row.links));
            held.wikilinks.insert(path, all_nfc(&row.wikilinks));
        }
        let index = WikiIndex {
            vault_root: resolve_symlinks(vault_root).unwrap_or(plain),
            store,
            held: RefCell::new(held),
            files_generation: Cell::new(0),
            yielding_queue: RefCell::new(Deferred::resolved(RefreshDelta::new(0, 0, 0, 0))),
            closed: Cell::new(false),
            collator: Collator::new(locale.as_deref(), true),
        };
        index.rebuild_derived();
        Rc::new(index)
    }

    pub fn close(&self) {
        self.closed.set(true);
        if let Some(store) = &self.store {
            store.close();
        }
    }

    pub fn tree(&self) -> WikiFolderNode {
        self.held.borrow().derived.tree.clone()
    }

    pub fn page(&self, id: &str) -> Option<WikiPageSummary> {
        self.held.borrow().pages.get(&nfc(id)).map(|page| (**page).clone())
    }

    pub fn page_count(&self) -> usize {
        self.held.borrow().pages.len()
    }

    pub fn documents(&self) -> Vec<WikiPageSummary> {
        self.held.borrow().pages.values().map(|page| (**page).clone()).collect()
    }

    pub fn file(&self, id: &str) -> Option<WikiFileSummary> {
        self.held.borrow().files.get(&nfc(id)).cloned()
    }

    pub fn content(&self, id: &str) -> Result<String> {
        let path = self.file_path(id).ok_or_else(|| err!("{}", t!("Can't read the wiki page: {id}", id = id)))?;
        strict_utf8(read_bytes(&path)?)
    }

    pub fn file_path(&self, id: &str) -> Option<String> {
        let root = resolve_symlinks(&self.vault_root)?;
        let target = resolve_symlinks(&format!("{}/{id}", self.vault_root))?;
        (target == root || target.starts_with(&format!("{root}/"))).then_some(target)
    }

    pub fn page_id(&self, path: &str) -> Option<String> {
        let target = nfc(&resolve_symlinks(path)?);
        target.strip_prefix(&nfc(&self.vault_root))?.strip_prefix('/').map(str::to_owned)
    }

    pub fn links_of(&self, id: &str) -> Vec<String> {
        self.held.borrow().derived.link_targets.get(&nfc(id)).cloned().unwrap_or_default()
    }

    pub fn backlinks(&self, id: &str) -> Vec<WikiPageSummary> {
        let held = self.held.borrow();
        let sources = held.derived.backlinks.get(&nfc(id)).into_iter().flatten();
        let mut result: Vec<WikiPageSummary> = sources.filter_map(|source| held.pages.get(source)).map(|page| (**page).clone()).collect();
        result.sort_by(|left, right| self.collator.compare(&left.title, &right.title));
        result
    }

    pub fn graph(&self, scope: Option<&[String]>, include_unresolved: bool, filter: &WikiGraphFilter) -> WikiGraphSnapshot {
        let held = self.held.borrow();
        let links = WikiGraphLinks { pages: &held.pages, link_targets: &held.derived.link_targets, unresolved_wikilinks: &held.derived.unresolved_wikilinks };
        graph_snapshot(links, scope, include_unresolved, filter)
    }

    pub fn resolve_existing(&self, path: &str) -> Option<String> {
        let key = nfc(path);
        let held = self.held.borrow();
        if held.pages.contains_key(&key) {
            return Some(key);
        }
        held.derived.lowercase.get(&key.to_lowercase()).cloned()
    }

    pub fn resolve_vault_document(&self, content: &str) -> Option<String> {
        for raw in lines_without_return(content).into_iter().filter(|line| !line.is_empty()).take(20) {
            let mut line = trim_whitespaces(raw);
            for bullet in ["- ", "* "] {
                line = line.strip_prefix(bullet).unwrap_or(line);
            }
            if line.is_empty() || !line.to_lowercase().ends_with(".md") {
                continue;
            }
            if let Some(resolved) = self.resolve_vault_path(line) {
                return Some(resolved);
            }
        }
        None
    }

    fn resolve_vault_path(&self, trimmed: &str) -> Option<String> {
        let expanded = expand_tilde(trimmed);
        let candidates = if is_absolute(&expanded) {
            let full = nfc(&resolve_symlinks(&expanded)?);
            vec![full.strip_prefix(&nfc(&format!("{}/", self.vault_root)))?.to_owned()]
        } else {
            let relative = trimmed.trim_start_matches("./");
            vec![relative.to_owned(), format!("{}/{relative}", WikiScope::ROOT)]
        };
        if let Some(existing) = candidates.iter().find_map(|candidate| self.resolve_existing(candidate)) {
            return Some(existing);
        }
        let found = candidates.iter().find(|candidate| self.file_path(candidate).is_some_and(|path| exists(&path)))?;
        self.refresh();
        self.resolve_existing(found)
    }

    pub fn refresh(&self) -> RefreshDelta {
        let (disk, disk_files) = self.scan_disk();
        let changes = self.changed_entries(&disk);
        let removed: Vec<String> = self.held.borrow().pages.keys().filter(|path| !disk.contains_key(*path)).cloned().collect();
        let files = self.replace_files(disk_files);
        let parsed: Vec<ParsedPage> = changes.to_parse.into_iter().filter_map(|entry| self.parse_file(entry)).collect();

        let changed = !parsed.is_empty() || !removed.is_empty();
        if changed {
            self.transact(|| {
                for page in &parsed {
                    self.adopt(&page.row);
                    self.cache(page);
                }
                for path in &removed {
                    self.forget(path);
                }
            });
        }
        if changed || files > 0 {
            self.rebuild_derived();
        }
        RefreshDelta::new(changes.added, changes.updated, removed.len(), files)
    }

    fn transact(&self, work: impl FnOnce()) {
        let Some(store) = &self.store else { return work() };
        let _ = store.batch(|| {
            work();
            Ok(())
        });
    }

    fn adopt(&self, row: &WikiPageRow) {
        let page = WikiPageSummary { id: row.path.clone(), title: row.title.clone(), modified_at: row.mtime, size: row.size };
        let mut held = self.held.borrow_mut();
        held.pages.insert(row.path.clone(), Rc::new(page));
        held.outgoing.insert(row.path.clone(), row.links.clone());
        held.wikilinks.insert(row.path.clone(), row.wikilinks.clone());
    }

    fn cache(&self, page: &ParsedPage) {
        if let Some(store) = &self.store {
            let _ = store.upsert(&page.row, &page.headings, &page.body);
        }
    }

    fn forget(&self, path: &str) {
        {
            let mut held = self.held.borrow_mut();
            held.pages.shift_remove(path);
            held.outgoing.shift_remove(path);
            held.wikilinks.shift_remove(path);
        }
        if let Some(store) = &self.store {
            let _ = store.delete(path);
        }
    }

    fn replace_files(&self, next: WikiFiles) -> usize {
        let mut held = self.held.borrow_mut();
        let known = &held.files;
        let same = |file: &WikiFileSummary, known: &WikiFileSummary| known.size == file.size && (known.modified_at - file.modified_at).abs() < SAME_TIME;
        let renewed = next.values().filter(|file| !known.get(&file.id).is_some_and(|known| same(file, known))).count();
        let changed = renewed + known.keys().filter(|id| !next.contains_key(*id)).count();
        if changed > 0 {
            held.files = next;
            self.files_generation.set(self.files_generation.get() + 1);
        }
        changed
    }

    fn changed_entries(&self, disk: &IndexMap<String, DiskEntry>) -> Changes {
        let held = self.held.borrow();
        let mut changes = Changes { to_parse: Vec::new(), added: 0, updated: 0 };
        for entry in disk.values() {
            match held.pages.get(&entry.path) {
                Some(existing) if (existing.modified_at - entry.mtime).abs() < SAME_TIME && existing.size == entry.size => continue,
                Some(_) => changes.updated += 1,
                None => changes.added += 1,
            }
            changes.to_parse.push(DiskEntry { path: entry.path.clone(), mtime: entry.mtime, size: entry.size });
        }
        changes
    }

    pub fn refresh_yielding(self: &Rc<Self>, slice_size: Option<usize>) -> LocalFuture<RefreshDelta> {
        let slice_size = slice_size.unwrap_or(REFRESH_SLICE_SIZE).max(1);
        let index = self.clone();
        let previous = self.yielding_queue.borrow().clone();
        let run = rt::start(async move {
            previous.ended().await;
            index.refresh_in_slices(slice_size).await
        });
        self.yielding_queue.replace(run.clone());
        rt::boxed(run.wait())
    }

    async fn refresh_in_slices(&self, slice_size: usize) -> RefreshDelta {
        let nothing = RefreshDelta::new(0, 0, 0, 0);
        if self.closed.get() {
            return nothing;
        }
        let (disk, disk_files) = self.scan_disk();
        let Changes { to_parse, added, updated } = self.changed_entries(&disk);
        let known_at_start: Vec<String> = self.held.borrow().pages.keys().cloned().collect();
        let generation_at_start = self.files_generation.get();
        let planned: IndexMap<String, Option<Rc<WikiPageSummary>>> = {
            let held = self.held.borrow();
            to_parse.iter().map(|entry| (entry.path.clone(), held.pages.get(&entry.path).cloned())).collect()
        };

        let mut parsed: Vec<WikiPageRow> = Vec::new();
        let mut waiting = to_parse.into_iter().peekable();
        let mut first = true;
        while waiting.peek().is_some() {
            if !first {
                rt::sleep(0).await;
                if self.closed.get() {
                    return nothing;
                }
            }
            first = false;
            let started = Instant::now();
            let mut slice = Vec::new();
            let mut taken = 0;
            while taken < slice_size && (taken == 0 || started.elapsed() < REFRESH_SLICE_BUDGET) {
                let Some(entry) = waiting.next() else { break };
                slice.extend(self.parse_file(entry));
                taken += 1;
            }
            if slice.is_empty() {
                continue;
            }
            self.transact(|| {
                for page in slice {
                    self.cache(&page);
                    parsed.push(page.row);
                }
            });
        }

        let removed: Vec<String> = {
            let held = self.held.borrow();
            known_at_start.into_iter().filter(|path| !disk.contains_key(path) && held.pages.contains_key(path)).collect()
        };
        let files = if self.files_generation.get() == generation_at_start { self.replace_files(disk_files) } else { 0 };
        for row in &parsed {
            let current = self.held.borrow().pages.get(&row.path).cloned();
            let unchanged = match (&current, planned.get(&row.path).and_then(Option::as_ref)) {
                (Some(current), Some(planned)) => Rc::ptr_eq(current, planned),
                (None, None) => true,
                _ => false,
            };
            if unchanged {
                self.adopt(row);
            }
        }
        if !removed.is_empty() {
            self.transact(|| {
                for path in &removed {
                    self.forget(path);
                }
            });
        }
        if !parsed.is_empty() || !removed.is_empty() || files > 0 {
            self.rebuild_derived();
        }
        RefreshDelta::new(added, updated, removed.len(), files)
    }

    fn scan_disk(&self) -> (IndexMap<String, DiskEntry>, WikiFiles) {
        let mut found = (IndexMap::new(), WikiFiles::new());
        scan_folder(&self.vault_root, "", &mut found);
        found
    }

    fn parse_file(&self, entry: DiskEntry) -> Option<ParsedPage> {
        let text = strict_utf8(read_bytes(&format!("{}/{}", self.vault_root, entry.path)).ok()?).ok()?;
        let result = parse_document(&text, &entry.path);
        let stem = deleting_path_extension(last_path_component(&entry.path)).to_owned();
        let row = WikiPageRow {
            title: result.title.unwrap_or(stem),
            links: all_nfc(&result.links),
            wikilinks: all_nfc(&result.wikilinks),
            path: entry.path,
            mtime: entry.mtime,
            size: entry.size,
        };
        Some(ParsedPage { row, headings: result.headings.join("\n"), body: result.body })
    }

    fn rebuild_derived(&self) {
        let mut held = self.held.borrow_mut();
        held.derived = derive_state(&held.pages, &held.files, &held.outgoing, &held.wikilinks, &self.collator);
    }

    pub fn search(&self, query: &str, limit: Option<usize>) -> Vec<WikiSearchHit> {
        let limit = limit.unwrap_or(SEARCH_LIMIT);
        let trimmed = trim_whitespaces_and_newlines(query);
        if trimmed.is_empty() {
            return Vec::new();
        }
        let Some(store) = &self.store else { return self.scan_search(trimmed, limit) };
        let hit =
            |row: super::store::WikiSearchRow| WikiSearchHit { id: row.path, title: row.title, snippet: row.snippet.replace('\n', " "), score: row.score };
        store.search(trimmed, limit as i64).into_iter().map(hit).collect()
    }

    fn scan_search(&self, query: &str, limit: usize) -> Vec<WikiSearchHit> {
        let lowered = query.to_lowercase();
        let tokens = split_on_whitespace(&lowered);
        let Some(first) = tokens.first() else { return Vec::new() };
        let mut hits = Vec::new();
        for page in self.documents() {
            let Ok(content) = self.content(&page.id) else { continue };
            let text = parse_document(&content, &page.id).body;
            let lower = text.to_lowercase();
            if !tokens.iter().all(|token| lower.contains(token)) {
                continue;
            }
            let title = page.title.to_lowercase();
            let title_bonus = if tokens.iter().any(|token| title.contains(token)) { 100.0 } else { 0.0 };
            let score = title_bonus + lower.matches(first).count() as f64;
            hits.push(WikiSearchHit { id: page.id, title: page.title, snippet: snippet(first, &text), score });
        }
        hits.sort_by(|left, right| right.score.total_cmp(&left.score));
        hits.truncate(limit);
        hits
    }
}

fn all_nfc(values: &[String]) -> Vec<String> {
    values.iter().map(|value| nfc(value)).collect()
}

fn lines_without_return(content: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in content.match_indices('\n') {
        if at > 0 && content.as_bytes()[at - 1] == b'\r' {
            continue;
        }
        lines.push(&content[start..at]);
        start = at + 1;
    }
    lines.push(&content[start..]);
    lines
}

fn scan_folder(directory: &str, relative: &str, found: &mut (IndexMap<String, DiskEntry>, WikiFiles)) {
    let Ok(children) = std::fs::read_dir(directory) else { return };
    for child in children.flatten() {
        let name = child.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let full = format!("{directory}/{name}");
        let rel = if relative.is_empty() { name.clone() } else { format!("{relative}/{name}") };
        let Ok(kind) = child.file_type() else { continue };
        if kind.is_dir() {
            scan_folder(&full, &rel, found);
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        let is_page = wiki_document_format(&name).is_some();
        let kind = wiki_file_kind(&name).filter(|kind| !is_page && WIKI_TREE_FILE_KINDS.contains(kind));
        if !is_page && kind.is_none() {
            continue;
        }
        let Ok(stat) = std::fs::metadata(&full) else { continue };
        let mtime = (stat.mtime() as f64 * 1000.0 + stat.mtime_nsec() as f64 / 1_000_000.0) / 1000.0;
        let size = stat.size() as i64;
        let id = nfc(&rel);
        match kind {
            None => found.0.insert(id.clone(), DiskEntry { path: id, mtime, size }).map(|_| ()),
            Some(kind) => found.1.insert(id.clone(), WikiFileSummary { id, name: nfc(&name), kind, modified_at: mtime, size }).map(|_| ()),
        };
    }
}

fn snippet(token: &str, body: &str) -> String {
    let lower = body.to_lowercase();
    let found = lower.find(&token.to_lowercase()).filter(|_| !token.is_empty() && text::len(&lower) == text::len(body));
    let Some(found) = found else {
        return body.chars().take(SNIPPET_RADIUS * 2).collect::<String>().replace('\n', " ");
    };
    let start = text::units_at(&lower, found);
    let (from, to) = (text::byte_at(body, start), text::byte_at(body, start + text::len(token)));
    let before: Vec<char> = body[..from].chars().collect();
    let head: String = before[before.len().saturating_sub(SNIPPET_RADIUS)..].iter().collect();
    let tail: String = body[to..].chars().take(SNIPPET_RADIUS).collect();
    format!("{head}{}{tail}", &body[from..to]).replace('\n', " ")
}

fn open_store(cache: Option<&WikiCacheTarget>, vault: &str) -> Option<WikiStore> {
    match cache {
        None => {
            let temporary = temporary_schema(Some("wiki")).ok()?;
            WikiStore::new(temporary.connection, Some(vault), Some(&temporary.schema)).ok()
        }
        Some(cache) => WikiStore::new(cache.connection.clone(), Some(vault), cache.schema.as_deref()).ok(),
    }
}
