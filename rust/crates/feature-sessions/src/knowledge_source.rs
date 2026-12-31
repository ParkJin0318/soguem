use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use agent_drivers::{SessionRecord, SessionRecordTranscript, SessionRecords, temp_cwd};
use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Result, num, text, time};
use server_data::{DocumentInfo, IndexChunk, IndexDocument, TextSection, text_chunks};
use server_host::{KnowledgeEntry, KnowledgeSource, KnowledgeTarget};
use shared_base::{from_iso, last_path_component, local_day_time, t, to_iso};
use shared_protocol::KnowledgeSourceName;
use shared_session::AgentKind;

pub const RECENT_DAYS: i64 = 90;
const DOCUMENT_FORMAT: i64 = 1;
pub const HUMAN_TURN_CHARS: usize = 4_000;
pub const REPLY_CHARS: usize = 6_000;
pub const DOCUMENT_CHARS: usize = 300_000;

fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        None => text.to_owned(),
        Some((end, _)) => format!("{} …(+{}자)", &text[..end], text[end..].chars().count()),
    }
}

fn when(at: Option<&str>) -> String {
    at.and_then(time::parse).map(local_day_time).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionMeta {
    pub session_id: String,
    pub title: String,
    pub cwd: Option<String>,
    pub directory_label: String,
    pub modified_at: f64,
    pub agent: Option<AgentKind>,
}

struct Chunks<'a> {
    title: &'a str,
    list: Vec<IndexChunk>,
}

impl Chunks<'_> {
    fn add(&mut self, heading: Option<String>, text: String, anchor: Option<&str>, dense: bool) {
        for mut chunk in text_chunks(self.title, &[TextSection { heading, text }], None) {
            chunk.ord = self.list.len() as i64;
            chunk.anchor = anchor.map(str::to_owned).or(chunk.anchor);
            self.list.push(chunk.indexed(dense));
        }
    }
}

pub fn session_document(meta: &SessionMeta, transcript: &SessionRecordTranscript, hash: &str) -> IndexDocument {
    let title = meta.title.as_str();
    let span: IndexSet<String> =
        [&transcript.started_at, &transcript.ended_at].into_iter().map(|at| when(at.as_deref())).filter(|part| !part.is_empty()).collect();
    let span = span.into_iter().collect::<Vec<_>>().join(" ~ ");
    let head = [meta.cwd.as_ref().map(|cwd| format!("폴더 {cwd}")), Some(span).filter(|span| !span.is_empty())]
        .into_iter()
        .flatten()
        .chain([format!("사람 턴 {}개", transcript.turns.len())])
        .collect::<Vec<_>>()
        .join(" · ");
    let mut chunks = Chunks { title, list: Vec::new() };
    chunks.add(None, format!("{title}\n{head}"), None, true);
    let mut humans = 0;
    let mut replies = 0;
    for (index, turn) in transcript.turns.iter().enumerate() {
        let anchor = format!("t{}", index + 1);
        let stamp = when(turn.at.as_deref());
        let stamp = if stamp.is_empty() { format!("턴 {}", index + 1) } else { stamp };
        let human = clip(&turn.human, HUMAN_TURN_CHARS);
        let length = text::len(&human);
        if humans + length <= DOCUMENT_CHARS * 2 {
            humans += length;
            chunks.add(Some(format!("{stamp} 사람")), human, Some(&anchor), true);
        }
        let reply = clip(&turn.reply, REPLY_CHARS);
        let length = text::len(&reply);
        if !reply.is_empty() && humans + replies + length <= DOCUMENT_CHARS {
            replies += length;
            chunks.add(Some(format!("{stamp} 답")), reply, Some(&anchor), false);
        }
    }
    IndexDocument {
        source: "session".to_owned(),
        r#ref: meta.session_id.clone(),
        title: title.to_owned(),
        hash: hash.to_owned(),
        info: DocumentInfo {
            description: meta.cwd.clone(),
            r#type: Some("session".to_owned()),
            updated: Some(to_iso(meta.modified_at as i64)),
            location: Some(format!("soguem knowledge get session:{}", meta.session_id)),
        },
        chunks: chunks.list,
    }
}

#[derive(Clone)]
pub struct SessionRecordStore {
    pub agent: AgentKind,
    pub records: Rc<dyn SessionRecords>,
}

#[derive(Clone)]
struct Entry {
    record: SessionRecord,
    store: SessionRecordStore,
    hash: String,
}

#[derive(Clone)]
struct CachedMeta {
    hash: String,
    meta: SessionMeta,
}

#[derive(Clone)]
pub struct SessionSourceOptions {
    pub stores: Rc<dyn Fn() -> Vec<SessionRecordStore>>,
    pub now: Rc<dyn Fn() -> i64>,
}

impl SessionSourceOptions {
    pub fn new(stores: impl Fn() -> Vec<SessionRecordStore> + 'static) -> Self {
        SessionSourceOptions { stores: Rc::new(stores), now: Rc::new(time::now_ms) }
    }
}

#[derive(Default)]
struct Known {
    files: RefCell<IndexMap<String, Entry>>,
    empty: RefCell<HashMap<String, String>>,
    metas: RefCell<HashMap<String, CachedMeta>>,
}

impl Known {
    fn set_meta(&self, reference: &str, hash: &str, meta: SessionMeta) {
        self.metas.borrow_mut().insert(reference.to_owned(), CachedMeta { hash: hash.to_owned(), meta });
    }
}

struct SessionKnowledge {
    options: SessionSourceOptions,
    known: Rc<Known>,
}

pub fn session_knowledge_source(options: SessionSourceOptions) -> Rc<dyn KnowledgeSource> {
    Rc::new(SessionKnowledge { options, known: Rc::default() })
}

fn short(reference: &str) -> String {
    text::slice(reference, 0, 8).to_owned()
}

fn directory_label(cwd: Option<&str>, record: &SessionRecord) -> String {
    cwd.map_or_else(|| record.directory.clone(), |cwd| last_path_component(cwd).to_owned())
}

async fn load_document(known: &Known, reference: &str, entry: Entry) -> Option<IndexDocument> {
    let Entry { record, store, hash } = entry;
    let transcript = store.records.read(&record).await.ok();
    let usable = transcript.filter(|read| !read.turns.is_empty() && !read.cwd.as_deref().is_some_and(|cwd| temp_cwd().test(cwd)));
    let Some(transcript) = usable else {
        known.empty.borrow_mut().insert(reference.to_owned(), hash);
        return None;
    };
    known.empty.borrow_mut().remove(reference);
    let meta = SessionMeta {
        session_id: reference.to_owned(),
        title: transcript.title.clone().unwrap_or_else(|| short(reference)),
        directory_label: directory_label(transcript.cwd.as_deref(), &record),
        cwd: transcript.cwd.clone(),
        modified_at: record.modified_at,
        agent: Some(store.agent),
    };
    known.set_meta(reference, &hash, meta.clone());
    Some(session_document(&meta, &transcript, &hash))
}

impl SessionKnowledge {
    fn scan(&self) -> Result<()> {
        let since = (self.options.now)() - RECENT_DAYS * 24 * 60 * 60 * 1000;
        let mut found = IndexMap::new();
        for store in (self.options.stores)() {
            for record in store.records.list(since as f64)? {
                let hash = format!("{DOCUMENT_FORMAT}:{}:{}", record.size, num::round(record.modified_at));
                found.insert(record.reference.clone(), Entry { record, store: store.clone(), hash });
            }
        }
        self.known.files.replace(found);
        Ok(())
    }

    fn file(&self, reference: &str) -> Option<Entry> {
        self.known.files.borrow().get(reference).cloned()
    }

    fn meta_of(&self, reference: &str) -> Option<SessionMeta> {
        let Entry { record, store, hash } = self.file(reference)?;
        let cached = self.known.metas.borrow().get(reference).cloned();
        if let Some(cached) = cached.as_ref().filter(|cached| cached.hash == hash) {
            return Some(cached.meta.clone());
        }
        let head = store.records.head(&record).unwrap_or_default();
        let cwd = record.cwd.clone().or(head.cwd);
        let title = cached.map(|cached| cached.meta.title).or_else(|| record.title.clone()).or(head.title);
        let meta = SessionMeta {
            session_id: reference.to_owned(),
            title: title.unwrap_or_else(|| short(reference)),
            directory_label: directory_label(cwd.as_deref(), &record),
            cwd,
            modified_at: record.modified_at,
            agent: Some(store.agent),
        };
        self.known.set_meta(reference, &hash, meta.clone());
        Some(meta)
    }

    fn changed(&self) -> Result<Vec<KnowledgeEntry>> {
        self.scan()?;
        let empty = self.known.empty.borrow();
        let files = self.known.files.borrow();
        Ok(files
            .iter()
            .filter(|(reference, entry)| empty.get(*reference) != Some(&entry.hash))
            .map(|(reference, entry)| KnowledgeEntry { reference: reference.clone(), hash: entry.hash.clone() })
            .collect())
    }
}

impl KnowledgeSource for SessionKnowledge {
    fn name(&self) -> KnowledgeSourceName {
        KnowledgeSourceName::Session
    }

    fn label(&self) -> String {
        t!("Session")
    }

    fn section(&self) -> Option<String> {
        Some("session".to_owned())
    }

    fn on_request(&self) -> bool {
        true
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        ready(self.changed())
    }

    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        if self.file(reference).is_none()
            && let Err(error) = self.scan()
        {
            return ready(Err(error));
        }
        let Some(entry) = self.file(reference) else { return ready(Ok(None)) };
        let (known, reference) = (self.known.clone(), reference.to_owned());
        boxed(async move { Ok(load_document(&known, &reference, entry).await) })
    }

    fn target(&self, reference: &str) -> Option<KnowledgeTarget> {
        let args = self.meta_of(reference).map(|meta| {
            let mut args = IndexMap::from([
                ("pastSessionID".to_owned(), meta.session_id),
                ("title".to_owned(), meta.title),
                ("directoryLabel".to_owned(), meta.directory_label),
                ("modifiedAt".to_owned(), num::to_string(num::round(meta.modified_at))),
            ]);
            args.extend(meta.cwd.map(|cwd| ("cwd".to_owned(), cwd)));
            args.extend(meta.agent.map(|agent| ("agent".to_owned(), agent.as_str().to_owned())));
            args
        });
        Some(KnowledgeTarget { section: "session".to_owned(), args })
    }

    fn describe(&self, _reference: &str, info: &DocumentInfo) -> Option<String> {
        let at = info.updated.as_deref().and_then(from_iso).map(local_day_time);
        let folder = info.description.as_deref().map(|path| last_path_component(path).to_owned());
        let parts: Vec<String> = [folder, at].into_iter().flatten().filter(|part| !part.is_empty()).collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}
