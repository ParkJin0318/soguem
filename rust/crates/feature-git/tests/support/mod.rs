#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::fmt::Display;
use std::fs;
use std::future::Future;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::Once;

use feature_git::{GitOptions, GitRepository, GitRunner, RepositoryInit, install, trash_mover};
use jskit::Result;
use jskit::rt::{self, LocalFuture};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use server_data::{LocalStore, ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::IntegrationSettings;
use shared_protocol::protocol::git::{GIT_INTENTS, GIT_TOPIC, GitDiffArgs, GitDiffSource, GitDiffValue, GitRepositoryValue, GitStateValue};
use tempfile::TempDir;

const ISOLATED: [(&str, &str); 6] = [
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_AUTHOR_NAME", "Tester"),
    ("GIT_AUTHOR_EMAIL", "tester@example.com"),
    ("GIT_COMMITTER_NAME", "Tester"),
    ("GIT_COMMITTER_EMAIL", "tester@example.com"),
];

pub fn isolated() -> [(&'static str, &'static str); 6] {
    ISOLATED
}

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub struct IsolatedRunner(ShellProcessRunner);

impl IsolatedRunner {
    pub fn new() -> Rc<Self> {
        Rc::new(IsolatedRunner(ShellProcessRunner))
    }
}

impl ProcessRunning for IsolatedRunner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let mut environment = options.environment.unwrap_or_default();
        for (name, value) in ISOLATED {
            environment.insert(name.to_owned(), value.to_owned());
        }
        self.0.run(executable, args, ProcessRunOptions { environment: Some(environment), ..options })
    }
}

thread_local! {
    static FOLDERS: RefCell<Vec<TempDir>> = const { RefCell::new(Vec::new()) };
}

struct Cleanup;

impl Drop for Cleanup {
    fn drop(&mut self) {
        FOLDERS.take();
    }
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    let _cleanup = Cleanup;
    rt::run(work)
}

pub fn temp(prefix: &str) -> String {
    let folder = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
    let path = real(folder.path());
    FOLDERS.with_borrow_mut(|folders| folders.push(folder));
    path
}

pub fn real(path: impl AsRef<Path>) -> String {
    fs::canonicalize(path).unwrap().to_str().unwrap().to_owned()
}

pub fn join(root: &str, path: &str) -> String {
    Path::new(root).join(path).to_str().unwrap().to_owned()
}

#[track_caller]
pub fn sh(cwd: &str, args: &[&str]) -> String {
    let output = Command::new("git").args(args).current_dir(cwd).envs(ISOLATED).stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn repo() -> String {
    repo_with(&[("a.txt", "one\ntwo\nthree\n")])
}

pub fn repo_with(files: &[(&str, &str)]) -> String {
    let root = temp("soguem-git-repo-");
    sh(&root, &["init", "-q", "-b", "main"]);
    sh(&root, &["config", "commit.gpgsign", "false"]);
    for (path, content) in files {
        write(&root, path, content);
    }
    sh(&root, &["add", "-A"]);
    sh(&root, &["commit", "-q", "-m", "first"]);
    root
}

pub fn write(root: &str, path: &str, content: impl AsRef<[u8]>) {
    let absolute = Path::new(root).join(path);
    fs::create_dir_all(absolute.parent().unwrap()).unwrap();
    fs::write(absolute, content).unwrap();
}

pub fn read(root: &str, path: &str) -> String {
    fs::read_to_string(Path::new(root).join(path)).unwrap()
}

pub fn exists(path: &str) -> bool {
    Path::new(path).exists()
}

pub struct Opened {
    pub root: String,
    pub repository: Rc<GitRepository>,
    pub home: String,
    pub changes: Rc<Cell<usize>>,
}

impl Opened {
    pub fn value(&self) -> GitRepositoryValue {
        self.repository.value(&self.root, "repo").unwrap()
    }

    pub async fn working(&self, path: &str) -> GitDiffValue {
        self.repository.diff(&working(path)).await.unwrap()
    }

    pub async fn at(&self, sha: &str, path: &str) -> GitDiffValue {
        self.repository.diff(&from_source(GitDiffSource::Commit { sha: sha.to_owned() }, path)).await.unwrap()
    }
}

pub fn from_source(source: GitDiffSource, path: &str) -> GitDiffArgs {
    GitDiffArgs { source, path: path.to_owned(), old_path: None, hide_whitespace: None, force: None }
}

pub fn working(path: &str) -> GitDiffArgs {
    from_source(GitDiffSource::Working, path)
}

pub fn open(root: &str) -> Opened {
    let home = temp("soguem-git-home-");
    let changes = Rc::new(Cell::new(0));
    let counted = changes.clone();
    let repository = GitRepository::new(RepositoryInit {
        root: root.to_owned(),
        git: Rc::new(GitRunner::new(IsolatedRunner::new())),
        move_to_trash: trash_mover(home.clone()),
        now: None,
        home: None,
        worktree_lock: None,
        on_change: Rc::new(move || counted.set(counted.get() + 1)),
    });
    Opened { root: root.to_owned(), repository, home, changes }
}

pub struct Started {
    pub server: Rc<FakeServer>,
    pub host: Rc<AppHost>,
    pub home: String,
}

impl Started {
    pub fn state(&self) -> GitStateValue {
        self.server.last_as(GIT_TOPIC).unwrap()
    }

    pub async fn run(&self, name: &str, args: Value) -> Result<Value> {
        self.server.call(name, Some(args)).await
    }

    pub async fn ask<T: DeserializeOwned>(&self, name: &str, args: Value) -> T {
        serde_json::from_value(self.run(name, args).await.unwrap()).unwrap()
    }

    pub async fn add(&self, path: &str) {
        self.run(GIT_INTENTS.add_repository, serde_json::json!({ "path": path })).await.unwrap();
    }

    pub async fn repository(&self) -> GitRepositoryValue {
        for _ in 0..200 {
            if self.state().repository.is_some() {
                break;
            }
            rt::sleep(10).await;
        }
        self.state().repository.unwrap()
    }
}

pub async fn start(runner: Rc<dyn ProcessRunning>, extra: Vec<Rc<dyn AppModule>>) -> Started {
    let server = FakeServer::new();
    let home = temp("soguem-git-home-");
    let init = AppHostInit {
        default_settings: Rc::new(|| IntegrationSettings { modules: vec!["git".to_owned()], ..IntegrationSettings::default() }),
        home: Some(home.clone()),
        ..AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()))
    };
    let host = AppHost::new(init).unwrap();
    for module in extra {
        host.r#use(module).unwrap();
    }
    let options = GitOptions { runner: Some(runner), home: Some(home.clone()), poll_ms: Some(60_000), auto_fetch_ms: Some(0), ..GitOptions::default() };
    host.r#use(install(&host, options).unwrap()).unwrap();
    host.bootstrap().wait().await;
    Started { server, host, home }
}

fn mismatch(path: &str, actual: Option<&Value>, expected: &Value) -> Option<String> {
    match (actual, expected) {
        (None, _) => Some(format!("{path}: 없다, 바란 것 {expected}")),
        (Some(Value::Object(actual)), Value::Object(expected)) => {
            expected.iter().find_map(|(key, value)| mismatch(&format!("{path}.{key}"), actual.get(key), value))
        }
        (Some(Value::Array(actual)), Value::Array(expected)) => {
            if actual.len() != expected.len() {
                return Some(format!("{path}: 길이 {} != {}", actual.len(), expected.len()));
            }
            expected.iter().enumerate().find_map(|(at, value)| mismatch(&format!("{path}[{at}]"), actual.get(at), value))
        }
        (Some(actual), expected) => (actual != expected).then(|| format!("{path}: {actual} != {expected}")),
    }
}

#[track_caller]
pub fn matches(actual: &impl Serialize, expected: Value) {
    let actual = serde_json::to_value(actual).unwrap();
    if let Some(found) = mismatch("$", Some(&actual), &expected) {
        panic!("{found}\n{actual}");
    }
}

#[track_caller]
pub fn equals(actual: &impl Serialize, expected: Value) {
    assert_eq!(serde_json::to_value(actual).unwrap(), expected);
}

#[track_caller]
pub fn contains(actual: &str, part: &str) {
    assert!(actual.contains(part), "{actual:?} 에 {part:?} 가 없다");
}

#[track_caller]
pub fn rejects<T>(result: Result<T>, part: &str) {
    match result {
        Ok(_) => panic!("거절해야 한다: {part}"),
        Err(error) => contains(&error.to_string(), part),
    }
}

#[track_caller]
pub fn same(actual: &impl Serialize, expected: &Value, context: &dyn Display) {
    let actual = serde_json::to_value(actual).unwrap();
    assert!(actual == *expected, "러스트 {actual}\n원본   {expected}\n---\n{context}");
}

pub fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

pub fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

pub fn lines(output: &str) -> Vec<String> {
    output.trim().split('\n').map(str::to_owned).collect()
}

pub fn sorted(mut items: Vec<String>) -> Vec<String> {
    items.sort();
    items
}
