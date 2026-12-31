use std::fs;
use std::rc::Rc;

use rusqlite::Connection;
use server_data::sys::join;
use server_data::{OpenedDatabase, PostgresCluster, StopMode, cluster_directory, open_database, process_env};
use tempfile::TempDir;
use xtask::check_dev_data::{Entity, check, entities};
use xtask::seed_dev_data::{KindCount, Seed, Seeded, seed};

const MEETING: &str = r#"{"id":"m1","title":"주간 회의","scheduledAt":"2026-01-01T00:00:00Z","status":"done"}"#;

struct Homes {
    folder: TempDir,
}

impl Homes {
    fn new() -> Self {
        let homes = Homes { folder: tempfile::Builder::new().prefix("xt-").tempdir_in("/tmp").unwrap() };
        fs::create_dir(homes.folder.path().join("source")).unwrap();
        homes
    }

    fn at(&self, name: &str) -> String {
        join(&[self.folder.path().to_str().unwrap(), name])
    }

    fn plan(&self, force: bool) -> Seed {
        Seed { source: self.at("source"), target: self.at("target"), lock: self.at("target/server.lock"), force }
    }
}

struct Stopped(Rc<PostgresCluster>);

impl Drop for Stopped {
    fn drop(&mut self) {
        self.0.stop(StopMode::Immediate);
        self.0.stop_and_wait(None);
    }
}

fn counts(kinds: &[(&str, i64)]) -> Vec<KindCount> {
    kinds.iter().map(|(kind, count)| KindCount { kind: (*kind).to_owned(), count: *count }).collect()
}

fn refusal(plan: &Seed) -> String {
    seed(plan).unwrap_err().message()
}

fn entity(kind: &str, id: &str, doc: &str) -> Entity {
    Entity { kind: kind.to_owned(), id: id.to_owned(), doc: doc.to_owned() }
}

#[test]
fn 설치본이_예전_sqlite_면_그_사본을_뜨고_다시_뜨려면_force_를_받는다() {
    let homes = Homes::new();
    assert!(refusal(&homes.plan(false)).starts_with("원본 DB 가 없습니다: "));
    let original = Connection::open(homes.at("source/soguem.sqlite3")).unwrap();
    original
        .execute_batch("CREATE TABLE entities (kind TEXT, id TEXT, json TEXT); INSERT INTO entities VALUES ('session','s1','{}'),('meeting','m1','{}'),('session','s2','{}');")
        .unwrap();
    let copy = homes.at("target/soguem.sqlite3");
    let title = format!("복사했습니다(SQLite — 개발 서버가 처음 뜰 때 Postgres 로 옮긴다): {copy}");
    let wanted = Seeded { title, kinds: counts(&[("meeting", 1), ("session", 2)]) };
    assert_eq!(seed(&homes.plan(false)).unwrap(), wanted);
    assert!(refusal(&homes.plan(false)).starts_with(&format!("이미 사본이 있습니다: {}\n", homes.at("target"))));
    assert_eq!(seed(&homes.plan(true)).unwrap(), wanted);
    let copied: i64 = Connection::open(&copy).unwrap().query_row("SELECT count(*) FROM entities", [], |row| row.get(0)).unwrap();
    assert_eq!(copied, 3);
}

#[test]
fn 같은_자리이거나_개발_서버가_돌면_뜨지_않는다() {
    let homes = Homes::new();
    let same = Seed { target: homes.at("source"), ..homes.plan(true) };
    assert!(refusal(&same).starts_with("원본과 사본의 자리가 같습니다: "));
    fs::create_dir(homes.at("target")).unwrap();
    fs::write(homes.at("target/server.lock"), "1").unwrap();
    assert!(refusal(&homes.plan(true)).starts_with("개발 서버가 돌고 있습니다("));
}

#[test]
fn 도는_데이터베이스에서_사본을_떠_스키마를_검사한다() {
    let homes = Homes::new();
    let OpenedDatabase { cluster, store, .. } = open_database(&homes.at("source"), &process_env()).unwrap();
    let running = Stopped(cluster);
    let insert = "INSERT INTO public.entities (kind, id, doc, updated_at) VALUES ('meeting', 'm1', $1::json, 'x'), ('meeting', 'm2', '{\"id\":\"m2\"}', 'x')";
    store.connection.execute(insert, &[MEETING.into()]).unwrap();

    let seeded = seed(&homes.plan(false)).unwrap();
    assert_eq!(seeded.title, format!("복사했습니다: {}", cluster_directory(&homes.at("target"))));
    assert_eq!(seeded.kinds, counts(&[("meeting", 2)]));
    assert!(!fs::exists(homes.at("target/seed.dump")).unwrap());

    let mut copied = entities(&homes.at("target")).unwrap();
    copied.sort_by(|left, right| left.id.cmp(&right.id));
    assert_eq!(copied, [entity("meeting", "m1", MEETING), entity("meeting", "m2", r#"{"id":"m2"}"#)]);
    let lines = check(&copied).unwrap();
    assert_eq!(lines[0], "meeting: 2 (실패 1)");
    assert_eq!(lines.len(), 2);
    assert!(lines[1].starts_with("    1× title: "), "{}", lines[1]);

    store.connection.close();
    drop(running);
    assert!(refusal(&homes.plan(true)).starts_with("설치본의 데이터베이스가 내려가 있습니다("));
}

#[test]
fn 개발_데이터가_없으면_먼저_복사하라고_한다() {
    let homes = Homes::new();
    let message = entities(&homes.at("source")).unwrap_err().message();
    assert!(message.starts_with("개발용 데이터베이스가 없습니다: "), "{message}");
}

#[test]
fn 스키마가_있는_종류만_실패를_센다() {
    let rows =
        [entity("todo", "t1", "{}"), entity("setting", "theme", "\"dark\""), entity("setting", "integration-settings", "[]"), entity("meeting", "m1", MEETING)];
    let lines = check(&rows).unwrap();
    assert_eq!(lines[0], "meeting: 1 (실패 0)");
    assert_eq!(lines[1], "setting: 2 (실패 1)");
    assert!(lines[2].starts_with("    1× "));
    assert_eq!(lines[3], "todo: 1 (스키마 없음)");
}
