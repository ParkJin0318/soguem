use std::cell::{Cell, RefCell};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::MetadataExt;
use std::process::{ChildStdin, Command, Output, Stdio};
use std::rc::Rc;
use std::thread::sleep;
use std::time::Duration;

use jskit::re;
use jskit::regex::RegexExt;
use jskit::time::now_ms;
use jskit::{Error, Result, num};
use sha2::{Digest, Sha256};
use shared_base::t;

use super::connection::{PgConnection, PgConnectionOptions, PgError};
use super::distribution::{POSTGRES_MAJOR, PostgresDistribution};
use crate::pg_params;
use crate::process_alive::process_alive;
use crate::sys::{SystemError, dirname, join, mkdir_all, mkdir_all_with_mode, read_text, remove, remove_file, rename, stat, system_error};

pub const DATABASE_USER: &str = "soguem";
pub const DATABASE_NAME: &str = "soguem";
pub const DATABASE_PORT: i64 = 5432;
pub const CLUSTER_DIRECTORY: &str = "database";
pub const EXTENSIONS: [&str; 2] = ["vector", "pg_textsearch"];
pub const DERIVED_SCHEMAS: [&str; 2] = ["knowledge", "wiki"];

const SOCKET_PATH_LIMIT: usize = 100;
const START_TIMEOUT_MS: i64 = 60_000;
const STOP_TIMEOUT_MS: i64 = 30_000;
const POLL_MS: u64 = 25;

#[derive(Clone, Debug, PartialEq)]
pub struct ClusterOptions {
    pub distribution: PostgresDistribution,
    pub data_directory: String,
    pub log_path: Option<String>,
    pub durable: Option<bool>,
    pub follow_parent: Option<bool>,
    pub start_timeout_ms: Option<i64>,
}

impl ClusterOptions {
    pub fn new(distribution: PostgresDistribution, data_directory: impl Into<String>) -> Self {
        ClusterOptions { distribution, data_directory: data_directory.into(), log_path: None, durable: None, follow_parent: None, start_timeout_ms: None }
    }
}

jskit::string_enum! {
    pub enum StopMode { Fast = "fast", Immediate = "immediate" }
}

pub fn cluster_directory(home: &str) -> String {
    join(&[home, CLUSTER_DIRECTORY])
}

pub fn socket_directory_for(data_directory: &str) -> String {
    if join(&[data_directory, &format!(".s.PGSQL.{DATABASE_PORT}.lock")]).len() <= SOCKET_PATH_LIMIT {
        return data_directory.to_string();
    }
    let hash: String = Sha256::digest(data_directory.as_bytes()).iter().take(6).map(|byte| format!("{byte:02x}")).collect();
    format!("/tmp/soguem-pg-{hash}")
}

fn ps(field: &str, pid: i64) -> String {
    Command::new("ps")
        .args(["-o", field, "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .unwrap_or_default()
}

fn exited(pid: i64) -> bool {
    let stat = ps("stat=", pid);
    stat.is_empty() || stat.starts_with('Z')
}

fn command_of(pid: i64) -> String {
    ps("command=", pid)
}

fn signal(pid: i64, signal: libc::c_int) -> Result<()> {
    if unsafe { libc::kill(pid as libc::pid_t, signal) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    let SystemError { code, .. } = system_error(&error, "kill", "");
    let text = error.to_string();
    let text = text.split(" (os error").next().unwrap_or_default();
    Err(SystemError { message: format!("kill() failed: {code}: {text}"), code }.into())
}

fn run(command: &mut Command) -> Result<Output> {
    command.output().map_err(|error| not_started(command, &error))
}

fn not_started(command: &Command, error: &std::io::Error) -> Error {
    system_error(error, "posix_spawn", &format!("'{}'", command.get_program().to_string_lossy())).into()
}

pub fn postmaster_pid(data_directory: &str) -> Option<i64> {
    let text = fs::read(join(&[data_directory, "postmaster.pid"])).ok()?;
    let text = String::from_utf8_lossy(&text);
    let pid = num::parse(text.split('\n').next().unwrap_or_default());
    (pid.fract() == 0.0 && pid > 0.0 && pid <= f64::from(libc::pid_t::MAX)).then_some(pid as i64)
}

fn tail(path: Option<&str>) -> String {
    const LINES: usize = 12;
    let Some(bytes) = path.and_then(|path| fs::read(path).ok()) else { return String::new() };
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.trim_end().split('\n').collect();
    lines[lines.len().saturating_sub(LINES)..].join("\n")
}

fn pg_error(message: String) -> Error {
    PgError::new(message).into()
}

pub struct PostgresCluster {
    pub options: ClusterOptions,
    pub socket_directory: String,
    pid: Cell<Option<i64>>,
    parent_pipe: RefCell<Option<ChildStdin>>,
    adopted: Cell<bool>,
}

impl PostgresCluster {
    pub fn start(options: ClusterOptions) -> Result<PostgresCluster> {
        let cluster = PostgresCluster {
            socket_directory: socket_directory_for(&options.data_directory),
            options,
            pid: Cell::new(None),
            parent_pipe: RefCell::new(None),
            adopted: Cell::new(false),
        };
        cluster.initialize()?;
        cluster.launch()?;
        cluster.prepare()?;
        Ok(cluster)
    }

    pub fn data_directory(&self) -> &str {
        &self.options.data_directory
    }

    pub fn distribution(&self) -> &PostgresDistribution {
        &self.options.distribution
    }

    pub fn adopted(&self) -> bool {
        self.adopted.get()
    }

    pub fn pid(&self) -> Option<i64> {
        self.pid.get()
    }

    pub fn connection_options(&self, database: Option<&str>, application_name: Option<&str>) -> PgConnectionOptions {
        PgConnectionOptions {
            libpq: self.distribution().libpq.clone(),
            socket_directory: self.socket_directory.clone(),
            port: DATABASE_PORT,
            database: database.unwrap_or(DATABASE_NAME).to_string(),
            user: DATABASE_USER.to_string(),
            application_name: application_name.map(str::to_string),
        }
    }

    pub fn connect(&self, database: Option<&str>, application_name: Option<&str>) -> Result<Rc<PgConnection>> {
        PgConnection::open(self.connection_options(database, application_name))
    }

    fn unsafe_fast(&self) -> bool {
        self.options.durable == Some(false)
    }

    fn tool(&self, name: &str) -> Command {
        let mut command = Command::new(self.distribution().bin(name));
        command.env_clear().env("PATH", "/usr/bin:/bin").env("LANG", "C").stdin(Stdio::null());
        command
    }

    fn initialize(&self) -> Result<()> {
        let data = self.data_directory();
        let version_file = join(&[data, "PG_VERSION"]);
        if fs::exists(&version_file).unwrap_or(false) {
            let major = read_text(&version_file)?.trim().to_string();
            if major != POSTGRES_MAJOR {
                return Err(pg_error(t!(
                    "The data folder ({data}) is PostgreSQL {major}. This server runs {POSTGRES_MAJOR}, so it won't open it. Move the data with a dump and restore.",
                    data = data,
                    major = major,
                    POSTGRES_MAJOR = POSTGRES_MAJOR
                )));
            }
            return Ok(());
        }
        mkdir_all(&dirname(data))?;
        let staging = format!("{data}.init-{}", std::process::id());
        remove(&staging)?;
        let mut command = self.tool("initdb");
        command.args(["-D", &staging, "-U", DATABASE_USER, "-A", "trust", "-E", "UTF8"]);
        command.args(["--locale=C", "--locale-provider=builtin", "--builtin-locale=C.UTF-8", "--no-instructions"]);
        if self.unsafe_fast() {
            command.arg("--no-sync");
        }
        let result = run(&mut command)?;
        if !result.status.success() {
            remove(&staging)?;
            let text = String::from_utf8_lossy(&result.stderr).trim().to_string();
            let lines: Vec<&str> = text.split('\n').collect();
            let reason = lines[lines.len().saturating_sub(3)..].join(" ");
            return Err(pg_error(t!("initdb failed: {reason}", reason = reason)));
        }
        rename(&staging, data)
    }

    fn launch(&self) -> Result<()> {
        let data = self.data_directory();
        if self.socket_directory != data {
            ensure_private_directory(&self.socket_directory)?;
        }
        if let Some(existing) = postmaster_pid(data).filter(|pid| process_alive(*pid)) {
            let command = command_of(existing);
            let ours = command.starts_with(&format!("{} ", self.distribution().bin("postgres")));
            if command.contains(data) && ours && self.adopt(existing) {
                return Ok(());
            }
            if command.contains(data) && re!(r"/postgres\s").test(&format!("{command} ")) {
                signal(existing, libc::SIGINT)?;
                if !wait_until(|| exited(existing), STOP_TIMEOUT_MS) {
                    return Err(pg_error(t!("The previous postgres (pid {existing}) won't shut down", existing = existing)));
                }
            } else if !command.contains(data) {
                remove_file(&join(&[data, "postmaster.pid"]))?;
            }
        }
        let mut settings: Vec<(&str, String)> = vec![
            ("listen_addresses", String::new()),
            ("port", DATABASE_PORT.to_string()),
            ("unix_socket_directories", format!("\"{}\"", self.socket_directory)),
            ("unix_socket_permissions", "0700".into()),
            ("shared_preload_libraries", "pg_textsearch".into()),
            ("max_connections", "40".into()),
            ("timezone", "UTC".into()),
            ("log_timezone", "UTC".into()),
            ("jit", "off".into()),
            ("log_destination", "stderr".into()),
            ("logging_collector", "off".into()),
            ("log_line_prefix", "%m [%p] ".into()),
            ("wal_level", "minimal".into()),
            ("max_wal_senders", "0".into()),
        ];
        if self.unsafe_fast() {
            settings.extend([("fsync", "off".into()), ("synchronous_commit", "off".into()), ("full_page_writes", "off".into())]);
        }
        let log = |path: Option<&str>| -> Result<Stdio> {
            let Some(path) = path else { return Ok(Stdio::null()) };
            mkdir_all(&dirname(path))?;
            let opened = OpenOptions::new().append(true).create(true).open(path);
            Ok(opened.map_err(|error| system_error(&error, "open", &format!("'{path}'")))?.into())
        };
        let log_path = self.options.log_path.as_deref();
        let follow = self.options.follow_parent == Some(true);
        let mut command = if follow {
            let mut shell = Command::new("/bin/sh");
            shell.args(["-c", "\"$@\" & pg=$!; cat > /dev/null; kill -QUIT \"$pg\" 2>/dev/null", "sh"]).arg(self.distribution().bin("postgres"));
            shell.env_clear().env("PATH", "/usr/bin:/bin").env("LANG", "C").stdin(Stdio::piped());
            shell
        } else {
            self.tool("postgres")
        };
        command.args(["-D", data]);
        for (key, value) in settings {
            command.arg("-c").arg(format!("{key}={value}"));
        }
        command.env("TZ", "UTC").stdout(log(log_path)?).stderr(log(log_path)?);
        let mut child = command.spawn().map_err(|error| not_started(&command, &error))?;
        let pid = i64::from(child.id());
        self.parent_pipe.replace(child.stdin.take());
        std::thread::spawn(move || child.wait());
        self.pid.set(Some(pid));
        let timeout = self.options.start_timeout_ms.unwrap_or(START_TIMEOUT_MS);
        let deadline = now_ms() + timeout;
        let mut tick = 0;
        loop {
            if self.ready() {
                if follow {
                    self.pid.set(Some(postmaster_pid(data).unwrap_or(pid)));
                }
                return Ok(());
            }
            if tick % 8 == 7 && exited(pid) {
                self.pid.set(None);
                return Err(pg_error(t!("postgres couldn't start. {logPath}", logPath = tail(log_path)).trim().to_string()));
            }
            if now_ms() > deadline {
                let seconds = num::round(timeout as f64 / 1000.0);
                let message =
                    t!("postgres wasn't ready within {seconds, plural, one {# second} other {# seconds}}. {log}", seconds = seconds, log = tail(log_path));
                return Err(pg_error(message.trim().to_string()));
            }
            sleep(Duration::from_millis(POLL_MS));
            tick += 1;
        }
    }

    fn adopt(&self, pid: i64) -> bool {
        let deadline = now_ms() + self.options.start_timeout_ms.unwrap_or(START_TIMEOUT_MS);
        while now_ms() < deadline && !exited(pid) {
            if self.ready() {
                self.pid.set(Some(pid));
                self.adopted.set(true);
                return true;
            }
            sleep(Duration::from_millis(POLL_MS * 4));
        }
        false
    }

    fn ready(&self) -> bool {
        self.connect(Some("postgres"), Some("soguem-probe")).map(|connection| connection.close()).is_ok()
    }

    fn prepare(&self) -> Result<()> {
        let admin = self.connect(Some("postgres"), Some("soguem-setup"))?;
        if admin.get("SELECT 1 AS present FROM pg_database WHERE datname = $1", pg_params![DATABASE_NAME])?.is_none() {
            admin.script(&format!("CREATE DATABASE {DATABASE_NAME}"))?;
        }
        admin.close();
        let db = self.connect(Some(DATABASE_NAME), Some("soguem-setup"))?;
        db.script(
            "
        CREATE EXTENSION IF NOT EXISTS vector;
        CREATE EXTENSION IF NOT EXISTS pg_textsearch;
        ALTER EXTENSION vector UPDATE;
        ALTER EXTENSION pg_textsearch UPDATE;
      ",
        )
    }

    pub fn stop(&self, mode: StopMode) {
        if let Some(pid) = self.pid.get() {
            let _ = signal(pid, if mode == StopMode::Fast { libc::SIGINT } else { libc::SIGQUIT });
        }
    }

    pub fn stop_and_wait(&self, timeout_ms: Option<i64>) -> bool {
        let Some(pid) = self.pid.get() else { return true };
        self.stop(StopMode::Fast);
        let done = wait_until(|| exited(pid), timeout_ms.unwrap_or(STOP_TIMEOUT_MS));
        if done {
            self.pid.set(None);
        }
        done
    }

    fn client_tool(&self, name: &str) -> Command {
        let mut command = self.tool(name);
        command.args(["-h", &self.socket_directory, "-p", &DATABASE_PORT.to_string(), "-U", DATABASE_USER]);
        command
    }

    pub fn dump_to(&self, target: &str) -> Result<()> {
        mkdir_all(&dirname(target))?;
        let mut command = self.client_tool("pg_dump");
        command.args(["-Fc", "-f", target]);
        for schema in DERIVED_SCHEMAS {
            command.args(["--exclude-schema", schema]);
        }
        for name in EXTENSIONS {
            command.args(["--exclude-extension", name]);
        }
        let result = run(command.arg(DATABASE_NAME))?;
        if !result.status.success() {
            return Err(pg_error(t!("pg_dump failed: {stderr}", stderr = String::from_utf8_lossy(&result.stderr).trim())));
        }
        Ok(())
    }

    pub fn restore_from(&self, source: &str) -> Result<()> {
        let result = run(self.client_tool("pg_restore").args(["--clean", "--if-exists", "--no-owner", "-d", DATABASE_NAME, source]))?;
        if !result.status.success() {
            return Err(pg_error(t!("pg_restore failed: {stderr}", stderr = String::from_utf8_lossy(&result.stderr).trim())));
        }
        Ok(())
    }

    pub fn database_bytes(&self) -> Option<i64> {
        let db = self.connect(Some(DATABASE_NAME), Some("soguem-status")).ok()?;
        let row = db.get("SELECT pg_database_size(current_database())::text AS size", &[]).ok()?;
        Some(row.map_or(0, |row| row.int("size")))
    }
}

fn ensure_private_directory(path: &str) -> Result<()> {
    mkdir_all_with_mode(path, 0o700)?;
    let stat = stat(path)?;
    if stat.uid() != unsafe { libc::getuid() } || stat.mode() & 0o077 != 0 {
        return Err(pg_error(t!("The socket folder ({path}) isn't private to this user. Delete it and start again", path = path)));
    }
    Ok(())
}

fn wait_until(done: impl Fn() -> bool, timeout_ms: i64) -> bool {
    let deadline = now_ms() + timeout_ms;
    while now_ms() < deadline {
        if done() {
            return true;
        }
        sleep(Duration::from_millis(POLL_MS * 2));
    }
    done()
}

pub fn has_cluster(data_directory: &str) -> bool {
    fs::metadata(join(&[data_directory, "PG_VERSION"])).is_ok_and(|stat| stat.is_file())
}
