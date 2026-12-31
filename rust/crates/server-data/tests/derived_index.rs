mod support;

use std::fs;

use server_data::*;
use support::{Folder, alone};

fn legacy_index(path: &str, model: &str, vectors: &[(&str, [f32; 3])]) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = WAL; CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE vectors(key TEXT PRIMARY KEY, embedding BLOB NOT NULL);",
    )
    .unwrap();
    db.execute("INSERT INTO meta VALUES ('model', ?1)", [model]).unwrap();
    for (key, vector) in vectors {
        let bytes: Vec<u8> = vector.iter().flat_map(|number| number.to_le_bytes()).collect();
        db.execute("INSERT INTO vectors VALUES (?1, ?2)", rusqlite::params![key, bytes]).unwrap();
    }
    db.close().unwrap();
}

fn names(folder: &Folder) -> Vec<String> {
    fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
}

fn row(path: &str, title: &str) -> WikiPageRow {
    WikiPageRow { path: path.into(), mtime: 1.0, size: 1, title: title.into(), links: vec![], wikilinks: vec![] }
}

#[test]
fn sqlite_색인의_벡터를_넘겨받고_옛_파일을_지운다_원본_db_는_건드리지_않는다() {
    let _alone = alone();
    let dir = Folder::new();
    legacy_index(&dir.at("index.sqlite3"), "fake-bigram-hash#3", &[("k1", [1.0, 0.0, 0.0]), ("k2", [0.0, 1.0, 0.0])]);
    for name in ["wiki-index-0c32c872be0c3cb9.sqlite3", "wiki-index-0c32c872be0c3cb9.sqlite3-wal", "knowledge-index.sqlite3", "soguem.sqlite3"] {
        dir.write(name, "");
    }
    let index = KnowledgeIndex::temporary().unwrap();
    let result = adopt_legacy_derived(&index, dir.path()).unwrap();
    assert_eq!(result.adopted, 2);
    for name in ["index.sqlite3", "knowledge-index.sqlite3", "wiki-index-0c32c872be0c3cb9.sqlite3", "wiki-index-0c32c872be0c3cb9.sqlite3-wal"] {
        assert!(result.removed.iter().any(|removed| removed == name), "{name}: {:?}", result.removed);
    }
    assert_eq!(names(&dir), ["soguem.sqlite3"]);
    assert_eq!(index.model().unwrap().as_deref(), Some("fake-bigram-hash#3"));
    assert_eq!(index.collect_garbage().unwrap(), 0);
    index.release_garbage();
    assert_eq!(index.collect_garbage().unwrap(), 2);
    assert_eq!(adopt_legacy_derived(&index, dir.path()).unwrap(), LegacyDerivedResult { adopted: 0, removed: vec![] });
}

#[test]
fn 새_색인에_이미_모델이_있으면_넘기지_않고_파일만_지운다() {
    let _alone = alone();
    let dir = Folder::new();
    legacy_index(&dir.at("index.sqlite3"), "other#3", &[("k1", [1.0, 0.0, 0.0])]);
    let index = KnowledgeIndex::temporary().unwrap();
    index.use_model("fake-bigram-hash", 64).unwrap();
    assert_eq!(adopt_legacy_derived(&index, dir.path()).unwrap().adopted, 0);
    assert_eq!(index.model().unwrap().as_deref(), Some("fake-bigram-hash#64"));
    assert!(!names(&dir).iter().any(|name| name.starts_with("index.sqlite3")));
}

#[test]
fn 길이가_어긋난_벡터만_빼고_나머지는_넘겨받는다() {
    let _alone = alone();
    let dir = Folder::new();
    let path = dir.at("index.sqlite3");
    legacy_index(&path, "fake-bigram-hash#3", &[("k1", [1.0, 0.0, 0.0])]);
    rusqlite::Connection::open(&path).unwrap().execute("INSERT INTO vectors VALUES ('k2', x'0000803F00')", []).unwrap();
    let index = KnowledgeIndex::temporary().unwrap();
    assert_eq!(adopt_legacy_derived(&index, dir.path()).unwrap().adopted, 1);
    assert_eq!(index.model().unwrap().as_deref(), Some("fake-bigram-hash#3"));
    assert!(names(&dir).is_empty());
}

#[test]
fn 이름으로_쓸_수_없는_스키마는_표를_만들기_전에_거절한다() {
    let _alone = alone();
    let connection = temporary_schema(None).unwrap().connection;
    let error = WikiStore::new(connection, Some("aaaa"), Some("Wiki-1")).err().unwrap();
    assert_eq!(error.to_string(), "Can't use this as a name: Wiki-1");
}

#[test]
fn vault_마다_표가_따로이고_다른_vault_의_표는_열_때_지운다_지식_색인과_한_데이터베이스를_나눠_쓴다() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(Some("wikitest")).unwrap();
    let tables = || -> Vec<String> {
        let sql = "SELECT tablename AS name FROM pg_tables WHERE schemaname = $1 ORDER BY tablename";
        connection.query(sql, pg_params![schema.as_str()]).unwrap().iter().map(|row| row.text("name")).collect()
    };
    let first = WikiStore::new(connection.clone(), Some("aaaa"), Some(&schema)).unwrap();
    first.upsert(&row("a.md", "A"), "", "본문").unwrap();
    assert_eq!(tables(), ["meta", "pages_aaaa"]);
    assert_eq!(first.load_all().iter().map(|row| row.path.as_str()).collect::<Vec<_>>(), ["a.md"]);
    let second = WikiStore::new(connection.clone(), Some("bbbb"), Some(&schema)).unwrap();
    assert_eq!(second.load_all(), []);
    assert_eq!(tables(), ["meta", "pages_bbbb"]);
}

#[test]
fn 제목_10_헤딩_4_본문_1_로_더한_bm25_맞지_않는_쪽은_빠지고_발췌는_질의_낱말_둘레다() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(Some("wikitest")).unwrap();
    let store = WikiStore::new(connection, Some("cccc"), Some(&schema)).unwrap();
    store
        .batch(|| {
            store.upsert(&row("title.md", "파이프라인 설계"), "", "서론")?;
            store.upsert(&row("body.md", "다른 제목"), "", &format!("{}본문에 파이프라인 언급", "앞 ".repeat(80)))?;
            store.upsert(&row("none.md", "무관"), "", "전혀 다른 이야기")
        })
        .unwrap();
    let hits = store.search("파이프라인", 10);
    assert_eq!(hits.iter().map(|hit| hit.path.as_str()).collect::<Vec<_>>(), ["title.md", "body.md"]);
    assert!(hits[1].snippet.starts_with('…'));
    assert!(hits[1].snippet.contains("파이프라인"));
    assert_eq!(store.search("!!", 10), []);
}
