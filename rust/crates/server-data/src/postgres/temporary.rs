use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use jskit::Result;
use jskit::num;

use super::cluster::{ClusterOptions, PostgresCluster, StopMode, postmaster_pid};
use super::connection::{PgConnection, PgConnectionOptions, PgError};
use super::distribution::{find_postgres, missing_postgres_message, process_env};
use crate::paths::support_directory;
use crate::process_alive::process_alive;
use crate::sys::{join, make_temp_directory, read_dir, remove, tmpdir};

const PREFIX: &str = "soguem-pg-temp-";

struct Shared {
    cluster: PostgresCluster,
    directory: String,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static NEXT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static CONNECTION: RefCell<Option<Rc<PgConnection>>> = const { RefCell::new(None) };
}

pub struct TemporarySchema {
    pub connection: Rc<PgConnection>,
    pub schema: String,
}

pub fn reap_temporary_clusters(directory: Option<&str>) -> Result<i64> {
    let directory = directory.map_or_else(tmpdir, str::to_string);
    let Ok(names) = read_dir(&directory) else { return Ok(0) };
    let mut reaped = 0;
    for name in names {
        let Some(rest) = name.strip_prefix(PREFIX) else { continue };
        let owner = num::parse(rest.split('-').next().unwrap_or_default());
        if owner.is_nan() || owner <= 0.0 || owner == f64::from(std::process::id()) || (owner.fract() == 0.0 && process_alive(owner as i64)) {
            continue;
        }
        let path = join(&[&directory, &name]);
        if let Some(pid) = postmaster_pid(&join(&[&path, "data"])) {
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGQUIT) };
        }
        remove(&path)?;
        reaped += 1;
    }
    Ok(reaped)
}

fn start() -> Result<Shared> {
    let home = support_directory();
    let Some(distribution) = find_postgres(&home, &process_env()) else {
        return Err(PgError::new(missing_postgres_message(&home)).into());
    };
    reap_temporary_clusters(None)?;
    let directory = make_temp_directory(&join(&[&tmpdir(), &format!("{PREFIX}{}-", std::process::id())]))?;
    let mut options = ClusterOptions::new(distribution, join(&[&directory, "data"]));
    options.log_path = Some(join(&[&directory, "postgres.log"]));
    options.durable = Some(false);
    options.follow_parent = Some(true);
    let cluster = PostgresCluster::start(options)?;
    unsafe { libc::atexit(clean_up) };
    Ok(Shared { cluster, directory })
}

extern "C" fn clean_up() {
    let Ok(mut shared) = SHARED.lock() else { return };
    let Some(Shared { cluster, directory }) = shared.take() else { return };
    cluster.stop(StopMode::Immediate);
    let pid = cluster.pid();
    drop(cluster);
    let deadline = Instant::now() + Duration::from_secs(5);
    while pid.is_some_and(process_alive) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = remove(&directory);
}

fn shared_options() -> Result<PgConnectionOptions> {
    let mut shared = SHARED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if shared.is_none() {
        *shared = Some(start()?);
    }
    let cluster = &shared.as_ref().expect("started above").cluster;
    Ok(cluster.connection_options(None, Some("soguem-temporary")))
}

fn thread_connection() -> Result<Rc<PgConnection>> {
    if let Some(connection) = CONNECTION.with_borrow(|held| held.clone().filter(|connection| !connection.closed())) {
        return Ok(connection);
    }
    let connection = PgConnection::open(shared_options()?)?;
    CONNECTION.set(Some(connection.clone()));
    Ok(connection)
}

pub fn temporary_schema(label: Option<&str>) -> Result<TemporarySchema> {
    let connection = thread_connection()?;
    let schema = format!("{}{}", label.unwrap_or("t"), NEXT.fetch_add(1, Ordering::Relaxed));
    connection.script(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema};"))?;
    Ok(TemporarySchema { connection, schema })
}
