use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Instant;

use futures::FutureExt;
use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use jskit::{Error, Result, err, num};
use serde::{Deserialize, Serialize};

use super::embedder::{Embedder, EmbedderDocument};
use super::knowledge_index::{IndexDocument, KeyedVector, KnowledgeIndex};

pub const DEFAULT_DUTY: f64 = 0.5;
pub const DEFAULT_BATCH: i64 = 8;
const PAUSE_POLL_MS: f64 = 10_000.0;
const YIELD_POLL_MS: f64 = 50.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResult {
    pub added: i64,
    pub changed: i64,
    pub removed: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncEntry {
    pub r#ref: String,
    pub hash: String,
}

pub async fn sync_source(
    index: &KnowledgeIndex,
    source: &str,
    entries: &[SyncEntry],
    load: &dyn Fn(&str) -> LocalFuture<Result<Option<IndexDocument>>>,
) -> Result<SyncResult> {
    let stored = index.hashes(source)?;
    let mut result = SyncResult::default();
    let mut seen: HashSet<&str> = HashSet::new();
    for entry in entries {
        seen.insert(&entry.r#ref);
        let before = stored.get(&entry.r#ref);
        if before == Some(&entry.hash) {
            continue;
        }
        let Some(doc) = load(&entry.r#ref).await? else {
            if before.is_some() {
                index.remove(source, &entry.r#ref)?;
                result.removed += 1;
            }
            continue;
        };
        index.put(&doc)?;
        if before.is_none() {
            result.added += 1;
        } else {
            result.changed += 1;
        }
    }
    for r#ref in stored.keys().filter(|r#ref| !seen.contains(r#ref.as_str())) {
        index.remove(source, r#ref)?;
        result.removed += 1;
    }
    Ok(result)
}

#[derive(Clone)]
pub struct EmbeddingQueueInit {
    pub index: Rc<KnowledgeIndex>,
    pub embedder: Rc<dyn Fn() -> Option<Rc<dyn Embedder>>>,
    pub pause_reason: Option<Rc<dyn Fn() -> Option<String>>>,
    pub yielding: Option<Rc<dyn Fn() -> bool>>,
    pub duty: Option<f64>,
    pub batch: Option<i64>,
    pub sleep: Option<Rc<dyn Fn(f64) -> LocalFuture<()>>>,
    pub now: Option<Rc<dyn Fn() -> f64>>,
    pub on_change: Option<Rc<dyn Fn()>>,
    pub on_error: Option<Rc<dyn Fn(&Error)>>,
}

impl EmbeddingQueueInit {
    pub fn new(index: Rc<KnowledgeIndex>, embedder: Rc<dyn Fn() -> Option<Rc<dyn Embedder>>>) -> Self {
        EmbeddingQueueInit {
            index,
            embedder,
            pause_reason: None,
            yielding: None,
            duty: None,
            batch: None,
            sleep: None,
            now: None,
            on_change: None,
            on_error: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingProgress {
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
    pub embedded: i64,
    pub busy_seconds: f64,
}

pub struct EmbeddingQueue {
    init: EmbeddingQueueInit,
    running: RefCell<Option<Deferred<Result<()>>>>,
    again: Cell<bool>,
    stopped: Cell<bool>,
    paused_reason: RefCell<Option<String>>,
    embedded_count: Cell<i64>,
    busy: Cell<f64>,
}

fn performance_now() -> f64 {
    static ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);
    ORIGIN.elapsed().as_secs_f64() * 1000.0
}

impl EmbeddingQueue {
    pub fn new(init: EmbeddingQueueInit) -> Rc<Self> {
        Rc::new(EmbeddingQueue {
            init,
            running: RefCell::new(None),
            again: Cell::new(false),
            stopped: Cell::new(false),
            paused_reason: RefCell::new(None),
            embedded_count: Cell::new(0),
            busy: Cell::new(0.0),
        })
    }

    pub fn progress(&self) -> EmbeddingProgress {
        EmbeddingProgress {
            running: self.running.borrow().is_some(),
            paused: self.paused_reason.borrow().clone(),
            embedded: self.embedded_count.get(),
            busy_seconds: num::round(self.busy.get() * 10.0) / 10.0,
        }
    }

    pub fn kick(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        if self.stopped.get() {
            return ready(Ok(()));
        }
        if let Some(running) = self.running.borrow().as_ref() {
            self.again.set(true);
            return boxed(running.wait());
        }
        let mut work = boxed(self.clone().work());
        let first = (&mut work).now_or_never();
        let done: Deferred<Result<()>> = Deferred::new();
        *self.running.borrow_mut() = Some(done.clone());
        let (queue, settle) = (self.clone(), done.clone());
        rt::spawn(async move {
            let result = match first {
                Some(result) => result,
                None => rt::caught(work).await.flatten(),
            };
            *queue.running.borrow_mut() = None;
            queue.changed();
            if queue.again.get() && !queue.stopped.get() {
                queue.again.set(false);
                drop(queue.kick());
            }
            settle.resolve(result);
        });
        self.changed();
        boxed(done.wait())
    }

    pub fn stop(&self) {
        self.stopped.set(true);
    }

    fn changed(&self) {
        if let Some(on_change) = &self.init.on_change {
            on_change();
        }
    }

    async fn pause(&self, ms: f64) {
        match &self.init.sleep {
            Some(sleep) => sleep(ms).await,
            None => rt::sleep(ms.max(0.0) as u64).await,
        }
    }

    async fn work(self: Rc<Self>) -> Result<()> {
        let now = self.init.now.clone().unwrap_or_else(|| Rc::new(performance_now));
        let duty = self.init.duty.unwrap_or(DEFAULT_DUTY).clamp(0.05, 1.0);
        let size = self.init.batch.unwrap_or(DEFAULT_BATCH);
        let index = &self.init.index;
        while !self.stopped.get() {
            let Some(embedder) = (self.init.embedder)() else { return Ok(()) };
            let reason = self.init.pause_reason.as_ref().and_then(|reason| reason());
            if reason.is_some() {
                if *self.paused_reason.borrow() != reason {
                    self.paused_reason.replace(reason);
                    self.changed();
                }
                self.pause(PAUSE_POLL_MS).await;
                continue;
            }
            if self.paused_reason.take().is_some() {
                self.changed();
            }
            if self.init.yielding.as_ref().is_some_and(|yielding| yielding()) {
                self.pause(YIELD_POLL_MS).await;
                continue;
            }
            index.use_model(&embedder.model_id(), embedder.dim())?;
            let batch = index.pending_embeddings(size)?;
            if batch.is_empty() {
                index.collect_garbage()?;
                return Ok(());
            }
            let started = now();
            let items: Vec<EmbedderDocument> = batch.iter().map(|item| EmbedderDocument { heading: item.heading.clone(), text: item.text.clone() }).collect();
            let vectors = match embedder.documents(&items).await {
                Ok(vectors) => vectors,
                Err(error) => {
                    if let Some(on_error) = &self.init.on_error {
                        on_error(&error);
                    }
                    return Ok(());
                }
            };
            let elapsed = now() - started;
            self.busy.set(self.busy.get() + elapsed / 1000.0);
            if vectors.len() < batch.len() {
                return Err(err!("{} embeddings came back for {} chunks", vectors.len(), batch.len()));
            }
            let count = batch.len() as i64;
            let rows: Vec<KeyedVector> = batch.into_iter().zip(vectors).map(|(item, vector)| KeyedVector { key: item.key, vector }).collect();
            index.put_vectors(&rows)?;
            self.embedded_count.set(self.embedded_count.get() + count);
            self.changed();
            if duty < 1.0 {
                self.pause(elapsed * (1.0 / duty - 1.0)).await;
            }
        }
        Ok(())
    }
}
