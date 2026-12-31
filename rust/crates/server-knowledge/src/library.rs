use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

use jskit::regex::{RegexExt, js};
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, intl, num, text, time};
use serde::{Deserialize, Serialize};
use server_data::sys::{basename, extname, is_absolute, is_directory, join, lstat, read_dir, read_text, resolve, stat};
use server_data::{DocumentInfo, EntityKind, IndexChunk, IndexDocument, LocalStore, TextSection, text_chunks};
use server_host::{KnowledgeEntry, KnowledgeSource};
use shared_base::{now, t};
use shared_protocol::{KnowledgeSourceName, WtError};
use zodlite::{Schema, object, shape, string};

pub const LIBRARY_SOURCE: KnowledgeSourceName = KnowledgeSourceName::Library;
const DOCUMENT_EXTENSIONS: [&str; 3] = [".md", ".markdown", ".txt"];
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCollection {
    pub id: String,
    pub root: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
}

fn collection_schema() -> Schema {
    object(shape! { "id": string(), "root": string(), "label": string().optional(), "addedAt": string().optional() })
}

pub fn library_prefix(collection: &str) -> String {
    format!("{LIBRARY_SOURCE}:{collection}/")
}

pub fn check_collection_name(name: &str) -> Result<String> {
    let trimmed = text::trim(name);
    let forbidden = |c: char| matches!(c, '/' | ':' | '\\' | '\0'..='\u{1f}');
    if matches!(trimmed, "" | "." | "..") || trimmed.contains(forbidden) || trimmed.chars().count() > 128 {
        return Err(WtError::new(format!("컬렉션 이름으로 쓸 수 없습니다: {name}"), Some("/ : \\ 와 제어 문자 없이 128자 이내로 준다.")).into());
    }
    Ok(trimmed.to_owned())
}

pub struct LibraryCollections {
    store: Rc<LocalStore>,
}

impl LibraryCollections {
    pub fn new(store: Rc<LocalStore>) -> Rc<Self> {
        Rc::new(LibraryCollections { store })
    }

    pub fn list(&self) -> Result<Vec<LibraryCollection>> {
        let mut found: Vec<LibraryCollection> = self.store.fetch_all(EntityKind::KnowledgeCollection, &collection_schema(), None)?;
        found.sort_by(|a, b| intl::compare(&a.id, &b.id));
        Ok(found)
    }

    pub fn get(&self, id: &str) -> Result<Option<LibraryCollection>> {
        self.store.fetch(EntityKind::KnowledgeCollection, id, &collection_schema())
    }

    pub fn add(&self, id: &str, root: &str, label: Option<&str>) -> Result<LibraryCollection> {
        let name = check_collection_name(id)?;
        if !is_absolute(root) {
            return Err(WtError::new(format!("컬렉션 폴더는 절대 경로여야 합니다: {root}"), None).into());
        }
        let folder = resolve(&[root]);
        if !is_directory(&folder) {
            return Err(WtError::new(format!("컬렉션 폴더가 없습니다: {folder}"), None).into());
        }
        let label = label.map(text::trim).filter(|label| !label.is_empty()).map(str::to_owned);
        let value = LibraryCollection { id: name, root: folder, label, added_at: Some(now()) };
        self.store.upsert(EntityKind::KnowledgeCollection, &value)?;
        Ok(value)
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        if self.get(id)?.is_none() {
            return Ok(false);
        }
        self.store.delete(EntityKind::KnowledgeCollection, id)?;
        Ok(true)
    }
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.mtime() * 1000 + meta.mtime_nsec() / 1_000_000
}

fn file_hash(meta: &std::fs::Metadata) -> String {
    format!("{}:{}", meta.len(), modified_ms(meta))
}

fn document_files(folder: &str, rel: &str, out: &mut Vec<KnowledgeEntry>) {
    for name in read_dir(folder).unwrap_or_default() {
        if name.starts_with('.') {
            continue;
        }
        let path = join(&[folder, &name]);
        let child = format!("{rel}/{name}");
        let Ok(meta) = lstat(&path) else { continue };
        if meta.is_dir() {
            if !name.ends_with("_imgs") {
                document_files(&path, &child, out);
            }
            continue;
        }
        if meta.is_file() && meta.len() <= MAX_FILE_BYTES && DOCUMENT_EXTENSIONS.contains(&extname(&name).to_lowercase().as_str()) {
            out.push(KnowledgeEntry { reference: child, hash: file_hash(&meta) });
        }
    }
}

pub fn page_anchor(heading: Option<&str>) -> Option<String> {
    let page = js(r"^(?:페이지|슬라이드|page|slide)\s+(\d+)$", "i").group(text::trim(heading?), 1)?;
    Some(format!("p{}", num::to_string(num::parse(&page))))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryDocument {
    pub title: String,
    pub chunks: Vec<IndexChunk>,
}

#[derive(Default)]
struct Section<'a> {
    heading: Option<String>,
    lines: Vec<&'a str>,
}

pub fn library_chunks(text: &str, fallback_title: &str, markdown: bool) -> LibraryDocument {
    if !markdown {
        let sections = [TextSection { heading: None, text: text.to_owned() }];
        let chunks = text_chunks(fallback_title, &sections, None).into_iter().map(|chunk| chunk.indexed(true)).collect();
        return LibraryDocument { title: fallback_title.to_owned(), chunks };
    }
    let fence = js(r"^\s*(```|~~~)", "");
    let heading = js(r"^(#{1,6})\s+(.+?)\s*#*\s*$", "");
    let body = js(r"^---\n[\s\S]*?\n---\n?", "").replace_with(text, |_| String::new());
    let mut title = None;
    let mut sections = vec![Section::default()];
    let mut fenced = false;
    for line in body.split('\n') {
        if fence.test(line) {
            fenced = !fenced;
        }
        let found = if fenced { None } else { heading.captures(line).ok().flatten() };
        match found.as_ref().map(|found| (&found[1], &found[2])) {
            Some(("#", name)) if title.is_none() => title = Some(name.to_owned()),
            Some(("##", name)) => sections.push(Section { heading: Some(name.to_owned()), lines: Vec::new() }),
            _ => sections.last_mut().expect("a first section").lines.push(line),
        }
    }
    let title = title.unwrap_or_else(|| fallback_title.to_owned());
    let mut chunks = Vec::new();
    let mut page = None;
    for section in sections {
        page = page_anchor(section.heading.as_deref()).or(page);
        for mut chunk in text_chunks(&title, &[TextSection { heading: section.heading, text: section.lines.join("\n") }], None) {
            chunk.ord = chunks.len() as i64;
            chunk.anchor = page.clone().or(chunk.anchor);
            chunks.push(chunk.indexed(true));
        }
    }
    LibraryDocument { title, chunks }
}

pub struct LibrarySource {
    pub collections: Rc<LibraryCollections>,
}

impl LibrarySource {
    pub fn new(collections: Rc<LibraryCollections>) -> Rc<Self> {
        Rc::new(LibrarySource { collections })
    }

    fn list_entries(&self) -> Result<Vec<KnowledgeEntry>> {
        let mut out = Vec::new();
        for collection in self.collections.list()? {
            document_files(&collection.root, &collection.id, &mut out);
        }
        Ok(out)
    }

    fn file(&self, reference: &str) -> Result<Option<(LibraryCollection, String)>> {
        let Some((id, rel)) = reference.split_once('/').filter(|(id, _)| !id.is_empty()) else { return Ok(None) };
        let Some(collection) = self.collections.get(id)? else { return Ok(None) };
        if rel.split('/').any(|part| part == ".." || part.is_empty()) {
            return Ok(None);
        }
        let path = join(&[&collection.root, rel]);
        let within = path.starts_with(&format!("{}/", collection.root));
        Ok(within.then_some((collection, path)))
    }

    fn load_document(&self, reference: &str) -> Result<Option<IndexDocument>> {
        let Some((collection, path)) = self.file(reference)? else { return Ok(None) };
        let (Ok(meta), Ok(text)) = (stat(&path), read_text(&path)) else { return Ok(None) };
        let extension = extname(&path);
        let name = basename(&path);
        let fallback = name.strip_suffix(&extension.to_lowercase()).filter(|stem| !stem.is_empty()).unwrap_or(&name);
        let LibraryDocument { title, chunks } = library_chunks(&text, fallback, !extension.eq_ignore_ascii_case(".txt"));
        Ok(Some(IndexDocument {
            source: LIBRARY_SOURCE.as_str().to_owned(),
            r#ref: reference.to_owned(),
            title,
            hash: file_hash(&meta),
            info: DocumentInfo {
                r#type: Some("library".to_owned()),
                location: Some(path),
                updated: Some(time::iso(modified_ms(&meta))),
                description: Some(collection.label.unwrap_or(collection.id)),
            },
            chunks,
        }))
    }
}

impl KnowledgeSource for LibrarySource {
    fn name(&self) -> KnowledgeSourceName {
        LIBRARY_SOURCE
    }

    fn label(&self) -> String {
        t!("Library")
    }

    fn on_request(&self) -> bool {
        true
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        ready(self.list_entries())
    }

    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        ready(self.load_document(reference))
    }

    fn locate(&self, reference: &str, anchor: &str) -> Option<String> {
        let (_, path) = self.file(reference).ok()??;
        Some(format!("{path}#{anchor}"))
    }
}
