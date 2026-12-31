mod support;

use std::cell::{Cell, RefCell};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};

use agent_drivers::{ClaudeAgentOptions, RecordPlace, TokenFeed, TokenLedgerFile, TokenLedgers, claude_agent};
use feature_usage::{AgentBucket, LedgerScan, LedgerSource, TokenLedger};
use jskit::rt::{LocalFuture, boxed, run};
use jskit::{Result, bail, time};
use serde_json::json;
use server_data::{EntityKind, LocalStore};
use support::local;
use tempfile::TempDir;

fn now() -> i64 {
    local(2026, 11, 27, 12, 0)
}

fn noon(year: i64, month: i64, day: i64) -> String {
    time::iso(local(year, month, day, 12, 0))
}

fn line_at(id: &str, output: i64, at: &str, cwd: &str) -> String {
    let record = json!({
        "type": "assistant", "requestId": format!("req-{id}"), "timestamp": at, "cwd": cwd,
        "message": { "id": id, "model": "claude-fable-5-2", "usage": { "input_tokens": 1, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 10, "output_tokens": output } },
    });
    format!("{record}\n")
}

fn line(id: &str, output: i64) -> String {
    line_at(id, output, &noon(2026, 11, 26), "/Users/me/app")
}

type Reads = Rc<RefCell<Vec<(String, u64)>>>;

struct Watched {
    real: Rc<dyn TokenLedgers>,
    reads: Reads,
    broken: Rc<Cell<bool>>,
}

impl TokenLedgers for Watched {
    fn list(&self) -> Result<Vec<TokenLedgerFile>> {
        self.real.list()
    }

    fn read(&self, file: &TokenLedgerFile, from: u64, feed: TokenFeed) -> LocalFuture<Result<u64>> {
        let name = Path::new(&file.path).file_name().unwrap().to_string_lossy().into_owned();
        let (reading, broken) = (self.real.read(file, from, feed), self.broken.clone());
        self.reads.borrow_mut().push((name.clone(), from));
        boxed(async move {
            let offset = reading.await?;
            if broken.get() && name == "a.jsonl" {
                bail!("읽다 끊겼다");
            }
            Ok(offset)
        })
    }
}

struct Fixture {
    _root: TempDir,
    store: Rc<LocalStore>,
    project: PathBuf,
    reads: Reads,
    broken: Rc<Cell<bool>>,
    source: LedgerSource,
    ledger: Rc<TokenLedger>,
}

fn open(store: &Rc<LocalStore>, source: &LedgerSource) -> Rc<TokenLedger> {
    let source = source.clone();
    TokenLedger::at(store.clone(), move || vec![source.clone()], Rc::new(now))
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("projects/-Users-me-app");
    fs::create_dir_all(&project).unwrap();
    let place = RecordPlace { home: "/nonexistent".to_owned(), root: Some(root.path().join("projects").to_str().unwrap().to_owned()) };
    let real = claude_agent(ClaudeAgentOptions::default()).usage().unwrap().ledgers(&place).unwrap();
    let (reads, broken) = (Reads::default(), Rc::new(Cell::new(false)));
    let source = LedgerSource { agent: "claude".to_owned(), ledgers: Rc::new(Watched { real, reads: reads.clone(), broken: broken.clone() }) };
    let store = LocalStore::temporary().unwrap();
    let ledger = open(&store, &source);
    Fixture { _root: root, store, project, reads, broken, source, ledger }
}

impl Fixture {
    fn touch(&self, name: &str, seconds_ago: i64) {
        let at = UNIX_EPOCH + Duration::from_millis((now() - seconds_ago * 1000) as u64);
        File::options().write(true).open(self.project.join(name)).unwrap().set_modified(at).unwrap();
    }

    fn write(&self, name: &str, text: &str, seconds_ago: i64) {
        fs::write(self.project.join(name), text).unwrap();
        self.touch(name, seconds_ago);
    }

    fn append(&self, name: &str, text: &str, seconds_ago: i64) {
        OpenOptions::new().append(true).open(self.project.join(name)).unwrap().write_all(text.as_bytes()).unwrap();
        self.touch(name, seconds_ago);
    }

    fn last_read(&self) -> (String, u64) {
        self.reads.borrow().last().cloned().unwrap()
    }
}

async fn scan(ledger: &Rc<TokenLedger>) -> LedgerScan {
    ledger.scan().wait().await.unwrap()
}

fn scanned(files: usize, read: usize) -> LedgerScan {
    LedgerScan { files, read, ..LedgerScan::default() }
}

fn totals(buckets: &[AgentBucket]) -> (i64, i64) {
    (buckets.iter().map(|row| row.bucket.output).sum(), buckets.iter().map(|row| row.bucket.responses).sum())
}

fn counted(ledger: &TokenLedger) -> (i64, i64) {
    totals(&ledger.buckets().unwrap())
}

fn days(ledger: &TokenLedger) -> Vec<String> {
    ledger.buckets().unwrap().into_iter().map(|row| row.bucket.day).collect()
}

#[test]
fn 같은_응답의_줄과_다른_파일에_베껴_온_응답은_한_번만_센다_날짜_모델_폴더로_묶인다() {
    run(async {
        let made = fixture();
        made.write("a.jsonl", &[line("m1", 5), line("m1", 5), line("m2", 7)].concat(), 60);
        let other = line_at("m3", 11, &noon(2026, 11, 27), "/Users/me/other");
        made.write("b.jsonl", &[line("m1", 5), line("m2", 7), other].concat(), 30);

        assert_eq!(scan(&made.ledger).await, scanned(2, 2));
        let mut buckets = made.ledger.buckets().unwrap();
        assert_eq!(totals(&buckets), (23, 3));
        buckets.sort_by(|left, right| left.bucket.day.cmp(&right.bucket.day));
        let rows: Vec<_> = buckets
            .iter()
            .map(|row| (row.agent.as_str(), row.bucket.day.as_str(), row.bucket.model.as_str(), row.bucket.project.as_str(), row.bucket.responses))
            .collect();
        assert_eq!(
            rows,
            [("claude", "2026-11-26", "claude-fable-5-2", "/Users/me/app", 2), ("claude", "2026-11-27", "claude-fable-5-2", "/Users/me/other", 1),]
        );
        let first = &buckets[0].bucket;
        assert_eq!((first.input, first.cache_read, first.cache_write, first.output), (2, 200, 20, 12));
    });
}

#[test]
fn 그대로인_파일은_읽지_않고_자란_파일은_읽은_자리_뒤만_읽는다() {
    run(async {
        let made = fixture();
        let first = [line("m1", 5), line("m2", 7)].concat();
        let end = first.len() as u64;
        made.write("a.jsonl", &first, 60);
        scan(&made.ledger).await;
        assert_eq!(*made.reads.borrow(), [("a.jsonl".to_owned(), 0)]);

        assert_eq!(scan(&made.ledger).await, scanned(1, 0));
        assert_eq!(made.reads.borrow().len(), 1);

        let half = line("m3", 11);
        made.append("a.jsonl", &half[..40], 50);
        scan(&made.ledger).await;
        assert_eq!(made.last_read(), ("a.jsonl".to_owned(), end));
        assert_eq!(counted(&made.ledger), (12, 2));
        made.append("a.jsonl", &[&half[40..], &line("m2", 7)].concat(), 40);
        scan(&made.ledger).await;
        assert_eq!(made.last_read(), ("a.jsonl".to_owned(), end));
        assert_eq!(counted(&made.ledger), (23, 3));
    });
}

#[test]
fn 줄어든_파일은_센_것을_버리고_처음부터_다시_센다() {
    run(async {
        let made = fixture();
        made.write("a.jsonl", &[line("m1", 5), line("m2", 7), line("m3", 11)].concat(), 60);
        scan(&made.ledger).await;
        assert_eq!(counted(&made.ledger), (23, 3));

        made.write("a.jsonl", &[line("m1", 5), line("m9", 2)].concat(), 30);
        scan(&made.ledger).await;
        assert_eq!(made.last_read(), ("a.jsonl".to_owned(), 0));
        assert_eq!(counted(&made.ledger), (7, 2));
    });
}

#[test]
fn 읽지_못한_파일은_실패로_세고_나머지는_센다_다음에_다시_읽는다() {
    run(async {
        let made = fixture();
        made.write("a.jsonl", &line("m1", 5), 60);
        made.write("b.jsonl", &line("m2", 7), 30);
        made.broken.set(true);
        let failed = LedgerScan { failed: 1, error: Some("읽다 끊겼다".to_owned()), ..scanned(2, 1) };
        assert_eq!(scan(&made.ledger).await, failed);
        assert_eq!(counted(&made.ledger), (7, 1));
        made.broken.set(false);
        assert_eq!(scan(&made.ledger).await, scanned(2, 1));
        assert_eq!(counted(&made.ledger), (12, 2));
    });
}

#[test]
fn 서버를_다시_띄워도_읽은_자리와_센_응답이_남는다() {
    run(async {
        let made = fixture();
        let first = [line("m1", 5), line("m2", 7)].concat();
        made.write("a.jsonl", &first, 60);
        scan(&made.ledger).await;

        let again = open(&made.store, &made.source);
        assert_eq!(counted(&again), (12, 2));
        made.append("a.jsonl", &line("m3", 11), 30);
        made.write("b.jsonl", &line("m1", 5), 20);
        scan(&again).await;
        assert_eq!(made.reads.borrow()[1..], [("a.jsonl".to_owned(), first.len() as u64), ("b.jsonl".to_owned(), 0)]);
        assert_eq!(counted(&again), (23, 3));
    });
}

#[test]
fn 사라진_기록의_합은_남고_가장_최근_날이_400일보다_오래된_행만_거둔다() {
    run(async {
        let made = fixture();
        made.write("recent.jsonl", &line("m1", 5), 60);
        made.write("old.jsonl", &line_at("m2", 7, &noon(2025, 6, 1), "/Users/me/app"), 30);
        scan(&made.ledger).await;
        assert_eq!(counted(&made.ledger), (12, 2));

        fs::remove_file(made.project.join("recent.jsonl")).unwrap();
        fs::remove_file(made.project.join("old.jsonl")).unwrap();
        assert_eq!(scan(&made.ledger).await, scanned(0, 0));
        assert_eq!(days(&made.ledger), ["2026-11-26"]);
        assert_eq!(days(&open(&made.store, &made.source)), ["2026-11-26"]);
        assert_eq!(made.store.count(EntityKind::UsageLedger, None).unwrap(), 1);
    });
}

#[test]
fn 도는_훑기를_함께_기다린다() {
    run(async {
        let made = fixture();
        made.write("a.jsonl", &line("m1", 5), 60);
        let (first, second) = (made.ledger.scan(), made.ledger.scan());
        assert_eq!(first.wait().await.unwrap(), scanned(1, 1));
        assert_eq!(second.wait().await.unwrap(), scanned(1, 1));
        assert_eq!(made.reads.borrow().len(), 1);
    });
}

#[test]
fn 예전에_저장한_행을_이어_읽는다() {
    run(async {
        let made = fixture();
        let row: serde_json::Value = serde_json::from_str(include_str!("golden/row.json")).unwrap();
        made.store.upsert(EntityKind::UsageLedger, &row).unwrap();
        let ledger = open(&made.store, &made.source);
        assert_eq!(counted(&ledger), (12, 2));
        made.write("b.jsonl", &[line("m1", 5), line("m3", 11)].concat(), 30);
        scan(&ledger).await;
        assert_eq!(counted(&ledger), (23, 3));
    });
}

#[test]
fn 훑다_패닉해도_실패로_답하고_다음_훑기가_돈다() {
    run(async {
        let made = fixture();
        made.write("a.jsonl", &line("m1", 5), 60);
        let (source, stumbled) = (made.source.clone(), Cell::new(false));
        let sources = move || {
            assert!(stumbled.replace(true), "처음은 깨진다");
            vec![source.clone()]
        };
        let ledger = TokenLedger::at(made.store.clone(), sources, Rc::new(now));
        assert_eq!(ledger.scan().wait().await.unwrap_err().message(), "처음은 깨진다");
        assert_eq!(scan(&ledger).await, scanned(1, 1));
    });
}
