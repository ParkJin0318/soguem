use std::process::{Command, Stdio};

use jskit::{Result, bail, err, text};
use rusqlite::{Connection, OpenFlags};
use server_data::sys::{exists, join, mkdir_all, remove};
use server_data::{
    ClusterOptions, DATABASE_NAME, DATABASE_PORT, DATABASE_USER, PostgresCluster, cluster_directory, find_postgres, has_cluster, legacy_support_directory,
    lock_path, missing_postgres_message, postmaster_pid, process_env, socket_directory_for, support_directory,
};

const SQLITE: &str = "soguem.sqlite3";

#[derive(Debug, Clone, Default)]
pub struct Seed {
    pub source: String,
    pub target: String,
    pub lock: String,
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindCount {
    pub kind: String,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seeded {
    pub title: String,
    pub kinds: Vec<KindCount>,
}

pub fn command(args: Vec<String>) -> Result<i32> {
    let force = args.iter().any(|arg| arg == "--force");
    let seeded = seed(&Seed { source: legacy_support_directory(), target: support_directory(), lock: lock_path(), force })?;
    println!("{}", seeded.title);
    for KindCount { kind, count } in seeded.kinds {
        println!("  {kind}: {count}");
    }
    Ok(0)
}

pub fn seed(plan: &Seed) -> Result<Seeded> {
    let Seed { source, target, lock, force } = plan;
    if source == target {
        bail!("원본과 사본의 자리가 같습니다: {source} — SOGUEM_HOME 을 개발용 폴더로 주십시오");
    }
    if exists(lock) {
        bail!("개발 서버가 돌고 있습니다({lock}). 내린 뒤 다시 부르십시오");
    }
    let sqlite = join(&[target, SQLITE]);
    if (has_cluster(&cluster_directory(target)) || exists(&sqlite)) && !force {
        bail!("이미 사본이 있습니다: {target}\n덮어쓰려면 --force 를 붙이십시오");
    }
    mkdir_all(target)?;
    remove(&cluster_directory(target))?;
    remove(&sqlite)?;
    if has_cluster(&cluster_directory(source)) { copy_cluster(source, target) } else { copy_sqlite(source, &sqlite) }
}

fn copy_cluster(source: &str, target: &str) -> Result<Seeded> {
    let running = cluster_directory(source);
    if postmaster_pid(&running).is_none() {
        bail!("설치본의 데이터베이스가 내려가 있습니다({running}). 앱을 열어 서버를 세운 뒤 다시 부르십시오");
    }
    let env = process_env();
    let distribution = find_postgres(target, &env).or_else(|| find_postgres(source, &env)).ok_or_else(|| err!("{}", missing_postgres_message(target)))?;
    let dump = join(&[target, "seed.dump"]);
    let dumped = Command::new(distribution.bin("pg_dump"))
        .args(["-h", &socket_directory_for(&running), "-p", &DATABASE_PORT.to_string(), "-U", DATABASE_USER, "-Fc", "-f", &dump])
        .args(["--exclude-schema", "knowledge", "--exclude-schema", "wiki"])
        .args(["--exclude-extension", "vector", "--exclude-extension", "pg_textsearch", DATABASE_NAME])
        .stdin(Stdio::null())
        .output()?;
    if !dumped.status.success() {
        bail!("설치본에서 사본을 뜨지 못했습니다: {}", text::trim(&String::from_utf8_lossy(&dumped.stderr)));
    }
    let cluster = PostgresCluster::start(ClusterOptions::new(distribution, cluster_directory(target)))?;
    let kinds = restored_kinds(&cluster, &dump);
    cluster.stop_and_wait(None);
    remove(&dump)?;
    Ok(Seeded { title: format!("복사했습니다: {}", cluster_directory(target)), kinds: kinds? })
}

fn restored_kinds(cluster: &PostgresCluster, dump: &str) -> Result<Vec<KindCount>> {
    cluster.restore_from(dump)?;
    let db = cluster.connect(None, None)?;
    let rows = db.query("SELECT kind, count(*) AS n FROM public.entities GROUP BY kind ORDER BY kind", &[]);
    db.close();
    Ok(rows?.iter().map(|row| KindCount { kind: row.text("kind"), count: row.int("n") }).collect())
}

fn copy_sqlite(source: &str, copy: &str) -> Result<Seeded> {
    let original = join(&[source, SQLITE]);
    if !exists(&original) {
        bail!("원본 DB 가 없습니다: {}·{original}", cluster_directory(source));
    }
    let db = Connection::open_with_flags(&original, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute("VACUUM INTO ?1", [copy])?;
    let mut counting = db.prepare("SELECT kind, COUNT(*) AS n FROM entities GROUP BY kind ORDER BY kind")?;
    let kinds = counting.query_map([], |row| Ok(KindCount { kind: row.get(0)?, count: row.get(1)? }))?.collect::<Result<_, _>>()?;
    Ok(Seeded { title: format!("복사했습니다(SQLite — 개발 서버가 처음 뜰 때 Postgres 로 옮긴다): {copy}"), kinds })
}
