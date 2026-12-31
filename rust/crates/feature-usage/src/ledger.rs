use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use agent_drivers::{TokenEvent, TokenLedgerFile, TokenLedgers};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use indexmap::IndexMap;
use jskit::rt::{self, Deferred};
use jskit::{Result, time};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore};
use sha1::{Digest, Sha1};
use shared_base::{compare_code_units, local_day_stamp};
use zodlite::{Schema, array, number, object, shape, string};

pub const LEDGER_RETENTION_DAYS: i64 = 400;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const KEY_CHARS: usize = 11;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerBucket {
    pub day: String,
    pub model: String,
    pub project: String,
    pub input: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output: i64,
    pub responses: i64,
}

impl LedgerBucket {
    pub fn total(&self) -> i64 {
        self.input + self.cache_read + self.cache_write + self.output
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerRow {
    id: String,
    agent: String,
    path: String,
    size: u64,
    modified_at: f64,
    offset: u64,
    keys: Vec<String>,
    buckets: Vec<LedgerBucket>,
}

fn row_schema() -> Schema {
    let bucket = object(shape! {
        "day": string(),
        "model": string(),
        "project": string(),
        "input": number(),
        "cacheRead": number(),
        "cacheWrite": number(),
        "output": number(),
        "responses": number(),
    });
    object(shape! {
        "id": string(),
        "agent": string(),
        "path": string(),
        "size": number(),
        "modifiedAt": number(),
        "offset": number(),
        "keys": array(string()),
        "buckets": array(bucket),
    })
}

#[derive(Clone)]
pub struct LedgerSource {
    pub agent: String,
    pub ledgers: Rc<dyn TokenLedgers>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentBucket {
    pub agent: String,
    pub bucket: LedgerBucket,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LedgerScan {
    pub files: usize,
    pub read: usize,
    pub failed: usize,
    pub error: Option<String>,
}

impl LedgerScan {
    fn fail(&mut self, message: &str) {
        self.failed += 1;
        self.error.get_or_insert_with(|| message.to_owned());
    }
}

type Rows = IndexMap<String, Rc<LedgerRow>>;
type Buckets = IndexMap<(String, String, String), LedgerBucket>;

fn key_hash(agent: &str, key: &str) -> String {
    let mut hash = URL_SAFE_NO_PAD.encode(Sha1::digest(format!("{agent}\n{key}")));
    hash.truncate(KEY_CHARS);
    hash
}

#[derive(Default)]
struct Reading {
    buckets: Buckets,
    added: Vec<String>,
}

pub struct TokenLedger {
    store: Rc<LocalStore>,
    sources: Box<dyn Fn() -> Vec<LedgerSource>>,
    now: Rc<dyn Fn() -> i64>,
    rows: RefCell<Option<Rows>>,
    seen: Rc<RefCell<HashSet<String>>>,
    running: RefCell<Option<Deferred<Result<LedgerScan>>>>,
}

impl TokenLedger {
    pub fn new(store: Rc<LocalStore>, sources: impl Fn() -> Vec<LedgerSource> + 'static) -> Rc<Self> {
        Self::at(store, sources, Rc::new(time::now_ms))
    }

    pub fn at(store: Rc<LocalStore>, sources: impl Fn() -> Vec<LedgerSource> + 'static, now: Rc<dyn Fn() -> i64>) -> Rc<Self> {
        Rc::new(TokenLedger { store, sources: Box::new(sources), now, rows: RefCell::default(), seen: Rc::default(), running: RefCell::default() })
    }

    pub fn buckets(&self) -> Result<Vec<AgentBucket>> {
        self.load()?;
        let rows = self.rows.borrow();
        let all = rows.iter().flat_map(IndexMap::values);
        Ok(all.flat_map(|row| row.buckets.iter().map(|bucket| AgentBucket { agent: row.agent.clone(), bucket: bucket.clone() })).collect())
    }

    pub fn scan(self: &Rc<Self>) -> Deferred<Result<LedgerScan>> {
        if let Some(running) = self.running.borrow().as_ref() {
            return running.clone();
        }
        let own = self.clone();
        let running = rt::start(async move {
            let scan = rt::caught(own.run()).await.flatten();
            own.running.take();
            scan
        });
        self.running.replace(Some(running.clone()));
        running
    }

    fn load(&self) -> Result<()> {
        if self.rows.borrow().is_some() {
            return Ok(());
        }
        let stored: Vec<LedgerRow> = self.store.fetch_all(EntityKind::UsageLedger, &row_schema(), None)?;
        self.seen.borrow_mut().extend(stored.iter().flat_map(|row| row.keys.iter().cloned()));
        self.rows.replace(Some(stored.into_iter().map(|row| (row.id.clone(), Rc::new(row))).collect()));
        Ok(())
    }

    fn row(&self, id: &str) -> Option<Rc<LedgerRow>> {
        self.rows.borrow().as_ref()?.get(id).cloned()
    }

    fn keep(&self, row: LedgerRow) {
        self.rows.borrow_mut().get_or_insert_default().insert(row.id.clone(), Rc::new(row));
    }

    async fn run(&self) -> Result<LedgerScan> {
        self.load()?;
        let mut scan = LedgerScan::default();
        for source in (self.sources)() {
            let mut files = match source.ledgers.list() {
                Ok(files) => files,
                Err(error) => {
                    scan.fail(&error.message());
                    continue;
                }
            };
            files.sort_by(|left, right| left.modified_at.total_cmp(&right.modified_at).then_with(|| compare_code_units(&left.path, &right.path)));
            scan.files += files.len();
            let mut present = HashSet::new();
            for file in &files {
                let id = format!("{}:{}", source.agent, file.path);
                present.insert(id.clone());
                let known = self.row(&id);
                if known.as_ref().is_some_and(|known| known.size == file.size && known.modified_at == file.modified_at) {
                    continue;
                }
                match self.read(&source, file, id, known).await {
                    Ok(row) => {
                        self.keep(row);
                        scan.read += 1;
                    }
                    Err(error) => scan.fail(&error.message()),
                }
            }
            self.prune(&source.agent, &present)?;
        }
        Ok(scan)
    }

    async fn read(&self, source: &LedgerSource, file: &TokenLedgerFile, id: String, known: Option<Rc<LedgerRow>>) -> Result<LedgerRow> {
        let rewritten = known.clone().filter(|known| file.size < known.offset);
        let base = known.filter(|_| rewritten.is_none());
        if let Some(known) = &rewritten {
            self.forget(&known.keys);
        }
        let kept = base.iter().flat_map(|row| &row.buckets);
        let buckets = kept.map(|bucket| ((bucket.day.clone(), bucket.model.clone(), bucket.project.clone()), bucket.clone())).collect();
        let reading = Rc::new(RefCell::new(Reading { buckets, added: Vec::new() }));
        let feed = {
            let (agent, seen, reading) = (source.agent.clone(), self.seen.clone(), reading.clone());
            Box::new(move |event: TokenEvent| count(&agent, &mut seen.borrow_mut(), &mut reading.borrow_mut(), event))
        };
        let offset = source.ledgers.read(file, base.as_ref().map_or(0, |row| row.offset), feed).await;
        let Reading { buckets, added } = reading.take();
        let offset = match offset {
            Ok(offset) => offset,
            Err(error) => {
                self.forget(&added);
                self.seen.borrow_mut().extend(rewritten.iter().flat_map(|known| known.keys.iter().cloned()));
                return Err(error);
            }
        };
        let row = LedgerRow {
            id,
            agent: source.agent.clone(),
            path: file.path.clone(),
            size: file.size,
            modified_at: file.modified_at,
            offset,
            keys: base.iter().flat_map(|row| row.keys.iter().cloned()).chain(added).collect(),
            buckets: buckets.into_values().collect(),
        };
        self.store.upsert(EntityKind::UsageLedger, &row)?;
        Ok(row)
    }

    fn forget(&self, keys: &[String]) {
        let mut seen = self.seen.borrow_mut();
        for key in keys {
            seen.remove(key);
        }
    }

    fn prune(&self, agent: &str, present: &HashSet<String>) -> Result<()> {
        let cutoff = local_day_stamp((self.now)() - LEDGER_RETENTION_DAYS * DAY_MS);
        let expired = |row: &LedgerRow| row.agent == agent && !present.contains(&row.id) && row.buckets.iter().all(|bucket| bucket.day < cutoff);
        let old: Vec<Rc<LedgerRow>> = self.rows.borrow().iter().flat_map(IndexMap::values).filter(|row| expired(row)).cloned().collect();
        for row in old {
            self.forget(&row.keys);
            if let Some(rows) = self.rows.borrow_mut().as_mut() {
                rows.shift_remove(&row.id);
            }
            self.store.delete(EntityKind::UsageLedger, &row.id)?;
        }
        Ok(())
    }
}

fn count(agent: &str, seen: &mut HashSet<String>, reading: &mut Reading, event: TokenEvent) {
    if let Some(key) = &event.key {
        let hash = key_hash(agent, key);
        if !seen.insert(hash.clone()) {
            return;
        }
        reading.added.push(hash);
    }
    let (day, project) = (local_day_stamp(event.at), event.project.unwrap_or_default());
    let bucket = reading.buckets.entry((day.clone(), event.model.clone(), project.clone())).or_insert_with(|| LedgerBucket {
        day,
        model: event.model,
        project,
        ..LedgerBucket::default()
    });
    bucket.input += event.input as i64;
    bucket.cache_read += event.cache_read as i64;
    bucket.cache_write += event.cache_write as i64;
    bucket.output += event.output as i64;
    bucket.responses += 1;
}
