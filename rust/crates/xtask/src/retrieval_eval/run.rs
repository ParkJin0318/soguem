use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use agent_drivers::{AgentKind, JsonObject, RecordPlace};
use feature_sessions::{SessionRecordStore, SessionSourceOptions, session_knowledge_source};
use feature_wiki::{WIKI_SOURCE, content_hash, wiki_document};
use futures::future::try_join;
use indexmap::IndexMap;
use jskit::json as text_json;
use jskit::num::round;
use jskit::rt::{ready, sleep};
use jskit::{Num, Result, Value, err, text, time};
use serde::Deserialize;
use serde_json::json;
use server_data::sys::{exists, homedir, join, read_text, relative, write_file};
use server_data::{EMBEDDING_MODEL, IndexDocument, KnowledgeIndex, RERANK_MODEL, SearchOptions, SyncEntry, SyncResult, search, sync_source};
use server_engine::server_agents;

use super::eval_database::EvalDatabase;
use super::flags::Flags;
use super::gpu::{SAMPLE_MS, Usage, gpu_nanoseconds, sample_utilization};
use super::metrics::{Bootstrap, Query, Runs, Summary, bootstrap, latency, same_top1, summarize};
use super::models::EvalModels;
use super::results_folder;
use super::table::table;

const EVERYTHING: i64 = 1_000_000;
const PROBE_MS: u64 = 1500;
const IDLE_MS: u64 = 5000;
const THROTTLE_PAGES: usize = 80;
const TOP: usize = 10;
const SESSION: &str = "session";

struct Config {
    name: &'static str,
    weights: (f64, f64),
    rerank: bool,
}

const CONFIGS: &[Config] = &[
    Config { name: "bm25", weights: (1.0, 0.0), rerank: false },
    Config { name: "dense", weights: (0.0, 1.0), rerank: false },
    Config { name: "hybrid", weights: (0.5, 1.0), rerank: false },
    Config { name: "rerank", weights: (0.5, 1.0), rerank: true },
];

type AllRuns = IndexMap<String, Runs>;

#[derive(Default)]
struct Pass {
    runs: Runs,
    times: Vec<f64>,
    top1: i64,
    top10: i64,
}

#[derive(Deserialize)]
struct Baseline {
    pages: i64,
    seconds_per_query: IndexMap<String, Num>,
    runs: AllRuns,
}

fn tenth(value: f64) -> Num {
    Num(round(value * 10.0) / 10.0)
}

fn milliseconds(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn read_queries(vault: &str) -> Result<Vec<Query>> {
    let saved = read_text(&join(&[vault, "eval", "wiki-queries.jsonl"]))?;
    let lines = saved.split('\n').filter(|line| !text::trim(line).is_empty());
    let queries: Vec<Query> = lines.map(|line| Ok(serde_json::from_str(line)?)).collect::<Result<_>>()?;
    Ok(queries.into_iter().filter(|query| !query.relevant.is_empty()).collect())
}

fn wiki_pages(vault: &str) -> Result<IndexMap<String, String>> {
    let root = join(&[vault, "wiki"]);
    let mut paths = Vec::new();
    for folder in std::fs::read_dir(&root)? {
        let folder = folder?;
        let name = folder.file_name().to_string_lossy().into_owned();
        if !folder.file_type()?.is_dir() || name.starts_with('.') {
            continue;
        }
        let files = server_data::sys::read_dir(&join(&[&root, &name]))?;
        paths.extend(files.iter().filter(|file| file.ends_with(".html")).map(|file| join(&[&root, &name, file])));
    }
    paths.sort_by(|left, right| text::compare(left, right));
    paths.into_iter().map(|path| Ok((relative(vault, &path), read_text(&path)?))).collect()
}

struct Eval {
    vault: String,
    duty: f64,
    pages: Rc<IndexMap<String, String>>,
    queries: Vec<Query>,
    index: Rc<KnowledgeIndex>,
    models: EvalModels,
}

struct Load {
    chunks: usize,
    seconds: f64,
    usage: Usage,
}

impl Eval {
    async fn sync(&self, index: &KnowledgeIndex, pages: std::ops::Range<usize>) -> Result<SyncResult> {
        let end = pages.end.min(self.pages.len());
        let start = pages.start.min(end);
        let chosen = self.pages.iter().skip(start).take(end - start);
        let entries: Vec<SyncEntry> = chosen.map(|(reference, page)| SyncEntry { r#ref: reference.clone(), hash: content_hash(page) }).collect();
        let load = |reference: &str| -> Option<IndexDocument> { wiki_document(reference, self.pages.get(reference)?, &join(&[&self.vault, reference])) };
        sync_source(index, WIKI_SOURCE, &entries, &|reference| ready(Ok(load(reference)))).await
    }

    fn embed_pid(&self) -> Result<i64> {
        self.models.embed.server.pid().ok_or_else(|| err!("임베딩 서버가 떠 있지 않습니다"))
    }

    async fn full_speed(&self, chunks: usize, chars: usize) -> Result<Value> {
        let embed = &self.models.embed;
        embed.server.post::<Value>("/tokenize", &json!({ "content": "", "add_special": true })).await?;
        let pid = self.embed_pid()?;
        let gpu_before = gpu_nanoseconds(&[pid]);
        let sampling = sample_utilization(SAMPLE_MS);
        let started = Instant::now();
        let tokens_before = embed.embedder.tokens();
        embed.embed(&self.index, 1.0, None).await?;
        let seconds = started.elapsed().as_secs_f64();
        let usage = sampling.stop();
        let tokens = embed.embedder.tokens() - tokens_before;
        Ok(json!({
            "chunks": chunks, "chars": chars, "tokens": tokens, "seconds": tenth(seconds),
            "tokensPerSecond": Num(round(tokens as f64 / seconds)), "gpuSeconds": Num(round((gpu_nanoseconds(&[pid]) - gpu_before) / 1e8) / 10.0),
            "deviceUtilMean": usage.mean, "deviceUtilP90": usage.p90,
        }))
    }

    async fn rank(&self, config: &Config, sources: Option<&[&str]>) -> Result<Pass> {
        let mut pass = Pass::default();
        for query in &self.queries {
            let started = Instant::now();
            let options = SearchOptions {
                k: Some(TOP),
                weights: Some(config.weights),
                rerank: Some(config.rerank),
                sources: sources.map(|sources| sources.iter().map(|&source| source.to_owned()).collect()),
                ..SearchOptions::default()
            };
            let hits = search(&self.index, &self.models.search, &query.query, options).await?;
            pass.times.push(milliseconds(started));
            pass.top1 += i64::from(hits.first().is_some_and(|hit| hit.source != WIKI_SOURCE));
            pass.top10 += i64::from(hits.iter().any(|hit| hit.source != WIKI_SOURCE));
            let names = hits.iter().map(|hit| match hit.source.as_str() {
                WIKI_SOURCE => hit.r#ref.strip_prefix("wiki/").unwrap_or(&hit.r#ref).to_owned(),
                source => format!("{source}:{}", hit.r#ref),
            });
            pass.runs.insert(query.id.clone(), names.collect());
        }
        Ok(pass)
    }

    fn summaries(&self, runs: &AllRuns) -> IndexMap<String, Summary> {
        runs.iter().map(|(name, runs)| (name.clone(), summarize(&self.queries, runs))).collect()
    }

    fn compared(&self, from: &AllRuns, to: &AllRuns) -> Result<(IndexMap<String, Bootstrap>, IndexMap<String, Num>)> {
        let mut gains = IndexMap::new();
        let mut same = IndexMap::new();
        for Config { name, .. } in CONFIGS {
            let (from, to) = from.get(*name).zip(to.get(*name)).ok_or_else(|| err!("견줄 결과에 {name} 이 없습니다"))?;
            gains.insert((*name).to_owned(), bootstrap(&self.queries, from, to));
            same.insert((*name).to_owned(), same_top1(&self.queries, from, to));
        }
        Ok((gains, same))
    }

    async fn with_sessions(&self, projects: Option<&str>, ours: &AllRuns) -> Result<Value> {
        let claude = server_agents(None).get(AgentKind::Claude)?;
        let records = claude.history().and_then(|history| history.records(&RecordPlace { home: homedir(), root: projects.map(str::to_owned) }));
        let kind = claude.kind();
        let stores = move || records.iter().map(|records| SessionRecordStore { agent: kind, records: records.clone() }).collect();
        let sessions = session_knowledge_source(SessionSourceOptions::new(stores));
        let started = Instant::now();
        let entries: Vec<SyncEntry> = sessions.entries().await?.into_iter().map(|entry| SyncEntry { r#ref: entry.reference, hash: entry.hash }).collect();
        let synced = sync_source(&self.index, SESSION, &entries, &|reference| sessions.load(reference)).await?;
        let load_seconds = tenth(started.elapsed().as_secs_f64());
        let started = Instant::now();
        self.models.embed.embed(&self.index, 1.0, None).await?;
        let embed_seconds = tenth(started.elapsed().as_secs_f64());
        let mut report = projects.map_or_else(|| json!({}), |projects| json!({ "projects": projects }));
        let filled = json!({ "sessionSync": synced, "loadSeconds": load_seconds, "embedSeconds": embed_seconds });
        println!("세션을 섞은 색인 {} {}", text_json::stringify(&filled), text_json::stringify(&self.index.stats()?));
        for (name, value) in filled.as_object().into_iter().flatten() {
            report[name] = value.clone();
        }
        let passes: [(&str, &str, Option<&[&str]>); 2] = [("mixed", "소스를 거르지 않고", None), ("wikiOnly", "위키만 골라(기본 검색)", Some(&[WIKI_SOURCE]))];
        for (name, title, sources) in passes {
            let mut runs = AllRuns::new();
            let mut intruded = JsonObject::new();
            for config in CONFIGS {
                let pass = self.rank(config, sources).await?;
                intruded.insert(config.name.to_owned(), json!({ "top1": pass.top1, "top10": pass.top10 }));
                runs.insert(config.name.to_owned(), pass.runs);
            }
            let (gains, same) = self.compared(ours, &runs)?;
            let summaries = json!(self.summaries(&runs));
            print!("— {title}\n{}", table(&summaries));
            println!(
                "− 위키 색인 {} 1위가 같은 비율 {} 세션 문서가 든 질문 {}",
                text_json::stringify(&gains),
                text_json::stringify(&same),
                text_json::stringify(&intruded)
            );
            report[name] = json!({
                "table": summaries,
                "− wiki index (nDCG@10, 95%)": gains,
                "sameTop1": same,
                "queries with a session hit (top1, top10)": intruded,
            });
        }
        sync_source(&self.index, SESSION, &[], &|_| ready(Ok(None))).await?;
        self.index.release_garbage();
        Ok(report)
    }

    /// Embed one slice of the pages at the duty the app uses, on an index of its own.
    async fn throttled(&self, pages: std::ops::Range<usize>, yielding: Option<Rc<dyn Fn() -> bool>>) -> Result<Load> {
        let index = KnowledgeIndex::temporary()?;
        self.sync(&index, pages).await?;
        let chunks = index.pending_embeddings(EVERYTHING)?.len();
        let sampling = sample_utilization(SAMPLE_MS);
        let started = Instant::now();
        self.models.embed.embed(&index, self.duty, yielding).await?;
        Ok(Load { chunks, seconds: started.elapsed().as_secs_f64(), usage: sampling.stop() })
    }

    async fn throttled_with_searches(&self) -> Result<Value> {
        let searching = Rc::new(Cell::new(false));
        let throttling = Cell::new(true);
        let times = RefCell::new(Vec::new());
        let busy = searching.clone();
        let embedding = async {
            let load = self.throttled(0..THROTTLE_PAGES, Some(Rc::new(move || busy.get()))).await;
            throttling.set(false);
            load
        };
        let probing = async {
            for query in self.queries.iter().cycle() {
                if !throttling.get() {
                    break;
                }
                let started = Instant::now();
                searching.set(true);
                let found = search(&self.index, &self.models.search, &query.query, SearchOptions { k: Some(TOP), ..SearchOptions::default() }).await;
                searching.set(false);
                found?;
                times.borrow_mut().push(milliseconds(started));
                sleep(PROBE_MS).await;
            }
            Ok(())
        };
        let (Load { chunks, seconds, usage }, ()) = try_join(embedding, probing).await?;
        let times = times.take();
        let (mean, p90) = latency(&times);
        Ok(json!({
            "duty": Num(self.duty), "chunks": chunks, "seconds": tenth(seconds), "deviceUtilMean": usage.mean, "deviceUtilP90": usage.p90,
            "searches": times.len(), "searchMsMean": mean, "searchMsP90": p90,
        }))
    }

    async fn measure_throttle(&self, result: &mut JsonObject) -> Result<()> {
        let throttle = self.throttled_with_searches().await?;
        println!("조절한 임베딩 {}", text_json::pretty(&throttle));
        let pid = self.embed_pid()?;
        let gpu_before = gpu_nanoseconds(&[pid]);
        let Load { chunks, seconds, usage } = self.throttled(THROTTLE_PAGES..THROTTLE_PAGES * 2, None).await?;
        let gpu_seconds = (gpu_nanoseconds(&[pid]) - gpu_before) / 1e9;
        let quiet = json!({
            "duty": Num(self.duty), "chunks": chunks, "seconds": tenth(seconds), "deviceUtilMean": usage.mean, "deviceUtilP90": usage.p90,
            "serverGPUSeconds": tenth(gpu_seconds), "serverGPUShare": Num(round(1000.0 * gpu_seconds / seconds) / 10.0),
        });
        println!("검색 없이 조절한 임베딩 {}", text_json::pretty(&quiet));
        let sampling = sample_utilization(SAMPLE_MS);
        sleep(IDLE_MS).await;
        let idle = sampling.stop();
        println!("쉬는 동안 장치 사용률 {}", text_json::stringify(&idle));
        result.extend([("throttle".to_owned(), throttle), ("quietThrottle".to_owned(), quiet), ("idleDeviceUtil".to_owned(), json!(idle))]);
        Ok(())
    }

    fn against_baseline(&self, frozen: &str, ours: &AllRuns) -> Result<Value> {
        let kb: Baseline = serde_json::from_str(&read_text(frozen)?)?;
        let (gains, same) = self.compared(&kb.runs, ours)?;
        let summaries = json!(self.summaries(&kb.runs));
        print!("{}", table(&summaries));
        println!("ours − kb(고정본) {} 1위가 같은 비율 {}", text_json::stringify(&gains), text_json::stringify(&same));
        Ok(json!({
            "source": frozen, "pages": kb.pages, "secondsPerQuery": kb.seconds_per_query,
            "table": summaries, "ours − kb (nDCG@10, 95%)": gains, "sameTop1": same,
        }))
    }
}

pub async fn command(args: Vec<String>) -> Result<()> {
    let flags = Flags::new(args);
    let vault = flags.value("--vault").ok_or_else(|| err!("--vault <vault 폴더> 를 주십시오"))?.to_owned();
    let results = results_folder().to_string_lossy().into_owned();
    let queries = read_queries(&vault)?;
    let pages = Rc::new(wiki_pages(&vault)?);
    let database = EvalDatabase::open(&results)?;
    if flags.has("--fresh") {
        database.drop_index("wiki_index")?;
    }
    let index = database.index("wiki_index")?;
    let eval = Eval { vault, duty: flags.number("--duty", 0.5), pages, queries, index, models: EvalModels::new()? };
    let throttle_only = flags.has("--throttle-only");

    let mut result = JsonObject::new();
    result.insert("when".to_owned(), json!(time::now_iso()));
    result.insert("vault".to_owned(), json!(eval.vault));
    result.insert("pages".to_owned(), json!(eval.pages.len()));
    result.insert("queries".to_owned(), json!(eval.queries.len()));
    result.insert("models".to_owned(), json!({ "embed": EMBEDDING_MODEL.id, "rerank": RERANK_MODEL.id }));

    let synced = eval.sync(&eval.index, 0..eval.pages.len()).await?;
    let pending = eval.index.pending_embeddings(EVERYTHING)?;
    let chars: usize = pending.iter().map(|chunk| chunk.text.chars().count() + chunk.heading.chars().count()).sum();
    println!("쪽 {}개 · 동기화 {} · 임베딩할 조각 {}개({chars}자)", eval.pages.len(), text_json::stringify(&synced), pending.len());
    let full_speed = if pending.is_empty() { None } else { Some(eval.full_speed(pending.len(), chars).await?) };
    let stats = eval.index.stats()?;
    result.insert("index".to_owned(), json!(stats));
    if let Some(full_speed) = full_speed {
        println!("꽉 채운 임베딩 {}", text_json::pretty(&full_speed));
        result.insert("fullSpeed".to_owned(), full_speed);
    }
    println!("색인 {}", text_json::pretty(&stats));

    let mut ours = AllRuns::new();
    let mut rows = JsonObject::new();
    for config in CONFIGS.iter().filter(|_| !throttle_only) {
        let pass = eval.rank(config, None).await?;
        let (mean, p90) = latency(&pass.times);
        let mut row = summarize(&eval.queries, &pass.runs);
        row.extend([("msMean".to_owned(), mean), ("msP90".to_owned(), p90)]);
        rows.insert(config.name.to_owned(), json!(row));
        ours.insert(config.name.to_owned(), pass.runs);
    }
    let rows = Value::Object(rows);
    print!("{}", table(&rows));
    result.insert("table".to_owned(), rows);

    let sessions = if !throttle_only && flags.has("--with-sessions") {
        Some(eval.with_sessions(flags.value("--with-sessions").filter(|folder| !folder.starts_with("--")), &ours).await?)
    } else {
        None
    };
    if !flags.has("--skip-throttle") {
        eval.measure_throttle(&mut result).await?;
    }
    let frozen = flags.value("--kb-baseline").map_or_else(|| join(&[&results, "kb-baseline.json"]), str::to_owned);
    if !throttle_only && !flags.has("--skip-kb") && exists(&frozen) {
        result.insert("baseline".to_owned(), eval.against_baseline(&frozen, &ours)?);
    }
    if let Some(sessions) = sessions {
        result.insert("withSessions".to_owned(), sessions);
    }
    if !throttle_only {
        write_file(&join(&[&results, "phase0-runs.json"]), format!("{}\n", text_json::stringify(&ours)))?;
    }
    let report = join(&[&results, if throttle_only { "phase0-throttle.json" } else { "phase0.json" }]);
    write_file(&report, format!("{}\n", text_json::pretty(&result)))?;
    eval.index.close();
    println!("결과: {report}");
    Ok(())
}
