use std::cell::{Cell, RefCell};
use std::fs::{File, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, Deferred, LocalFuture, Timer};
use jskit::{Result, bail, err, num, text};
use server_data::sys::{is_absolute, join, lossy, real_path, relative, stat, write_file};
use server_data::{ProcessRunOptions, ProcessRunning, succeeded};
use shared_base::{new_id, t};
use shared_session::{
    ChangedFile, ChangedFileStatus, ChangesScope, ChangesScopeOption, DiffLine, DiffSection, ReviewComment, SessionChangesParser, SessionChangesState,
    SessionFile, SessionFileSaveReply, SessionFileTree, file_tree,
};

const TREE_FILES: usize = 5_000;
const TREE_DEPTH: usize = 4;
const SKIPPED_DIRECTORIES: &[&str] = &[".git", "node_modules", ".gradle", "build", "dist", ".build", "DerivedData", ".next"];
const LISTED_COMMITS: &str = "30";
const COUNTED_BYTES: u64 = 256 * 1024;
const VIEWED_BYTES: u64 = 1024 * 1024;
const MAX_UNTRACKED: usize = 200;
const GIT_TIMEOUT: f64 = 20.0;
const DEBOUNCE_MS: u64 = 500;

#[derive(Clone)]
struct Origin {
    root: String,
    base: String,
}

struct Snapshot {
    stamp: String,
    files: Vec<ChangedFile>,
    sections: IndexMap<String, DiffSection>,
    untracked: IndexSet<String>,
    scope_options: Vec<ChangesScopeOption>,
    uncommitted: i64,
    branch: Option<String>,
}

struct Entry {
    cwd: String,
    origin: Deferred<Option<Origin>>,
    scope: RefCell<ChangesScope>,
    watchers: RefCell<IndexSet<String>>,
    snapshot: RefCell<Option<Snapshot>>,
    comments: RefCell<Vec<ReviewComment>>,
    timer: RefCell<Option<Timer>>,
    running: RefCell<Option<Deferred<()>>>,
    again: Cell<bool>,
}

pub type PublishChanges = Rc<dyn Fn(&str, SessionChangesState)>;

pub struct SessionChangesInit {
    pub runner: Rc<dyn ProcessRunning>,
    pub publish: PublishChanges,
    pub debounce_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveFileOptions {
    pub base_stamp: Option<String>,
    pub force: bool,
}

pub struct SessionChanges {
    runner: Rc<dyn ProcessRunning>,
    publish: PublishChanges,
    debounce_ms: u64,
    entries: RefCell<IndexMap<String, Rc<Entry>>>,
}

impl SessionChanges {
    pub fn new(init: SessionChangesInit) -> Rc<Self> {
        Rc::new(Self { runner: init.runner, publish: init.publish, debounce_ms: init.debounce_ms.unwrap_or(DEBOUNCE_MS), entries: RefCell::default() })
    }

    pub fn track(self: &Rc<Self>, session_id: &str, cwd: &str) {
        if self.entries.borrow().contains_key(session_id) {
            return;
        }
        let (own, at) = (self.clone(), cwd.to_owned());
        let entry = Entry {
            cwd: cwd.to_owned(),
            origin: rt::start(async move { own.origin(&at).await }),
            scope: RefCell::new(ChangesScope::Base),
            watchers: RefCell::default(),
            snapshot: RefCell::default(),
            comments: RefCell::default(),
            timer: RefCell::default(),
            running: RefCell::default(),
            again: Cell::new(false),
        };
        self.entries.borrow_mut().insert(session_id.to_owned(), Rc::new(entry));
    }

    pub fn retain(&self, session_ids: &IndexSet<String>) {
        self.entries.borrow_mut().retain(|session_id, entry| {
            let keep = session_ids.contains(session_id);
            if !keep && let Some(timer) = entry.timer.take() {
                timer.clear();
            }
            keep
        });
    }

    pub fn watch(self: &Rc<Self>, session_id: &str, viewer: &str, on: bool) {
        let Some(entry) = self.entry(session_id) else { return };
        if on {
            entry.watchers.borrow_mut().insert(viewer.to_owned());
            self.start_refresh(session_id);
        } else {
            entry.watchers.borrow_mut().shift_remove(viewer);
        }
    }

    pub fn set_scope(self: &Rc<Self>, session_id: &str, scope: ChangesScope) {
        let Some(entry) = self.entry(session_id) else { return };
        if *entry.scope.borrow() != scope {
            entry.scope.replace(scope);
            self.start_refresh(session_id);
        }
    }

    pub fn touch(self: &Rc<Self>, session_id: &str) {
        let Some(entry) = self.entry(session_id).filter(|entry| !entry.watchers.borrow().is_empty()) else { return };
        let (own, session, waiting) = (self.clone(), session_id.to_owned(), entry.clone());
        let timer = rt::set_timeout(self.debounce_ms, move || {
            waiting.timer.take();
            own.start_refresh(&session);
        });
        if let Some(earlier) = entry.timer.replace(Some(timer)) {
            earlier.clear();
        }
    }

    pub fn state(&self, session_id: &str) -> SessionChangesState {
        let Some(entry) = self.entry(session_id) else { return SessionChangesState::default() };
        let comments = entry.comments.borrow().clone();
        let scope = Some(entry.scope.borrow().clone());
        let snapshot = entry.snapshot.borrow();
        let Some(snapshot) = snapshot.as_ref() else { return SessionChangesState { comments, scope, ..Default::default() } };
        SessionChangesState {
            available: true,
            files: snapshot.files.clone(),
            added: snapshot.files.iter().map(|file| file.added).sum(),
            removed: snapshot.files.iter().map(|file| file.removed).sum(),
            stamp: snapshot.stamp.clone(),
            comments,
            scope,
            scope_options: Some(snapshot.scope_options.clone()),
            uncommitted: Some(snapshot.uncommitted),
            branch: snapshot.branch.clone(),
        }
    }

    pub fn refresh(self: &Rc<Self>, session_id: &str) -> LocalFuture<()> {
        rt::boxed(self.start_refresh(session_id).wait())
    }

    fn start_refresh(self: &Rc<Self>, session_id: &str) -> Deferred<()> {
        let Some(entry) = self.entry(session_id) else { return Deferred::resolved(()) };
        let running = entry.running.borrow().clone();
        if let Some(running) = running {
            entry.again.set(true);
            return running;
        }
        entry.again.set(false);
        let (own, session, reading) = (self.clone(), session_id.to_owned(), entry.clone());
        let started = rt::start(async move {
            let idle = reading.clone();
            let _idle = rt::finally(move || drop(idle.running.take()));
            loop {
                let snapshot = own.read(&reading).await;
                if !own.entry(&session).is_some_and(|current| Rc::ptr_eq(&current, &reading)) {
                    break;
                }
                reading.snapshot.replace(snapshot);
                own.publish(&session);
                if !reading.again.replace(false) {
                    break;
                }
            }
        });
        entry.running.replace(Some(started.clone()));
        started
    }

    pub async fn file_diff(&self, session_id: &str, path: &str) -> Option<Vec<DiffLine>> {
        let entry = self.entry(session_id)?;
        {
            let snapshot = entry.snapshot.borrow();
            let snapshot = snapshot.as_ref()?;
            if let Some(section) = snapshot.sections.get(path) {
                return Some(SessionChangesParser::lines(&section.raw, SessionChangesParser::MAX_LINES));
            }
            if !snapshot.untracked.contains(path) {
                return None;
            }
        }
        let origin = entry.origin.wait().await?;
        let file = read_viewed(join(&[&origin.root, path])).await.filter(|file| !file.is_binary);
        Some(file.map(|file| SessionChangesParser::lines_of_new_file(&file.content, SessionChangesParser::MAX_LINES)).unwrap_or_default())
    }

    pub async fn file(&self, session_id: &str, path: &str) -> Result<SessionFile> {
        let (resolved, home) = self.resolve_in_session(session_id, path).await?;
        let Some(file) = read_viewed(resolved.clone()).await else { bail!("{}", t!("Couldn't read the file.")) };
        Ok(SessionFile {
            path: relative(&home, &resolved),
            content: file.content,
            truncated: file.truncated,
            is_binary: file.is_binary,
            stamp: Some(file_stamp(&stat(&resolved)?)),
        })
    }

    pub async fn save_file(self: &Rc<Self>, session_id: &str, path: &str, content: &str, options: SaveFileOptions) -> Result<SessionFileSaveReply> {
        let (resolved, _) = self.resolve_in_session(session_id, path).await?;
        let before = file_stamp(&stat(&resolved)?);
        if !options.force && options.base_stamp.is_some_and(|base| base != before) {
            return Ok(SessionFileSaveReply::Conflict { conflict: true });
        }
        write_file(&resolved, content)?;
        self.touch(session_id);
        Ok(SessionFileSaveReply::Saved { stamp: file_stamp(&stat(&resolved)?) })
    }

    pub async fn file_tree(&self, session_id: &str) -> Result<SessionFileTree> {
        let entry = self.need_entry(session_id)?;
        if let Some(origin) = entry.origin.wait().await {
            let listed = self.git(&origin.root, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"]).await.unwrap_or_default();
            let unique: IndexSet<&str> = names(&listed).collect();
            let shown: Vec<&str> = unique.iter().take(TREE_FILES).copied().collect();
            return Ok(SessionFileTree { nodes: file_tree(&shown), truncated: unique.len() > TREE_FILES });
        }
        let cwd = entry.cwd.clone();
        let found = rt::blocking(move || {
            let mut found = Vec::new();
            walk(&cwd, "", 1, &mut found);
            found
        })
        .await?;
        Ok(SessionFileTree { nodes: file_tree(&found), truncated: found.len() >= TREE_FILES })
    }

    async fn resolve_in_session(&self, session_id: &str, path: &str) -> Result<(String, String)> {
        let entry = self.need_entry(session_id)?;
        let root = entry.origin.wait().await.map(|origin| origin.root);
        let absolute = if is_absolute(path) { path.to_owned() } else { join(&[root.as_ref().unwrap_or(&entry.cwd), path]) };
        let resolved = real_path(&absolute).map_err(|_| err!("{}", t!("Couldn't find the file.")))?;
        let mut homes = std::iter::once(&entry.cwd).chain(&root).map(|root| real_path(root).unwrap_or_else(|_| root.clone()));
        let home = homes.find(|home| resolved == *home || resolved.starts_with(&format!("{home}/")));
        let home = home.ok_or_else(|| err!("{}", t!("Files outside the session folder aren't opened.")))?;
        Ok((resolved, home))
    }

    pub fn add_comment(&self, session_id: &str, input: ReviewComment) {
        let text = text::trim(&input.text).to_owned();
        let Some(entry) = self.entry(session_id).filter(|_| !text.is_empty()) else { return };
        entry.comments.borrow_mut().push(ReviewComment { id: new_id(), text, ..input });
        self.publish(session_id);
    }

    pub fn edit_comment(&self, session_id: &str, comment_id: &str, text: &str) {
        let Some(entry) = self.entry(session_id) else { return };
        let trimmed = text::trim(text);
        if trimmed.is_empty() {
            entry.comments.borrow_mut().retain(|comment| comment.id != comment_id);
        } else if let Some(comment) = entry.comments.borrow_mut().iter_mut().find(|comment| comment.id == comment_id) {
            comment.text = trimmed.to_owned();
        }
        self.publish(session_id);
    }

    pub fn remove_comment(&self, session_id: &str, comment_id: &str) {
        self.edit_comment(session_id, comment_id, "");
    }

    pub fn take_comments(&self, session_id: &str) -> Vec<ReviewComment> {
        let taken = self.entry(session_id).map(|entry| entry.comments.take()).unwrap_or_default();
        if !taken.is_empty() {
            self.publish(session_id);
        }
        taken
    }

    fn entry(&self, session_id: &str) -> Option<Rc<Entry>> {
        self.entries.borrow().get(session_id).cloned()
    }

    fn need_entry(&self, session_id: &str) -> Result<Rc<Entry>> {
        self.entry(session_id).ok_or_else(|| err!("{}", t!("Couldn't find the session.")))
    }

    fn publish(&self, session_id: &str) {
        (self.publish)(session_id, self.state(session_id));
    }

    async fn git(&self, cwd: &str, args: &[&str]) -> Option<String> {
        let args: Vec<&str> = ["-c", "core.quotepath=false"].iter().chain(args).copied().collect();
        let options = ProcessRunOptions { current_directory: Some(cwd.to_owned()), timeout: Some(GIT_TIMEOUT), ..Default::default() };
        self.runner.run("git", &args, options).await.ok().filter(succeeded).map(|result| result.stdout)
    }

    async fn line(&self, cwd: &str, args: &[&str]) -> Option<String> {
        let output = self.git(cwd, args).await?;
        Some(text::trim(&output).to_owned()).filter(|line| !line.is_empty())
    }

    async fn origin(&self, cwd: &str) -> Option<Origin> {
        let root = self.line(cwd, &["rev-parse", "--show-toplevel"]).await;
        let base = self.line(cwd, &["rev-parse", "HEAD"]).await;
        Some(Origin { root: root?, base: base? })
    }

    async fn base_ref(&self, root: &str) -> Option<String> {
        let head = self.line(root, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]).await;
        for candidate in head.into_iter().chain(["origin/main".to_owned(), "origin/master".to_owned()]) {
            if self.git(root, &["rev-parse", "--verify", "--quiet", &format!("{candidate}^{{commit}}")]).await.is_some() {
                return Some(candidate);
            }
        }
        None
    }

    async fn read(&self, entry: &Entry) -> Option<Snapshot> {
        let Origin { root, base: first } = entry.origin.wait().await?;
        let base_ref = self.base_ref(&root).await;
        let merge_base = match &base_ref {
            Some(base_ref) => self.line(&root, &["merge-base", base_ref, "HEAD"]).await,
            None => None,
        };
        let base = merge_base.unwrap_or(first);
        let scope = entry.scope.borrow().clone();
        let target = match &scope {
            ChangesScope::Base => base.clone(),
            ChangesScope::Uncommitted => "HEAD".to_owned(),
            ChangesScope::Commit(sha) => format!("{sha}^!"),
        };
        let diff = self.git(&root, &["diff", "--no-color", "--no-ext-diff", "-M", &target]).await?;
        let others = match &scope {
            ChangesScope::Commit(_) => String::new(),
            _ => self.git(&root, &["ls-files", "--others", "--exclude-standard", "-z"]).await.unwrap_or_default(),
        };
        let log = self.git(&root, &["log", "--format=%H%x09%s", "-n", LISTED_COMMITS, &format!("{base}..HEAD")]).await.unwrap_or_default();
        let status = self.git(&root, &["status", "--porcelain"]).await.unwrap_or_default();
        let branch = self.line(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).await.filter(|name| name != "HEAD");

        let since = base_ref.map_or_else(|| t!("Everything since the session started"), |base_ref| t!("Everything since {baseRef}", baseRef = base_ref));
        let mut scope_options = vec![
            ChangesScopeOption { value: ChangesScope::Base, label: since },
            ChangesScopeOption { value: ChangesScope::Uncommitted, label: t!("Uncommitted") },
        ];
        scope_options.extend(log.split('\n').filter_map(|line| {
            let mut fields = line.split('\t');
            let (sha, subject) = (fields.next()?, fields.next()?);
            Some(ChangesScopeOption { value: ChangesScope::Commit(sha.to_owned()), label: format!("{} {subject}", text::slice(sha, 0, 7)) })
        }));

        let sections: IndexMap<String, DiffSection> =
            SessionChangesParser::sections(&diff).into_iter().map(|section| (section.file.path.clone(), section)).collect();
        let at = root.clone();
        let untracked = rt::blocking(move || names(&others).take(MAX_UNTRACKED).filter_map(|path| untracked_file(&at, path)).collect::<Vec<_>>());
        let untracked = untracked.await.ok()?;

        let mut hasher = DefaultHasher::new();
        (scope.to_string(), &base, &diff).hash(&mut hasher);
        for (file, mark) in &untracked {
            (&file.path, mark).hash(&mut hasher);
        }
        let files: Vec<ChangedFile> = sections.values().map(|section| section.file.clone()).chain(untracked.iter().map(|(file, _)| file.clone())).collect();
        Some(Snapshot {
            stamp: format!("{:x}", hasher.finish()),
            files: SessionChangesParser::sorted(&files),
            sections,
            untracked: untracked.into_iter().map(|(file, _)| file.path).collect(),
            scope_options,
            uncommitted: status.split('\n').filter(|line| !text::trim(line).is_empty()).count() as i64,
            branch,
        })
    }
}

fn names(listing: &str) -> impl Iterator<Item = &str> {
    listing.split('\0').filter(|name| !name.is_empty())
}

type Mark = (u64, i64, i64);

fn untracked_file(root: &str, path: &str) -> Option<(ChangedFile, Mark)> {
    let absolute = join(&[root, path]);
    let stats = stat(&absolute).ok().filter(Metadata::is_file)?;
    let counted = if stats.len() <= COUNTED_BYTES { read_capped(&absolute, COUNTED_BYTES) } else { None };
    let is_binary = counted.as_ref().is_some_and(|file| file.is_binary);
    let added = match &counted {
        Some(file) if !is_binary => SessionChangesParser::lines_of_new_file(&file.content, usize::MAX).len() as i64,
        _ => 0,
    };
    let file = ChangedFile { path: path.to_owned(), old_path: None, status: ChangedFileStatus::Untracked, added, removed: 0, is_binary };
    Some((file, (stats.len(), stats.mtime(), stats.mtime_nsec())))
}

fn walk(cwd: &str, folder: &str, depth: usize, found: &mut Vec<String>) {
    if depth > TREE_DEPTH || found.len() >= TREE_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(join(&[cwd, folder])) else { return };
    for entry in entries.map_while(Result::ok) {
        if found.len() >= TREE_FILES {
            return;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        let path = if folder.is_empty() { name.clone() } else { format!("{folder}/{name}") };
        if kind.is_file() {
            found.push(path);
        } else if kind.is_dir() && !SKIPPED_DIRECTORIES.contains(&name.as_str()) {
            walk(cwd, &path, depth + 1, found);
        }
    }
}

fn file_stamp(stats: &Metadata) -> String {
    let modified = stats.mtime() as f64 * 1000.0 + stats.mtime_nsec() as f64 / 1_000_000.0;
    format!("{}:{}", stats.len(), num::to_string(num::round(modified)))
}

struct CappedFile {
    content: String,
    truncated: bool,
    is_binary: bool,
}

async fn read_viewed(path: String) -> Option<CappedFile> {
    rt::blocking(move || read_capped(&path, VIEWED_BYTES)).await.ok().flatten()
}

fn read_capped(path: &str, limit: u64) -> Option<CappedFile> {
    let file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut bytes = Vec::with_capacity(size.min(limit) as usize);
    file.take(size.min(limit)).read_to_end(&mut bytes).ok()?;
    let is_binary = bytes.contains(&0);
    Some(CappedFile { content: if is_binary { String::new() } else { lossy(bytes) }, truncated: size > limit, is_binary })
}
