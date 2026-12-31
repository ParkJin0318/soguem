use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Result, bail, err, text};
use server_data::sys::{copy_file, exists, is_absolute, join, lstat, relative, remove, resolve, tmpdir};
use server_data::{ProcessRunOptions, ProcessRunning, succeeded};
use shared_base::{new_id, t};
use shared_session::{RewindChange, RewindStatus};

const GIT_TIMEOUT: f64 = 60.0;
const REF_ROOT: &str = "refs/soguem/checkpoints";
const IDENTITY: [(&str, &str); 4] =
    [("GIT_AUTHOR_NAME", "soguem"), ("GIT_AUTHOR_EMAIL", "soguem@localhost"), ("GIT_COMMITTER_NAME", "soguem"), ("GIT_COMMITTER_EMAIL", "soguem@localhost")];
const RESTORE_CHUNK: usize = 100;

#[derive(Clone)]
struct Checkpoint {
    root: String,
    commit: String,
    tree: String,
}

struct SessionPoints {
    points: RefCell<IndexMap<String, Checkpoint>>,
    seq: Cell<u64>,
    chain: RefCell<Deferred<()>>,
    roots: RefCell<IndexSet<String>>,
    inherited: RefCell<IndexSet<String>>,
}

impl SessionPoints {
    fn new() -> Self {
        Self {
            points: RefCell::default(),
            seq: Cell::new(0),
            chain: RefCell::new(Deferred::resolved(())),
            roots: RefCell::default(),
            inherited: RefCell::default(),
        }
    }

    async fn settled(&self) {
        let chain = self.chain.borrow().clone();
        chain.wait().await;
    }
}

pub struct SessionCheckpoints {
    runner: Rc<dyn ProcessRunning>,
    sessions: RefCell<IndexMap<String, Rc<SessionPoints>>>,
}

impl SessionCheckpoints {
    pub fn new(runner: Rc<dyn ProcessRunning>) -> Rc<Self> {
        Rc::new(Self { runner, sessions: RefCell::default() })
    }

    fn entry(&self, session_id: &str) -> Rc<SessionPoints> {
        self.sessions.borrow_mut().entry(session_id.to_owned()).or_insert_with(|| Rc::new(SessionPoints::new())).clone()
    }

    fn known(&self, session_id: &str) -> Option<Rc<SessionPoints>> {
        self.sessions.borrow().get(session_id).cloned()
    }

    fn point(&self, session_id: &str, item_id: &str) -> Option<Checkpoint> {
        self.known(session_id)?.points.borrow().get(item_id).cloned()
    }

    fn queue<T: Clone + 'static>(&self, session_id: &str, work: impl AsyncFnOnce(Rc<SessionPoints>) -> T + 'static) -> LocalFuture<T> {
        let entry = self.entry(session_id);
        let done = Deferred::new();
        let before = entry.chain.replace(done.clone());
        let next = rt::start(async move {
            before.ended().await;
            let _done = rt::finally(move || {
                done.resolve(());
            });
            work(entry).await
        });
        rt::boxed(next.wait())
    }

    pub fn capture(self: &Rc<Self>, session_id: &str, cwd: &str, item_id: &str) -> LocalFuture<()> {
        let (own, session, cwd, item) = (self.clone(), session_id.to_owned(), cwd.to_owned(), item_id.to_owned());
        self.queue(session_id, async move |entry| {
            own.capture_point(&entry, &session, &cwd, item).await;
        })
    }

    async fn capture_point(&self, entry: &SessionPoints, session_id: &str, cwd: &str, item_id: String) -> Option<()> {
        let root = self.root(cwd).await?;
        let tree = self.snapshot(&root).await?;
        let same = entry.points.borrow().values().rev().find(|point| point.root == root && point.tree == tree).map(|point| point.commit.clone());
        let commit = match same {
            Some(commit) => commit,
            None => self.commit(&root, &tree, &format!("{REF_ROOT}/{session_id}/{}", entry.seq.get())).await?,
        };
        entry.seq.set(entry.seq.get() + 1);
        entry.roots.borrow_mut().insert(root.clone());
        entry.points.borrow_mut().insert(item_id, Checkpoint { root, commit, tree });
        Some(())
    }

    pub async fn has(&self, session_id: &str, item_id: &str) -> bool {
        let Some(entry) = self.known(session_id) else { return false };
        entry.settled().await;
        entry.points.borrow().contains_key(item_id)
    }

    pub async fn point_ids(&self, session_id: &str) -> IndexSet<String> {
        let Some(entry) = self.known(session_id) else { return IndexSet::new() };
        entry.settled().await;
        entry.points.borrow().keys().cloned().collect()
    }

    pub fn preview(self: &Rc<Self>, session_id: &str, item_id: &str) -> LocalFuture<Result<Option<Vec<RewindChange>>>> {
        let (own, session, item) = (self.clone(), session_id.to_owned(), item_id.to_owned());
        self.queue(session_id, async move |_| {
            let Some(point) = own.point(&session, &item) else { return Ok(None) };
            let Some(now) = own.snapshot(&point.root).await else { return Ok(None) };
            own.changes(&point.root, &point.tree, &now).await.map(Some)
        })
    }

    pub fn restore(self: &Rc<Self>, session_id: &str, item_id: &str) -> LocalFuture<Result<Vec<RewindChange>>> {
        let (own, session, item) = (self.clone(), session_id.to_owned(), item_id.to_owned());
        self.queue(session_id, async move |_| own.restore_point(&session, &item).await)
    }

    async fn restore_point(&self, session_id: &str, item_id: &str) -> Result<Vec<RewindChange>> {
        let Some(Checkpoint { root, commit, tree }) = self.point(session_id, item_id) else {
            bail!("{}", t!("There's no code state to restore at this point."));
        };
        let now = self.snapshot(&root).await.ok_or_else(|| err!("{}", t!("Couldn't read the current working folder.")))?;
        self.commit(&root, &now, &format!("{REF_ROOT}/{session_id}/undo")).await;
        let changes = self.changes(&root, &tree, &now).await?;
        let (added, revive): (Vec<&RewindChange>, Vec<&RewindChange>) = changes.iter().partition(|change| change.status == RewindStatus::Added);
        for chunk in revive.chunks(RESTORE_CHUNK) {
            let source = format!("--source={commit}");
            let paths: Vec<String> = chunk.iter().map(|change| format!(":(literal,top){}", change.path)).collect();
            let args: Vec<&str> = ["restore", &source, "--worktree", "--"].into_iter().chain(paths.iter().map(String::as_str)).collect();
            if self.run(&root, &args, &[]).await.is_none() {
                bail!("{}", t!("Couldn't restore the files. Check the working folder."));
            }
        }
        for change in added {
            let target = resolve(&[&root, &change.path]);
            let inside = relative(&root, &target);
            if !inside.is_empty() && !inside.starts_with("..") && !is_absolute(&inside) {
                remove_added(&target)?;
            }
        }
        Ok(changes)
    }

    pub fn inherit(&self, from_id: &str, to_id: &str) {
        if from_id == to_id {
            return;
        }
        let Some(from) = self.sessions.borrow_mut().shift_remove(from_id) else { return };
        let to = self.entry(to_id);
        let owner = from_id.to_owned();
        let done = Deferred::new();
        let before = to.chain.replace(done.clone());
        rt::spawn(async move {
            let _done = rt::finally(move || {
                done.resolve(());
            });
            futures::join!(from.settled(), before.ended());
            for (item_id, point) in from.points.borrow().iter() {
                to.points.borrow_mut().entry(item_id.clone()).or_insert_with(|| point.clone());
            }
            to.roots.borrow_mut().extend(from.roots.borrow().iter().cloned());
            to.inherited.borrow_mut().insert(owner);
            to.inherited.borrow_mut().extend(from.inherited.borrow().iter().cloned());
        });
    }

    pub fn retain(self: &Rc<Self>, ids: &IndexSet<String>) {
        let gone: Vec<String> = self.sessions.borrow().keys().filter(|id| !ids.contains(*id)).cloned().collect();
        gone.iter().for_each(|session_id| self.forget(session_id));
    }

    pub fn forget(self: &Rc<Self>, session_id: &str) {
        let Some(entry) = self.sessions.borrow_mut().shift_remove(session_id) else { return };
        let (own, session) = (self.clone(), session_id.to_owned());
        rt::spawn(async move {
            entry.settled().await;
            let roots = entry.roots.take();
            let owners: Vec<String> = std::iter::once(session).chain(entry.inherited.take()).collect();
            for root in &roots {
                for owner in &owners {
                    let refs = own.run(root, &["for-each-ref", "--format=%(refname)", &format!("{REF_ROOT}/{owner}/")], &[]).await.unwrap_or_default();
                    for name in refs.split('\n').map(text::trim).filter(|name| !name.is_empty()) {
                        own.run(root, &["update-ref", "-d", name], &[]).await;
                    }
                }
            }
        });
    }

    async fn run(&self, cwd: &str, args: &[&str], environment: &[(&str, &str)]) -> Option<String> {
        let args: Vec<&str> = ["-c", "core.quotepath=false"].iter().chain(args).copied().collect();
        let environment: IndexMap<String, String> = environment.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
        let options = ProcessRunOptions {
            current_directory: Some(cwd.to_owned()),
            timeout: Some(GIT_TIMEOUT),
            environment: (!environment.is_empty()).then_some(environment),
            ..Default::default()
        };
        self.runner.run("git", &args, options).await.ok().filter(succeeded).map(|result| result.stdout)
    }

    async fn line(&self, cwd: &str, args: &[&str], environment: &[(&str, &str)]) -> Option<String> {
        let output = self.run(cwd, args, environment).await?;
        Some(text::trim(&output).to_owned()).filter(|line| !line.is_empty())
    }

    async fn root(&self, cwd: &str) -> Option<String> {
        self.line(cwd, &["rev-parse", "--show-toplevel"], &[]).await
    }

    async fn snapshot(&self, root: &str) -> Option<String> {
        let index = resolve(&[root, &self.line(root, &["rev-parse", "--git-path", "index"], &[]).await?]);
        let temporary = join(&[&tmpdir(), &format!("soguem-checkpoint-{}.index", new_id())]);
        let tree = self.write_tree(root, &index, &temporary).await;
        for leftover in [&temporary, &format!("{temporary}.lock")] {
            let _ = remove(leftover);
        }
        tree
    }

    async fn write_tree(&self, root: &str, index: &str, temporary: &str) -> Option<String> {
        if exists(index) {
            copy_file(index, temporary).ok()?;
        }
        let environment = [("GIT_INDEX_FILE", temporary)];
        self.run(root, &["add", "-A", "--", "."], &environment).await?;
        self.line(root, &["write-tree"], &environment).await
    }

    async fn commit(&self, root: &str, tree: &str, name: &str) -> Option<String> {
        let commit = self.line(root, &["commit-tree", tree, "-m", "soguem checkpoint"], &IDENTITY).await?;
        self.run(root, &["update-ref", name, &commit], &[]).await?;
        Some(commit)
    }

    async fn changes(&self, root: &str, from: &str, to: &str) -> Result<Vec<RewindChange>> {
        if from == to {
            return Ok(Vec::new());
        }
        let output = self.run(root, &["diff-tree", "-r", "--no-renames", "--name-status", "-z", from, to], &[]).await;
        let output = output.ok_or_else(|| err!("{}", t!("Couldn't read the changed files.")))?;
        let fields: Vec<&str> = output.split('\0').collect();
        let changed = fields.as_chunks::<2>().0.iter().filter(|[_, path]| !path.is_empty()).map(|[status, path]| RewindChange {
            path: (*path).to_owned(),
            status: match *status {
                "A" => RewindStatus::Added,
                "D" => RewindStatus::Deleted,
                _ => RewindStatus::Modified,
            },
        });
        Ok(changed.collect())
    }
}

fn remove_added(path: &str) -> Result<()> {
    if lstat(path).is_ok_and(|entry| entry.is_dir()) {
        bail!("Path is a directory: rm returned EISDIR (is a directory) {path}");
    }
    remove(path)
}
