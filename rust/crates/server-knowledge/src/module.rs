use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use jskit::rt::{self, Deferred, LocalFuture, Timer, boxed, ready};
use jskit::time::now_ms;
use jskit::{Result, Value, bail, text};
use server_data::sys::{exists, join, real_path};
use server_data::{
    EmbedderDocument, EmbeddingQueue, EmbeddingQueueInit, KeyedVector, KnowledgeIndex, ModelLocations, SearchHit, SearchModels, SearchOptions, StoredChunk,
    SyncEntry, adopt_legacy_derived, adopt_legacy_models, document_id, query_terms, search as search_index, snippet, sync_source,
};
use server_host::{AppHost, AppModule, BaseServices, KnowledgeSeam, KnowledgeSource, MeetingsSeam, Parts};
use server_session::{SESSION_ENGINE, SessionEngine, pack_directory};
use shared_base::t;
use shared_protocol::{
    CliCall, KNOWLEDGE_SOURCES, KNOWLEDGE_TOPIC, KnowledgeGetArgs, KnowledgeIndexStatus, KnowledgeIndexing, KnowledgeSearchArgs, KnowledgeSearchValue,
    KnowledgeSourceName, KnowledgeSourceStatus, KnowledgeStateSource, KnowledgeStateStatus, KnowledgeStateValue, WtError,
};
use soguem_tools::{
    APP_OPERATIONS, AppKnowledgeDocument, AppKnowledgeHit, AppKnowledgeLinks, AppKnowledgeMode, AppKnowledgePair, AppKnowledgeSearch, AppKnowledgeSync,
    AppLibraryCollection, AppLibraryRemove, KnowledgeLibraryAddArgs, KnowledgeLinksArgs, KnowledgePairsArgs, KnowledgeSyncArgs,
};
use zodlite::{Shape, array, boolean, enumeration, number, object, shape, string};

use crate::extension::{KNOWLEDGE_EXTENSION, KnowledgeExtension, KnowledgeExtensionHost};
use crate::gate::KnowledgeGateContext;
use crate::library::{LIBRARY_SOURCE, LibraryCollection, LibraryCollections, LibrarySource, check_collection_name, library_prefix};
use crate::models::{KnowledgeModels, LlamaModels};
use crate::neighbors::{KnowledgeNeighbors, NeighborContext};
use crate::presentation::{hit_value, search_value};
use crate::tools::KnowledgeToolBackend;

pub const KNOWLEDGE_MODULE: &str = "knowledge";
pub const KNOWLEDGE_PACK: &str = "soguem-knowledge";
const INITIAL_SYNC_DELAY_MS: u64 = 20_000;
const CHANGE_QUIET_MS: u64 = 5_000;
const PERIODIC_SYNC_MS: u64 = 15 * 60_000;
const BATTERY_CHECK_MS: i64 = 60_000;
pub const DOCUMENT_PAGE_CHARS: usize = 20_000;
const EXCERPT_CHARS: usize = 320;
const SYNC_WAIT_MS: i64 = 120_000;
const SYNC_BATCH: i64 = 32;
const WITHIN_DOCUMENTS: i64 = 20_000;

#[derive(Clone, Default)]
pub struct KnowledgeOptions {
    pub index: Option<Rc<KnowledgeIndex>>,
    pub models: Option<Rc<dyn KnowledgeModels>>,
    pub on_battery: Option<Rc<dyn Fn() -> bool>>,
    pub initial_sync_delay_ms: Option<u64>,
    pub change_quiet_ms: Option<u64>,
    pub duty: Option<f64>,
    pub sleep: Option<Rc<dyn Fn(f64) -> LocalFuture<()>>>,
}

fn battery_power() -> bool {
    let out = Command::new("pmset").args(["-g", "ps"]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("'Battery Power'"))
}

fn open_index(host: &AppHost) -> Result<Rc<KnowledgeIndex>> {
    let index = KnowledgeIndex::open(&host.store.connection, None)?;
    let Some(home) = &host.data_directory else { return Ok(index) };
    match adopt_legacy_derived(&index, home) {
        Ok(legacy) if legacy.adopted > 0 || !legacy.removed.is_empty() => {
            jskit::console_error!("[knowledge] 예전 SQLite 색인을 거뒀습니다: 벡터 {}개를 넘겨받고 {} 지움", legacy.adopted, legacy.removed.join(", "));
        }
        Ok(_) => {}
        Err(error) => jskit::console_error!("[knowledge] 예전 SQLite 색인을 거두지 못했습니다: {error}"),
    }
    Ok(index)
}

pub fn install(host: &Rc<AppHost>, options: KnowledgeOptions) -> Result<Rc<KnowledgeModule>> {
    KnowledgeModule::new(host, options)
}

pub struct KnowledgeModule {
    me: Weak<KnowledgeModule>,
    host: Weak<AppHost>,
    options: KnowledgeOptions,
    index: Rc<KnowledgeIndex>,
    models: Rc<dyn KnowledgeModels>,
    sources: RefCell<IndexMap<KnowledgeSourceName, Rc<dyn KnowledgeSource>>>,
    queue: Rc<EmbeddingQueue>,
    timers: RefCell<HashMap<KnowledgeSourceName, Timer>>,
    periodic: RefCell<Option<Timer>>,
    initial: RefCell<Option<Timer>>,
    syncing: RefCell<HashMap<KnowledgeSourceName, Deferred<()>>>,
    battery: Cell<Option<(i64, bool)>>,
    searching: Rc<Cell<usize>>,
    wiki_root: RefCell<Option<String>>,
    pack_directory: RefCell<Option<String>>,
    closed: Cell<bool>,
    neighbors: Rc<KnowledgeNeighbors>,
    library: Rc<LibrarySource>,
}

struct Searching(Rc<Cell<usize>>);

impl Searching {
    fn new(count: &Rc<Cell<usize>>) -> Self {
        count.set(count.get() + 1);
        Searching(count.clone())
    }
}

impl Drop for Searching {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

fn eager<T: Clone + 'static>(work: impl Future<Output = Result<T>> + 'static) -> LocalFuture<Result<T>> {
    boxed(rt::start(work).wait())
}

fn frame_shape() -> Shape {
    shape! { "frameHeadings": array(string()).optional(), "frameHeadTypes": array(string()).optional() }
}

impl KnowledgeModule {
    fn new(host: &Rc<AppHost>, options: KnowledgeOptions) -> Result<Rc<Self>> {
        let models = options.models.clone().unwrap_or_else(|| LlamaModels::new());
        let index = match &options.index {
            Some(index) => index.clone(),
            None => open_index(host)?,
        };
        let library = LibrarySource::new(LibraryCollections::new(host.store.clone()));
        let mut sources: IndexMap<KnowledgeSourceName, Rc<dyn KnowledgeSource>> = IndexMap::new();
        if !library.collections.list()?.is_empty() {
            sources.insert(LIBRARY_SOURCE, library.clone());
        }
        let module = Rc::new_cyclic(|me: &Weak<Self>| {
            let searching = Rc::new(Cell::new(0));
            let embedder: Rc<dyn Fn() -> _> = Rc::new({
                let models = models.clone();
                move || models.embedder()
            });
            let (pausing, yielding, changing, finding) = (me.clone(), searching.clone(), me.clone(), me.clone());
            KnowledgeModule {
                me: me.clone(),
                host: Rc::downgrade(host),
                queue: EmbeddingQueue::new(EmbeddingQueueInit {
                    pause_reason: Some(Rc::new(move || pausing.upgrade()?.pause_reason())),
                    yielding: Some(Rc::new(move || yielding.get() > 0)),
                    duty: options.duty,
                    sleep: options.sleep.clone(),
                    on_change: Some(Rc::new(move || {
                        if let Some(module) = changing.upgrade() {
                            module.publish();
                        }
                    })),
                    on_error: Some(Rc::new(|error| jskit::console_error!("[knowledge] 임베딩 실패: {error}"))),
                    ..EmbeddingQueueInit::new(index.clone(), embedder.clone())
                }),
                neighbors: KnowledgeNeighbors::new(NeighborContext {
                    index: index.clone(),
                    embedder,
                    source: Rc::new(move |name| finding.upgrade()?.source(name)),
                }),
                options,
                index,
                models,
                sources: RefCell::new(sources),
                timers: RefCell::default(),
                periodic: RefCell::default(),
                initial: RefCell::default(),
                syncing: RefCell::default(),
                battery: Cell::default(),
                searching,
                wiki_root: RefCell::default(),
                pack_directory: RefCell::default(),
                closed: Cell::new(false),
                library,
            }
        });
        module.register_calls(host)?;
        Ok(module)
    }

    fn register_calls(self: &Rc<Self>, host: &AppHost) -> Result<()> {
        let sources = || array(enumeration(KNOWLEDGE_SOURCES)).optional();
        let search_args = object(shape! {
            "query": string(),
            "sources": sources(),
            "k": number().int().positive().max(50).optional(),
            "rerank": boolean().optional(),
            "fresh": boolean().optional(),
            "within": string().optional(),
        });
        let get_args = object(shape! { "id": string(), "offset": number().int().nonnegative().optional() });
        let nothing = || object(shape! {}).passthrough();

        let own = self.clone();
        host.intent("knowledge.search", search_args.clone(), async move |args: KnowledgeSearchArgs| own.search_page(args).await)?;
        let own = self.clone();
        host.intent("knowledge.get", get_args.clone(), async move |args: KnowledgeGetArgs| own.document(&args.id, args.offset.unwrap_or(0)))?;
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_search, search_args, async move |args: KnowledgeSearchArgs, _| own.search(args).await)?;
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_get, get_args, async move |args: KnowledgeGetArgs, _| {
            let missing = || WtError::new(format!("색인에 없는 문서입니다: {}", args.id), Some("search 결과의 id 를 그대로 넘긴다."));
            own.document(&args.id, args.offset.unwrap_or(0))?.ok_or_else(|| missing().into())
        })?;
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_status, nothing(), async move |_: Value, _| own.status())?;
        let links_args = object(shape! {
            "id": string().optional(),
            "file": string().optional(),
            "k": number().int().positive().max(30).optional(),
        });
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_links, links_args.extend(frame_shape()), async move |args: KnowledgeLinksArgs, _| own.links(args).await)?;
        let pairs_args = object(shape! {
            "min": number().min(0).max(1).optional(),
            "source": enumeration(KNOWLEDGE_SOURCES).optional(),
            "skipHeadings": array(string()).optional(),
            "perDocument": boolean().optional(),
            "limit": number().int().positive().max(20000).optional(),
        });
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_pairs, pairs_args.extend(frame_shape()), async move |args: KnowledgePairsArgs, _| own.pairs(args).await)?;
        let sync_args = object(shape! { "sources": sources(), "wait": boolean().optional() });
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_sync, sync_args, async move |args: KnowledgeSyncArgs, _| own.sync_now(args).await)?;
        let add_args = object(shape! { "name": string(), "root": string(), "label": string().optional() });
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_library_add, add_args, async move |args: KnowledgeLibraryAddArgs, _| own.add_collection(args))?;
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_library_remove, object(shape! { "name": string() }), async move |args: Value, _| {
            own.remove_collection(args["name"].as_str().unwrap_or_default()).await
        })?;
        let own = self.clone();
        host.cli(APP_OPERATIONS.knowledge_library_list, nothing(), async move |_: Value, _| own.collections())
    }

    fn own(&self) -> Rc<Self> {
        self.me.upgrade().expect("a knowledge module in use")
    }

    fn source(&self, name: KnowledgeSourceName) -> Option<Rc<dyn KnowledgeSource>> {
        self.sources.borrow().get(&name).cloned()
    }

    fn has(&self, name: KnowledgeSourceName) -> bool {
        self.sources.borrow().contains_key(&name)
    }

    fn kick(&self) {
        drop(self.queue.kick());
    }

    fn engine(&self) -> Option<Rc<SessionEngine>> {
        self.host.upgrade()?.module::<SessionEngine>(SESSION_ENGINE)
    }

    pub fn sync_all(&self) -> LocalFuture<()> {
        let own = self.own();
        let work = async move {
            if own.closed.get() {
                return;
            }
            for name in KNOWLEDGE_SOURCES.iter().copied() {
                if own.has(name) {
                    own.sync_source(name).await;
                } else if let Err(error) = own.forget(name).await {
                    jskit::console_error!("[knowledge] {name} 색인 실패: {error}");
                }
            }
        };
        boxed(rt::start(work).wait())
    }

    async fn forget(&self, name: KnowledgeSourceName) -> Result<()> {
        if !self.index.hashes(name.as_str())?.is_empty() {
            sync_source(&self.index, name.as_str(), &[], &|_| ready(Ok(None))).await?;
        }
        Ok(())
    }

    pub fn sync_source(&self, name: KnowledgeSourceName) -> LocalFuture<()> {
        let own = self.own();
        let work = async move {
            loop {
                let running = own.syncing.borrow().get(&name).cloned();
                let Some(running) = running else { break };
                running.wait().await;
            }
            let done = Deferred::new();
            own.syncing.borrow_mut().insert(name, done.clone());
            let _ = rt::caught(own.run_sync(name)).await;
            own.syncing.borrow_mut().remove(&name);
            done.resolve(());
        };
        boxed(rt::start(work).wait())
    }

    async fn run_sync(&self, name: KnowledgeSourceName) {
        let Some(source) = self.source(name).filter(|_| !self.closed.get()) else { return };
        match self.sync_entries(&source).await {
            Ok(changed) => {
                if changed {
                    self.publish();
                }
                self.kick();
            }
            Err(error) => jskit::console_error!("[knowledge] {} 색인 실패: {error}", source.label()),
        }
    }

    async fn sync_entries(&self, source: &Rc<dyn KnowledgeSource>) -> Result<bool> {
        let entries = source.entries().await?;
        let entries: Vec<_> = entries.into_iter().map(|entry| SyncEntry { r#ref: entry.reference, hash: entry.hash }).collect();
        let result = sync_source(&self.index, source.name().as_str(), &entries, &|reference| source.load(reference)).await?;
        Ok(result.added + result.changed + result.removed > 0)
    }

    fn pause_reason(&self) -> Option<String> {
        let meetings = self.host.upgrade().and_then(|host| host.module::<dyn MeetingsSeam>("meetings"));
        if meetings.is_some_and(|meetings| meetings.is_recording() || meetings.is_processing()) {
            return Some(t!("Waiting while a meeting is being recorded or processed."));
        }
        let now = now_ms();
        let known = self.battery.get().filter(|(at, _)| now - at <= BATTERY_CHECK_MS);
        let on_battery = known.map_or_else(|| self.options.on_battery.as_ref().map_or_else(battery_power, |on_battery| on_battery()), |(_, value)| value);
        if known.is_none() {
            self.battery.set(Some((now, on_battery)));
        }
        on_battery.then(|| t!("Running on battery. Continues when you plug in power."))
    }

    async fn search_page(&self, args: KnowledgeSearchArgs) -> Result<KnowledgeSearchValue> {
        let terms = query_terms(&args.query);
        let narrowed = args.sources.as_ref().is_some_and(|sources| sources.len() == 1);
        let found = self.search(args).await?;
        let hits = found.hits.iter().map(|hit| hit_value(hit, self.source(hit.source).as_deref(), &terms)).collect();
        Ok(search_value(&found, hits, narrowed, |name| self.source(name)?.section()))
    }

    async fn find(&self, args: KnowledgeSearchArgs) -> Result<AppKnowledgeSearch> {
        if args.fresh == Some(true) {
            self.sync_now(KnowledgeSyncArgs { sources: args.sources.clone(), wait: None }).await?;
        }
        let _searching = Searching::new(&self.searching);
        let lexical = |note: Option<String>| AppKnowledgeSearch { hits: Vec::new(), mode: AppKnowledgeMode::Lexical, reranked: false, note };
        let query = text::trim(&args.query);
        if query.is_empty() {
            return Ok(lexical(None));
        }
        let index = &self.index;
        let mut within = None;
        if let Some(asked) = args.within.as_deref().filter(|asked| !text::trim(asked).is_empty()) {
            within = self.resolve_within(text::trim(asked)).await?;
            if within.is_none() {
                return Ok(lexical(Some(format!(
                    "「{asked}」에 맞는 문서가 없습니다. 미팅은 meeting:<id 앞 8자>, 세션은 session:<id 앞 8자>, 위키는 vault 상대 경로로 준다."
                ))));
            }
        }
        let first = within.as_ref().and_then(|within| within.first());
        let sources: Vec<String> = if let Some(first) = first {
            index.document(first)?.into_iter().map(|document| document.source).collect()
        } else if let Some(sources) = &args.sources {
            sources.iter().map(|name| name.as_str().to_owned()).collect()
        } else {
            let asked = KNOWLEDGE_SOURCES.iter().filter(|name| self.source(**name).is_some_and(|source| !source.on_request()));
            asked.map(|name| name.as_str().to_owned()).collect()
        };
        if sources.is_empty() {
            return Ok(lexical(Some(t!("Nothing to search. Turn on the wiki, meetings or sessions module."))));
        }
        let mut embedder = self.models.embedder();
        let stats = index.stats()?;
        if let Some(embedder) = &embedder
            && index.use_model(&embedder.model_id(), embedder.dim())?
        {
            self.kick();
        }
        if stats.embedded_chunks == 0 {
            embedder = None;
        }
        let reranker = if args.rerank == Some(false) { None } else { self.models.reranker() };
        let reranks = reranker.is_some();
        let options = SearchOptions { k: Some(args.k.unwrap_or(10) as usize), sources: Some(sources), within, ..SearchOptions::default() };
        let weighted = SearchOptions { weights: args.lexical_weight.map(|weight| (weight.0, 1.0)), ..options.clone() };
        let models = SearchModels { embedder: embedder.clone(), reranker };
        let hits = match search_index(index, &models, query, weighted).await {
            Ok(hits) => hits,
            Err(error) => {
                jskit::console_error!("[knowledge] 검색 실패, BM25 로 다시: {error}");
                embedder = None;
                search_index(index, &SearchModels::default(), query, options).await?
            }
        };
        let note = if embedder.is_none() {
            Some(if self.models.embedder().is_none() {
                t!("Matched words only because there is no embedding model.")
            } else {
                t!("Matched words only because vectors are still being filled in.")
            })
        } else if stats.embedded_chunks < stats.dense_chunks {
            Some(t!("Filling in vectors ({embeddedChunks}/{denseChunks}).", embeddedChunks = stats.embedded_chunks, denseChunks = stats.dense_chunks))
        } else {
            None
        };
        Ok(AppKnowledgeSearch {
            reranked: reranks && !hits.is_empty(),
            hits: hits.into_iter().filter_map(|hit| self.app_hit(hit, query)).collect(),
            mode: if embedder.is_some() { AppKnowledgeMode::Hybrid } else { AppKnowledgeMode::Lexical },
            note,
        })
    }

    async fn resolve_within(&self, text: &str) -> Result<Option<Vec<String>>> {
        if !text.starts_with(&format!("{LIBRARY_SOURCE}:")) {
            return Ok(self.resolve_within_document(text).await?.map(|id| vec![id]));
        }
        self.flush_pending(&[LIBRARY_SOURCE]).await;
        if self.index.document(text)?.is_some() {
            return Ok(Some(vec![text.to_owned()]));
        }
        let folder = if text.ends_with('/') { text.to_owned() } else { format!("{text}/") };
        let documents = self.index.documents_under(&folder, WITHIN_DOCUMENTS)?;
        Ok((!documents.is_empty()).then_some(documents))
    }

    async fn flush_pending(&self, names: &[KnowledgeSourceName]) {
        for name in names {
            let timer = self.timers.borrow_mut().remove(name);
            if let Some(timer) = timer {
                timer.clear();
                self.sync_source(*name).await;
            }
        }
    }

    async fn resolve_within_document(&self, text: &str) -> Result<Option<String>> {
        let named = text.split_once(':');
        let own_name = named.and_then(|(name, _)| KnowledgeSourceName::parse(name)).filter(|name| self.has(*name));
        let names: Vec<KnowledgeSourceName> = own_name.map_or_else(|| self.sources.borrow().keys().copied().collect(), |name| vec![name]);
        let key = named.filter(|_| names.len() == 1).map_or(text, |(_, key)| key);
        self.flush_pending(&names).await;
        let known = |id: &str| Ok(self.index.document(id)?.is_some()) as Result<bool>;
        if known(text)? {
            return Ok(Some(text.to_owned()));
        }
        for name in names {
            let id = document_id(name.as_str(), key);
            if known(&id)? {
                return Ok(Some(id));
            }
            let reference = self.source(name).and_then(|source| source.resolve(key));
            if let Some(resolved) = reference.map(|reference| document_id(name.as_str(), &reference))
                && known(&resolved)?
            {
                return Ok(Some(resolved));
            }
            let mut prefixed = self.index.documents_with_prefix(&id, 2)?;
            if prefixed.len() == 1 {
                return Ok(prefixed.pop());
            }
        }
        Ok(None)
    }

    fn app_hit(&self, hit: SearchHit, query: &str) -> Option<AppKnowledgeHit> {
        let name = KnowledgeSourceName::parse(&hit.source)?;
        let source = self.source(name);
        let info = hit.chunk.info;
        let located = hit.anchor.as_ref().and_then(|anchor| source.as_ref()?.locate(&hit.r#ref, anchor));
        Some(AppKnowledgeHit {
            rank: hit.rank,
            id: hit.doc_id,
            source: name,
            source_label: source.map_or(hit.source, |source| source.label()),
            title: hit.title,
            heading: hit.heading,
            anchor: hit.anchor,
            snippet: hit.snippet,
            excerpt: Some(snippet(&hit.text, query, Some(EXCERPT_CHARS))),
            text: hit.text,
            location: located.or(info.location),
            r#type: info.r#type,
            updated: info.updated,
            description: info.description,
        })
    }

    async fn bring_up_to_date(&self, args: KnowledgeSyncArgs) -> Result<AppKnowledgeSync> {
        let mut synced = args.sources.unwrap_or_else(|| KNOWLEDGE_SOURCES.to_vec());
        synced.retain(|name| self.has(*name));
        for name in &synced {
            self.sync_source(*name).await;
        }
        if let Some(embedder) = self.models.embedder().filter(|_| args.wait == Some(true)) {
            let deadline = now_ms() + SYNC_WAIT_MS;
            while now_ms() < deadline {
                let pending = self.index.pending_embeddings(SYNC_BATCH)?;
                if pending.is_empty() {
                    break;
                }
                let items: Vec<_> = pending.iter().map(|row| EmbedderDocument { heading: row.heading.clone(), text: row.text.clone() }).collect();
                let vectors = embedder.documents(&items).await?;
                if vectors.len() < items.len() {
                    bail!("임베딩 {}개 가운데 {}개만 왔습니다", items.len(), vectors.len());
                }
                let rows: Vec<_> = pending.into_iter().zip(vectors).map(|(row, vector)| KeyedVector { key: row.key, vector }).collect();
                self.index.put_vectors(&rows)?;
            }
            self.publish();
        }
        let stats = self.index.stats()?;
        Ok(AppKnowledgeSync { synced, pending_embeddings: (stats.dense_chunks - stats.embedded_chunks).max(0) })
    }

    pub fn add_collection(&self, args: KnowledgeLibraryAddArgs) -> Result<AppLibraryCollection> {
        let collection = self.library.collections.add(&args.name, &args.root, args.label.as_deref())?;
        if !self.has(LIBRARY_SOURCE) {
            self.register(self.library.clone());
        }
        self.changed(LIBRARY_SOURCE);
        self.collection_value(collection)
    }

    pub fn remove_collection(&self, name: &str) -> LocalFuture<Result<AppLibraryRemove>> {
        let own = self.own();
        let name = name.to_owned();
        eager(async move {
            let removed = own.library.collections.remove(&check_collection_name(&name)?)?;
            if removed && own.has(LIBRARY_SOURCE) {
                own.sync_source(LIBRARY_SOURCE).await;
                if own.library.collections.list()?.is_empty() {
                    own.unregister(LIBRARY_SOURCE);
                }
            }
            Ok(AppLibraryRemove { removed })
        })
    }

    pub fn collections(&self) -> Result<Vec<AppLibraryCollection>> {
        self.library.collections.list()?.into_iter().map(|collection| self.collection_value(collection)).collect()
    }

    fn collection_value(&self, collection: LibraryCollection) -> Result<AppLibraryCollection> {
        let documents = self.index.documents_under(&library_prefix(&collection.id), WITHIN_DOCUMENTS)?.len() as i64;
        Ok(AppLibraryCollection { name: collection.id, root: collection.root, label: collection.label, documents })
    }

    pub fn links(&self, args: KnowledgeLinksArgs) -> LocalFuture<Result<AppKnowledgeLinks>> {
        let neighbors = self.neighbors.clone();
        boxed(async move { neighbors.links(args).await })
    }

    pub fn status(&self) -> Result<KnowledgeIndexStatus> {
        let stats = self.index.stats()?;
        let progress = self.queue.progress();
        let sources = KNOWLEDGE_SOURCES.iter().filter_map(|name| {
            let documents = stats.documents.get(name.as_str()).copied().unwrap_or(0);
            Some(KnowledgeSourceStatus { name: *name, label: self.source(*name)?.label(), documents })
        });
        Ok(KnowledgeIndexStatus {
            sources: sources.collect(),
            chunks: stats.chunks,
            dense_chunks: stats.dense_chunks,
            embedded_chunks: stats.embedded_chunks,
            embedding: self.models.embedder().is_some(),
            rerank: self.models.reranker().is_some(),
            indexing: KnowledgeIndexing { running: progress.running, paused: progress.paused },
        })
    }

    fn publish(&self) {
        let Some(host) = self.host.upgrade().filter(|_| !self.closed.get()) else { return };
        let status = match self.status() {
            Ok(status) => status,
            Err(error) => return jskit::console_error!("[knowledge] 상태를 읽지 못했습니다: {error}"),
        };
        let sources = status.sources.into_iter().map(|status| {
            let source = self.source(status.name);
            KnowledgeStateSource {
                name: status.name,
                label: status.label,
                documents: status.documents,
                section: source.as_ref().and_then(|source| source.section()),
                on_request: source.filter(|source| source.on_request()).map(|_| true),
            }
        });
        let status = KnowledgeStateStatus {
            sources: sources.collect(),
            chunks: status.chunks,
            dense_chunks: status.dense_chunks,
            embedded_chunks: status.embedded_chunks,
            embedding: status.embedding,
            rerank: status.rerank,
            indexing: status.indexing,
        };
        host.publish(KNOWLEDGE_TOPIC, &KnowledgeStateValue { available: self.has_sources(), status: Some(status) });
    }
}

impl AppModule for KnowledgeModule {
    fn name(&self) -> &str {
        KNOWLEDGE_MODULE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn KnowledgeSeam>(self.clone()).with::<KnowledgeModule>(self)
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.publish();
        let own = self.clone();
        let initial = rt::set_timeout(self.options.initial_sync_delay_ms.unwrap_or(INITIAL_SYNC_DELAY_MS), move || {
            own.initial.take();
            rt::spawn(async move {
                if own.options.models.is_none() {
                    adopt_legacy_models(&ModelLocations::default()).await;
                }
                own.sync_all().await;
                own.index.release_garbage();
            });
        });
        self.initial.replace(Some(initial));
        let own = self.clone();
        self.periodic.replace(Some(rt::set_interval(PERIODIC_SYNC_MS, move || drop(own.sync_all()))));
        ready(Ok(()))
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        let root = services.wiki.as_ref().map(|wiki| {
            let pages = join(&[&wiki.vault_root, "wiki"]);
            let root = if exists(&pages) { pages } else { wiki.vault_root.clone() };
            real_path(&root).unwrap_or(root)
        });
        self.wiki_root.replace(root);
        self.pack_directory.replace(pack_directory(&services.packs_root, KNOWLEDGE_PACK));
        if let Some(engine) = self.engine() {
            engine.extend(KnowledgeExtension::new(self.clone()));
        }
        self.kick();
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.publish();
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.closed.set(true);
        self.queue.stop();
        let timers = std::mem::take(&mut *self.timers.borrow_mut());
        for timer in timers.into_values().chain(self.initial.take()).chain(self.periodic.take()) {
            timer.clear();
        }
        if let Some(engine) = self.engine() {
            engine.unextend(KNOWLEDGE_EXTENSION);
        }
        self.models.close();
        self.index.close();
        ready(Ok(()))
    }
}

impl KnowledgeSeam for KnowledgeModule {
    fn register(&self, source: Rc<dyn KnowledgeSource>) {
        self.sources.borrow_mut().insert(source.name(), source);
        self.publish();
    }

    fn unregister(&self, name: KnowledgeSourceName) {
        self.sources.borrow_mut().shift_remove(&name);
        self.publish();
    }

    fn changed(&self, name: KnowledgeSourceName) {
        if self.closed.get() {
            return;
        }
        let own = self.own();
        let timer = rt::set_timeout(self.options.change_quiet_ms.unwrap_or(CHANGE_QUIET_MS), move || {
            own.timers.borrow_mut().remove(&name);
            drop(own.sync_source(name));
        });
        if let Some(pending) = self.timers.borrow_mut().insert(name, timer) {
            pending.clear();
        }
    }

    fn documents(&self, name: KnowledgeSourceName) -> Result<i64> {
        Ok(self.index.stats()?.documents.get(name.as_str()).copied().unwrap_or(0))
    }

    fn search(&self, args: KnowledgeSearchArgs) -> LocalFuture<Result<AppKnowledgeSearch>> {
        let own = self.own();
        boxed(async move { own.find(args).await })
    }

    fn document(&self, id: &str, offset: i64) -> Result<Option<AppKnowledgeDocument>> {
        let Some(document) = self.index.document(id)? else { return Ok(None) };
        let Some(source) = KnowledgeSourceName::parse(&document.source) else { return Ok(None) };
        let letters: Vec<char> = document_text(&self.index.document_chunks(id)?).chars().collect();
        let start = usize::try_from(offset).unwrap_or(0).min(letters.len());
        let end = letters.len().min(start + DOCUMENT_PAGE_CHARS);
        Ok(Some(AppKnowledgeDocument {
            id: id.to_owned(),
            source,
            title: document.title,
            location: document.info.location,
            text: letters[start..end].iter().collect(),
            offset: start as i64,
            next: (end < letters.len()).then_some(end as i64),
            total: letters.len() as i64,
        }))
    }

    fn sync_now(&self, args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>> {
        let own = self.own();
        eager(async move { own.bring_up_to_date(args).await })
    }

    fn pairs(&self, args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>> {
        let neighbors = self.neighbors.clone();
        boxed(async move { neighbors.pairs(args).await })
    }
}

impl KnowledgeToolBackend for KnowledgeModule {
    fn status(&self) -> Result<KnowledgeIndexStatus> {
        KnowledgeModule::status(self)
    }

    fn call_cli(&self, operation: &str, args: Value, call: CliCall) -> LocalFuture<Result<Value>> {
        match self.host.upgrade() {
            Some(host) => host.call_cli(operation, Some(args), Some(call)),
            None => ready(Err(jskit::err!("알 수 없는 연산입니다: {operation}"))),
        }
    }
}

impl KnowledgeExtensionHost for KnowledgeModule {
    fn has_sources(&self) -> bool {
        !self.sources.borrow().is_empty()
    }

    fn gate_context(&self) -> KnowledgeGateContext {
        KnowledgeGateContext {
            roots: self.wiki_root.borrow().iter().cloned().collect(),
            has_wiki: self.has(KnowledgeSourceName::Wiki),
            has_meeting: Some(self.has(KnowledgeSourceName::Meeting)),
            via: None,
        }
    }

    fn pack_directory(&self) -> Option<String> {
        self.pack_directory.borrow().clone()
    }
}

pub fn document_text(chunks: &[StoredChunk]) -> String {
    let mut parts = Vec::new();
    let mut heading = None;
    for chunk in chunks {
        if heading != Some(&chunk.heading) {
            heading = Some(&chunk.heading);
            parts.push(format!("## {}", chunk.heading));
        }
        parts.push(chunk.text.clone());
    }
    parts.join("\n\n")
}
