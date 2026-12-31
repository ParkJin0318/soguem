use std::cell::RefCell;
use std::process::Stdio;
use std::rc::Rc;
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use jskit::child::heed_signals;
use jskit::rt::{self, LocalFuture};
use jskit::{Result, text, time};
use server_data::sys;
use shared_base::{character_count, last_path_component, split_omitting_empty};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut haystack = haystack.chars();
    needle.chars().all(|wanted| haystack.any(|character| character == wanted))
}

pub struct FileMention;

impl FileMention {
    const LIMIT: usize = 8;

    pub fn rank(query: &str, paths: &[String], limit: Option<usize>) -> Vec<String> {
        let limit = limit.unwrap_or(Self::LIMIT);
        let query = query.to_lowercase();
        if query.is_empty() {
            return paths.iter().take(limit).cloned().collect();
        }
        let score = |path: &str| {
            let lowered = path.to_lowercase();
            let name = last_path_component(lowered.strip_suffix('/').unwrap_or(&lowered));
            if name.starts_with(&query) {
                Some(0)
            } else if name.contains(&query) {
                Some(1)
            } else if lowered.contains(&query) {
                Some(2)
            } else {
                is_subsequence(&query, &lowered).then_some(3)
            }
        };
        let mut scored: Vec<(i32, usize, &String)> = paths.iter().filter_map(|path| score(path).map(|score| (score, character_count(path), path))).collect();
        scored.sort_by_key(|(score, length, _)| (*score, *length));
        scored.into_iter().take(limit).map(|(_, _, path)| path.clone()).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileListOptions {
    pub cwd: String,
    pub timeout_seconds: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileListResult {
    pub succeeded: bool,
    pub stdout: String,
}

pub trait FileListRunner {
    fn run(&self, executable: &str, args: &[&str], options: FileListOptions) -> LocalFuture<Result<FileListResult>>;
}

struct SpawnFileListRunner;

impl FileListRunner for SpawnFileListRunner {
    fn run(&self, executable: &str, args: &[&str], options: FileListOptions) -> LocalFuture<Result<FileListResult>> {
        let mut command = Command::new(executable);
        command.args(args).current_dir(&options.cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        rt::boxed(async move {
            let mut child = heed_signals(&mut command).spawn()?;
            let pid = child.id();
            let mut output = child.stdout.take();
            let mut work = Box::pin(async move {
                let mut bytes = Vec::new();
                if let Some(output) = &mut output {
                    output.read_to_end(&mut bytes).await?;
                }
                let status = child.wait().await?;
                Ok(FileListResult { succeeded: status.success(), stdout: sys::lossy(bytes) })
            });
            match tokio::time::timeout(Duration::from_secs_f64(options.timeout_seconds), &mut work).await {
                Ok(result) => result,
                Err(_) => {
                    if let Some(pid) = pid {
                        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
                    }
                    work.await
                }
            }
        })
    }
}

const SKIPPED_DIRECTORIES: &[&str] = &[".git", "node_modules", ".build", "build", "dist", ".next", ".venv", "venv", "__pycache__", "Pods", "DerivedData"];
const CACHE_MS: i64 = 30_000;
const GIT_TIMEOUT_SECONDS: f64 = 10.0;

struct Listed {
    files: Rc<Vec<String>>,
    at: i64,
}

pub struct FileMentionIndex {
    runner: Rc<dyn FileListRunner>,
    now: Rc<dyn Fn() -> i64>,
    cache: RefCell<IndexMap<String, Listed>>,
}

impl Default for FileMentionIndex {
    fn default() -> Self {
        Self::new(None, None)
    }
}

impl FileMentionIndex {
    pub const MAX_FILES: usize = 20_000;
    pub const MAX_DEPTH: usize = 8;

    pub fn new(runner: Option<Rc<dyn FileListRunner>>, now: Option<Rc<dyn Fn() -> i64>>) -> Self {
        FileMentionIndex {
            runner: runner.unwrap_or_else(|| Rc::new(SpawnFileListRunner)),
            now: now.unwrap_or_else(|| Rc::new(time::now_ms)),
            cache: RefCell::default(),
        }
    }

    pub async fn files(&self, cwd: &str) -> Rc<Vec<String>> {
        let now = (self.now)();
        if let Some(cached) = self.cache.borrow().get(cwd).filter(|cached| now - cached.at < CACHE_MS) {
            return cached.files.clone();
        }
        let args = ["-C", cwd, "ls-files", "--cached", "--others", "--exclude-standard"];
        let options = FileListOptions { cwd: cwd.to_owned(), timeout_seconds: GIT_TIMEOUT_SECONDS };
        let files = match self.runner.run("git", &args, options).await {
            Ok(FileListResult { succeeded: true, stdout }) => {
                split_omitting_empty(&stdout, "\n").into_iter().take(Self::MAX_FILES).map(|file| file.to_string()).collect()
            }
            _ => {
                let root = cwd.to_owned();
                rt::blocking(move || walk_files(&root, Self::MAX_FILES, Self::MAX_DEPTH)).await.expect("walk files")
            }
        };
        let files = Rc::new(with_directories(files));
        self.cache.borrow_mut().insert(cwd.to_owned(), Listed { files: files.clone(), at: (self.now)() });
        files
    }
}

fn with_directories(files: Vec<String>) -> Vec<String> {
    let mut directories = IndexSet::new();
    for file in &files {
        let mut slash = file.rfind('/');
        while let Some(at) = slash.filter(|at| *at > 0) {
            if !directories.insert(&file[..=at]) {
                break;
            }
            slash = file[..at].rfind('/');
        }
    }
    directories.sort_by(|left, right| text::compare(left, right));
    let mut listed: Vec<String> = directories.into_iter().map(str::to_owned).collect();
    listed.extend(files);
    listed
}

fn walk_files(root: &str, limit: usize, max_depth: usize) -> Vec<String> {
    let mut files = Vec::new();
    let mut level = vec![String::new()];
    for _ in 0..=max_depth {
        let mut next = Vec::new();
        for relative in &level {
            let Ok(mut names) = sys::read_dir(&sys::join(&[root, relative])) else { continue };
            names.sort_by(|left, right| text::compare(left, right));
            names.retain(|name| !name.starts_with('.') && !SKIPPED_DIRECTORIES.contains(&name.as_str()));
            for name in names {
                let path = if relative.is_empty() { name } else { format!("{relative}/{name}") };
                match sys::stat(&sys::join(&[root, &path])) {
                    Ok(entry) if entry.is_dir() => next.push(path),
                    Ok(_) => files.push(path),
                    Err(_) => continue,
                }
                if files.len() >= limit {
                    return files;
                }
            }
        }
        level = next;
    }
    files
}
