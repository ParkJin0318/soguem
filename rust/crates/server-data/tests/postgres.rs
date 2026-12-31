mod support;

use std::fs;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::{Result, bail, re};
use serde::{Deserialize, Serialize};
use serde_json::json;
use server_data::*;
use support::{Folder, alone, korean, same};
use zodlite::{Schema, number, object, shape, string};

struct Stopped<T: Deref<Target = PostgresCluster>>(T);

impl<T: Deref<Target = PostgresCluster>> Drop for Stopped<T> {
    fn drop(&mut self) {
        self.0.stop(StopMode::Immediate);
        self.0.stop_and_wait(None);
        if self.0.socket_directory != self.0.options.data_directory {
            let _ = fs::remove_dir(&self.0.socket_directory);
        }
    }
}

fn start(distribution: &PostgresDistribution, data: &str) -> Result<Rc<PostgresCluster>> {
    let mut options = ClusterOptions::new(distribution.clone(), data);
    options.durable = Some(false);
    PostgresCluster::start(options).map(Rc::new)
}

fn installed() -> PostgresDistribution {
    find_postgres(Folder::new().path(), &process_env()).expect("PostgreSQL 실행본")
}

fn open(dir: &Folder) -> (OpenedDatabase, Stopped<Rc<PostgresCluster>>) {
    let opened = open_database(dir.path(), &process_env()).unwrap();
    let stopped = Stopped(opened.cluster.clone());
    (opened, stopped)
}

#[test]
fn 빌드_스크립트의_판이_postgres_build_와_같다() {
    let tests = fs::canonicalize(concat!(env!("CARGO_MANIFEST_DIR"), "/tests")).unwrap();
    let script = fs::read_to_string(tests.join("../../../../scripts/build-postgres.sh")).unwrap();
    let value = |name: &str| script.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('=')).map(str::to_owned);
    assert_eq!(value("PG_VERSION").as_deref(), Some(POSTGRES_BUILD.postgres));
    assert_eq!(value("PGVECTOR_VERSION").as_deref(), Some(POSTGRES_BUILD.pgvector));
    assert_eq!(value("TEXTSEARCH_VERSION").as_deref(), Some(POSTGRES_BUILD.textsearch));
    let PostgresBuild { postgres, pgvector, textsearch } = POSTGRES_BUILD;
    assert_eq!(postgres_key(Some("arm64")), format!("pg{postgres}-vector{pgvector}-textsearch{textsearch}-arm64"));
    assert!(postgres_key(Some("x64")).ends_with("-x86_64"));
}

#[test]
fn soguem_postgres_가_가리키는_자리가_완성되지_않았으면_없는_것으로_본다() {
    let (home, given) = (Folder::new(), Folder::new());
    let env = IndexMap::from([("SOGUEM_POSTGRES".to_owned(), given.path().to_owned())]);
    assert_eq!(find_postgres(home.path(), &env), None);
}

#[test]
fn 소켓_경로가_macos_상한을_넘으면_tmp_아래_그_클러스터_몫으로_물러선다() {
    let short = "/Users/a/Library/Application Support/soguem/database";
    assert_eq!(socket_directory_for(short), short);
    let long = format!("/var/{}/database", "x".repeat(120));
    assert!(re!(r"^/tmp/soguem-pg-[0-9a-f]{12}$").test(&socket_directory_for(&long)));
    assert_eq!(socket_directory_for(&long), socket_directory_for(&long));
}

#[test]
fn 인자는_글로_가고_값은_원시_글로_온다_null_불_한글_긴_글() {
    let _alone = alone();
    let connection = temporary_schema(None).unwrap().connection;
    let long = "가".repeat(10_000);
    let quoted = "회의 \"정리\" \\ 'x'";
    let row = connection
        .get(
            "SELECT $1::text AS a, $2::boolean::text AS b, $3::text AS c, length($4::text)::text AS d, $5::int + 1 AS n",
            pg_params![None::<&str>, true, quoted, long.as_str(), 41_i64],
        )
        .unwrap()
        .unwrap();
    same(&row.to_map(), &json!({ "a": null, "b": "true", "c": quoted, "d": "10000", "n": "42" }), &"행");
}

#[test]
fn 트랜잭션은_던지면_되돌리고_안쪽은_savepoint_라_바깥을_살린다() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(None).unwrap();
    let insert = |value: i64| connection.execute(&format!("INSERT INTO {schema}.t VALUES ({value})"), &[]);
    connection.script(&format!("CREATE TABLE {schema}.t(v int)")).unwrap();
    connection
        .transaction(|| {
            insert(1)?;
            let inner: Result<()> = connection.transaction(|| {
                insert(2)?;
                bail!("안쪽")
            });
            assert_eq!(inner.unwrap_err().to_string(), "안쪽");
            Ok(())
        })
        .unwrap();
    let outer: Result<()> = connection.transaction(|| {
        insert(3)?;
        bail!("바깥")
    });
    assert_eq!(outer.unwrap_err().to_string(), "바깥");
    let rows = connection.query(&format!("SELECT v FROM {schema}.t ORDER BY v"), &[]).unwrap();
    assert_eq!(rows.iter().map(|row| row.text("v")).collect::<Vec<_>>(), ["1"]);
    assert!(!connection.in_transaction());
}

#[test]
fn 트랜잭션_안에서_패닉이_나도_되돌리고_연결을_이어_쓴다() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(None).unwrap();
    connection.script(&format!("CREATE TABLE {schema}.t(v int)")).unwrap();
    let insert = |value: i64| connection.execute(&format!("INSERT INTO {schema}.t VALUES ({value})"), &[]);
    let broken = catch_unwind(AssertUnwindSafe(|| {
        connection.transaction(|| -> Result<()> {
            insert(1)?;
            panic!("안쪽")
        })
    }));
    assert!(broken.is_err());
    assert!(!connection.in_transaction());
    connection.transaction(|| insert(2)).unwrap();
    let rows = connection.query(&format!("SELECT v FROM {schema}.t"), &[]).unwrap();
    assert_eq!(rows.iter().map(|row| row.text("v")).collect::<Vec<_>>(), ["2"]);
}

#[test]
fn 실행본이_없으면_띄우지_못한_까닭과_경로를_낸다() {
    let root = Folder::new();
    let prefix = root.at("none");
    let distribution = PostgresDistribution { prefix: prefix.clone(), key: String::new(), libpq: format!("{prefix}/lib/libpq.5.dylib") };
    let error = start(&distribution, &root.at("data")).err().unwrap();
    assert_eq!(error.to_string(), format!("ENOENT: no such file or directory, posix_spawn '{prefix}/bin/initdb'"));
    assert!(!root.exists("data"));
}

#[test]
fn 오류는_sqlstate_를_싣는다() {
    let _alone = alone();
    let connection = temporary_schema(None).unwrap().connection;
    let error = connection.query("SELECT * FROM 없는_표", &[]).unwrap_err();
    assert_eq!(error.downcast_ref::<PgError>().unwrap().code.as_deref(), Some("42P01"));
}

#[test]
fn 벡터_글과_이진_표현이_float32_를_그대로_옮긴다() {
    let _alone = alone();
    let connection = temporary_schema(None).unwrap().connection;
    let vector = [0.1_f32, -0.333_333_3, 1e-7, 12345.678];
    let sql = "SELECT $1::vector::text AS text, encode(vector_send($1::vector), 'base64') AS bytes";
    let row = connection.get(sql, pg_params![vector_text(&vector)]).unwrap().unwrap();
    assert_eq!(parse_vector(&row.text("text")), vector);
    assert_eq!(decode_vector_send(&STANDARD.decode(row.text("bytes")).unwrap()).unwrap(), vector);
}

#[test]
fn 조회_키는_예전_json_extract_와_같은_글이다_글_수_중첩_없음_nul_은_뺀다() {
    let doc = json!({ "taskID": "t1", "n": 3, "ok": true, "metadata": { "eventID": "e1" }, "list": [1], "name": "앞\0뒤", "empty": null });
    let value = |path: &str| document_value(&doc, path);
    assert_eq!(value("$.taskID").as_deref(), Some("t1"));
    assert_eq!(value("$.n").as_deref(), Some("3"));
    assert_eq!(value("$.ok").as_deref(), Some("true"));
    assert_eq!(value("$.metadata.eventID").as_deref(), Some("e1"));
    assert_eq!(value("$.list").as_deref(), Some("[1]"));
    assert_eq!(value("$.name").as_deref(), Some("앞뒤"));
    assert_eq!(value("$.empty"), None);
    assert_eq!(value("$.missing.deeper"), None);
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Numbered {
    id: String,
    n: i64,
}

fn numbered() -> Schema {
    object(shape! { "id": string(), "n": number() })
}

fn ids(store: &LocalStore) -> Vec<String> {
    store.fetch_all::<Numbered>(EntityKind::Addon, &numbered(), None).unwrap().into_iter().map(|row| row.id).collect()
}

#[test]
fn 같은_갱신_시각이면_처음_넣은_차례로_서고_고쳐_써도_자리를_지킨다() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(Some("store")).unwrap();
    let store = LocalStore::in_schema(connection, &schema, false).unwrap();
    let level = || store.connection.execute(&format!("UPDATE {schema}.entities SET updated_at = '2026-01-01T00:00:00.000Z'"), &[]).unwrap();
    for id in ["c", "a", "b"] {
        store.upsert(EntityKind::Addon, &Numbered { id: id.into(), n: 0 }).unwrap();
    }
    level();
    let changed = store.mutate(EntityKind::Addon, "c", &numbered(), |value: &mut Numbered| {
        value.n = 1;
        true
    });
    assert_eq!(changed.unwrap(), Some(Numbered { id: "c".into(), n: 1 }));
    level();
    assert_eq!(ids(&store), ["c", "a", "b"]);
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Written {
    id: String,
    z: String,
    a: i64,
}

#[test]
fn mutate_를_감싼_일이_던지면_쓰지_않고_문서의_글은_그대로_돌아온다() {
    let _alone = alone();
    let TemporarySchema { connection, schema } = temporary_schema(Some("store")).unwrap();
    let store = LocalStore::in_schema(connection, &schema, false).unwrap();
    let shape = object(shape! { "id": string(), "z": string(), "a": number() });
    let written = || Written { id: "x".into(), z: "앞\0뒤".into(), a: 1 };
    store.upsert(EntityKind::Addon, &written()).unwrap();
    let thrown: Result<()> = store.connection.transaction(|| {
        store.mutate(EntityKind::Addon, "x", &shape, |value: &mut Written| {
            value.a = 2;
            true
        })?;
        bail!("멈춤")
    });
    assert_eq!(thrown.unwrap_err().to_string(), "멈춤");
    let refused = store.mutate(EntityKind::Addon, "x", &shape, |value: &mut Written| {
        value.a = 3;
        false
    });
    assert_eq!(refused.unwrap(), None);
    assert!(!store.connection.in_transaction());
    let raw = store.connection.get(&format!("SELECT doc FROM {schema}.entities WHERE id = 'x'"), &[]).unwrap().unwrap().text("doc");
    assert_eq!(raw, r#"{"id":"x","z":"앞\u0000뒤","a":1}"#);
    assert_eq!(store.fetch::<Written>(EntityKind::Addon, "x", &shape).unwrap(), Some(written()));
}

#[test]
fn initdb_뒤에_띄우고_두_번째_시작은_도는_postgres_를_이어_쓰고_내리면_다시_띄운다() {
    let distribution = installed();
    let root = Folder::new();
    let data = root.at("data");
    let first = Stopped(start(&distribution, &data).unwrap());
    assert!(root.exists("data/PG_VERSION"));
    let second = start(&distribution, &data).unwrap();
    assert!(first.0.pid().is_some());
    assert_eq!(second.pid(), first.0.pid());
    assert!(second.adopted());
    let db = second.connect(None, None).unwrap();
    let names = db.query("SELECT extname AS name FROM pg_extension ORDER BY extname", &[]).unwrap();
    assert_eq!(names.iter().map(|row| row.text("name")).collect::<Vec<_>>(), ["pg_textsearch", "plpgsql", "vector"]);
    let locale = db.get("SELECT datcollate, datlocprovider, datlocale FROM pg_database WHERE datname = current_database()", &[]).unwrap().unwrap();
    same(&locale.to_map(), &json!({ "datcollate": "C", "datlocprovider": "b", "datlocale": "C.UTF-8" }), &"글자 차례");
    db.close();
    let before = second.pid();
    assert!(first.0.stop_and_wait(None));
    assert_eq!(postmaster_pid(&data), None);
    let third = Stopped(start(&distribution, &data).unwrap());
    assert!(third.0.pid().is_some());
    assert_ne!(third.0.pid(), before);
    third.0.connect(None, None).unwrap().close();
}

#[test]
fn 프로세스_번호가_될_수_없는_수는_읽지_않아_모든_프로세스에_신호가_가지_않는다() {
    let root = Folder::new();
    let read = |text: &str| {
        fs::write(root.at("postmaster.pid"), format!("{text}\n/data\n")).unwrap();
        postmaster_pid(root.path())
    };
    assert_eq!(read("4242"), Some(4242));
    for text in ["4294967295", "4294967296", "2147483648", "1e30", "-1", "0", "1.5", "", "abc"] {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn 죽은_postgres_가_남긴_자리는_되살려_열고_적어_둔_것을_지킨다() {
    let distribution = installed();
    let root = Folder::new();
    let data = root.at("data");
    let durable = || Stopped(Rc::new(PostgresCluster::start(ClusterOptions::new(distribution.clone(), data.as_str())).unwrap()));
    let first = durable();
    let db = first.0.connect(None, None).unwrap();
    db.script("CREATE TABLE kept(v text); INSERT INTO kept VALUES ('남은 글')").unwrap();
    let pid = first.0.pid().unwrap();
    assert_eq!(postmaster_pid(&data), Some(pid));
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) }, 0);
    assert!(first.0.stop_and_wait(None));
    db.close();
    assert_eq!(postmaster_pid(&data), Some(pid));
    let again = durable();
    assert!(!again.0.adopted());
    let db = again.0.connect(None, None).unwrap();
    assert_eq!(db.get("SELECT v FROM kept", &[]).unwrap().unwrap().text("v"), "남은 글");
    db.close();
}

#[test]
fn 메이저_판이_다른_데이터_폴더는_열지_않는다() {
    korean();
    let root = Folder::with(&[("data/PG_VERSION", "17\n")]);
    let error = start(&installed(), &root.at("data")).err().unwrap();
    assert!(error.to_string().contains("PostgreSQL 17 판"), "{error}");
}

fn legacy_store(path: &str, rows: &[(&str, &str, &str, &str)]) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode = WAL; CREATE TABLE entities (kind TEXT NOT NULL, id TEXT NOT NULL, json TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (kind, id));",
    )
    .unwrap();
    for row in rows {
        db.execute("INSERT INTO entities VALUES (?1, ?2, ?3, ?4)", *row).unwrap();
    }
    db.close().unwrap();
}

const SAME: &str = "2026-01-01T00:00:00.000Z";

#[test]
fn rowid_차례로_옮기고_json_이_아닌_행은_따로_두며_원본_파일은_이름을_바꿔_남긴다_다시_열면_할_일이_없다() {
    let dir = Folder::new();
    legacy_store(
        &dir.at("soguem.sqlite3"),
        &[
            ("addon", "b", r#"{"id":"b","n":1}"#, SAME),
            ("addon", "a", r#"{"id":"a","n":2}"#, SAME),
            ("setting", "s", r#"{"id":"s"}"#, SAME),
            ("addon", "broken", "{not json", SAME),
        ],
    );
    let (opened, _first) = open(&dir);
    let LegacyImportResult::Imported { rows, rejected, by_kind, .. } = &opened.legacy else { panic!("{:?}", opened.legacy) };
    assert_eq!((*rows, *rejected), (4, 1));
    assert_eq!((by_kind.len(), by_kind["addon"], by_kind["setting"]), (2, 3, 1));
    assert_eq!(ids(&opened.store), ["b", "a"]);
    let raw = opened.store.connection.get("SELECT raw FROM public.legacy_rejects WHERE id = 'broken'", &[]).unwrap().unwrap();
    assert_eq!(raw.text("raw"), "{not json");
    let left: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("soguem.sqlite3") && !re!("-(wal|shm)$").test(name))
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(re!(r"^soguem\.sqlite3\.migrated-[0-9]{8}T[0-9]{6}Z$").test(&left[0]), "{left:?}");
    opened.store.close();
    assert!(opened.cluster.stop_and_wait(None));

    let (again, _second) = open(&dir);
    assert_eq!(again.legacy, LegacyImportResult::Absent);
    assert_eq!(again.store.count(EntityKind::Addon, None).unwrap(), 2);
    let dump = dir.at("soguem.dump");
    again.cluster.dump_to(&dump).unwrap();
    assert!(dir.exists("soguem.dump"));
    again.store.delete(EntityKind::Addon, "a").unwrap();
    again.cluster.restore_from(&dump).unwrap();
    assert_eq!(again.store.count(EntityKind::Addon, None).unwrap(), 2);
    again.store.close();
}

#[test]
fn 글자가_깨진_행은_바꿔_옮기고_바이트_행은_따로_두며_열기를_막지_않는다() {
    let dir = Folder::new();
    let path = dir.at("soguem.sqlite3");
    legacy_store(&path, &[("addon", "a", r#"{"id":"a"}"#, SAME)]);
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("INSERT INTO entities VALUES ('addon', 'torn', CAST(?1 AS TEXT), ?2)", (b"{\"id\":\"torn\",\"t\":\"\xffA\"}".as_slice(), SAME)).unwrap();
    db.execute("INSERT INTO entities VALUES ('addon', 'blob', ?1, ?2)", (b"{}".as_slice(), SAME)).unwrap();
    db.close().unwrap();
    let (opened, _first) = open(&dir);
    assert!(matches!(opened.legacy, LegacyImportResult::Imported { rows: 3, rejected: 1, .. }), "{:?}", opened.legacy);
    let torn = opened.store.connection.get("SELECT doc::text AS doc FROM entities WHERE id = 'torn'", &[]).unwrap().unwrap();
    assert_eq!(torn.text("doc"), "{\"id\":\"torn\",\"t\":\"\u{fffd}A\"}");
    let raw = opened.store.connection.get("SELECT raw FROM public.legacy_rejects WHERE id = 'blob'", &[]).unwrap().unwrap();
    assert_eq!(raw.text("raw"), "123,125");
    opened.store.close();
}

#[test]
fn 기록_없이_표에_행이_있으면_옮기지_않고_까닭을_낸다() {
    let dir = Folder::new();
    let (first, _first) = open(&dir);
    first.store.upsert(EntityKind::Addon, &json!({ "id": "already" })).unwrap();
    legacy_store(&dir.at("soguem.sqlite3"), &[("addon", "x", r#"{"id":"x"}"#, SAME)]);
    first.store.close();
    first.cluster.stop_and_wait(None);
    let (second, _second) = open(&dir);
    assert!(matches!(second.legacy, LegacyImportResult::Skipped { .. }), "{:?}", second.legacy);
    assert!(dir.exists("soguem.sqlite3"));
    second.store.close();
}
