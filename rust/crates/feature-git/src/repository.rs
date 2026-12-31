use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Error, Result, intl, text};
use server_data::{ProcessResult, sys};
use server_engine::exclude_worktree_folder;
use shared_base::{error_message, t, tc, to_iso};
use shared_protocol::{
    GitActionReply, GitAddWorktreeArgs, GitBranchWorktree, GitBranchesValue, GitBusyAction, GitChangedFile, GitChangesChoice, GitCheckoutArgs,
    GitCherryPickArgs, GitCleanupBranchesArgs, GitCleanupValue, GitCommitArgs, GitCommitDetailValue, GitCommitMessage, GitCommitRangeValue, GitConflictKind,
    GitConflictSide, GitCreateBranchArgs, GitDiffArgs, GitDiffSource, GitDiffValue, GitFileStatus, GitHistoryValue, GitIdentity, GitInclusion,
    GitLastCommitValue, GitPullAllStatus, GitRemoteAction, GitRemoteActionKind, GitReorderArgs, GitRepositoryValue, GitSquashArgs, GitStashValue,
    GitWorktreeHome, GitWorktreeItem, GitWorktreePreview,
};

use crate::branches::{BranchListInput, REF_FORMAT_ARGS, RefRecord, branch_groups, parse_refs, recent_branch_names, split_remote_branch};
use crate::cleanup::{CleanupInput, CleanupPlan, read_all_stashes, read_cleanup, worktree_description};
use crate::diff::{ParsedDiff, format_discard_patch, format_patch, selectable_lines};
use crate::file_diff::{DiffBase, WorkingDiffOptions, stored_file_diff, working_diff, working_file_diff};
use crate::git_runner::{GitAt, GitError, GitRunOptions, GitRunner, acting, git_error, git_failure, with_temp_file};
use crate::history::{co_author_candidates, commit_detail, commit_range, history_order, read_history};
use crate::log::{LogCommit, require_commit, without_co_authors};
use crate::presentation::{ConflictInput, RemoteInput, carry_labels, changes_label, commit_label, conflict_file, conflict_value, identity, remote_action};
use crate::rebase::{TodoCommit, reorder_todo, squash_message, squash_todo, todo_text, unchanged};
use crate::repositories::shortened;
use crate::selection::{FileSelection, SelectableDiff, combined, inclusion, selection_key, with_lines};
use crate::snapshot::{Operation, Snapshot, StashEntry, push_remote, read_operation, read_snapshot, read_stashes};
use crate::status::{StatusEntry, StatusSnapshot, is_new_file, status_label};
use crate::trash::MoveToTrash;
use crate::worktrees::{WorktreeEntry, sanitized_ref_name, valid_folder_name};
use crate::wyhash::hash_text;

pub type WorktreeLock = Rc<dyn Fn(&str) -> Option<String>>;

pub struct RepositoryInit {
    pub root: String,
    pub git: Rc<GitRunner>,
    pub move_to_trash: MoveToTrash,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub home: Option<String>,
    pub worktree_lock: Option<WorktreeLock>,
    pub on_change: Rc<dyn Fn()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncResult {
    pub status: GitPullAllStatus,
    pub label: String,
    pub detail: Option<String>,
}

const PATH_CHUNK: usize = 400;

const CO_AUTHOR_TOKEN: &str = "Co-Authored-By";

const STAGE: [&str; 3] = ["--add", "--remove", "--replace"];

#[derive(Clone, Copy)]
enum Rewrite {
    CherryPick,
    Reorder,
    Squash,
}

impl Rewrite {
    fn off_branch(self) -> String {
        match self {
            Rewrite::CherryPick => t!("Can't cherry-pick while not on a branch."),
            Rewrite::Reorder => t!("Can't reorder commits while not on a branch."),
            Rewrite::Squash => t!("Can't squash commits while not on a branch."),
        }
    }

    fn merge_in_range(self) -> String {
        match self {
            Rewrite::CherryPick => t!(
                "Can't cherry-pick because there's a merge commit in the way. Everything from the selected commit to HEAD gets rebuilt, and that range can't contain a merge commit."
            ),
            Rewrite::Reorder => t!(
                "Can't reorder commits because there's a merge commit in the way. Everything from the selected commit to HEAD gets rebuilt, and that range can't contain a merge commit."
            ),
            Rewrite::Squash => t!(
                "Can't squash commits because there's a merge commit in the way. Everything from the selected commit to HEAD gets rebuilt, and that range can't contain a merge commit."
            ),
        }
    }

    fn uncommitted(self) -> String {
        match self {
            Rewrite::CherryPick => t!("Can't cherry-pick with uncommitted changes. Commit or stash your changes first."),
            Rewrite::Reorder => t!("Can't reorder commits with uncommitted changes. Commit or stash your changes first."),
            Rewrite::Squash => t!("Can't squash commits with uncommitted changes. Commit or stash your changes first."),
        }
    }
}

struct RewriteRange {
    base: Option<String>,
    commits: Vec<TodoCommit>,
}

impl RewriteRange {
    fn resolve(&self, sha: &str) -> String {
        self.commits.iter().find(|commit| commit.sha.starts_with(sha)).map_or_else(|| sha.to_owned(), |commit| commit.sha.clone())
    }
}

struct RebaseOptions {
    what: Rewrite,
    done: String,
    message: Option<String>,
}

#[derive(Clone)]
struct Busy {
    label: String,
    action: Option<GitBusyAction>,
}

struct Exclusive {
    label: Option<String>,
    refresh: bool,
    action: Option<GitBusyAction>,
}

fn labelled(label: String) -> Exclusive {
    Exclusive { label: Some(label), refresh: true, action: None }
}

const QUIET: Exclusive = Exclusive { label: None, refresh: true, action: None };
const UNREAD: Exclusive = Exclusive { label: None, refresh: false, action: None };

struct WorktreePlan {
    branch: String,
    parent: String,
    path: String,
    local: bool,
    remote: Option<RefRecord>,
    hint: String,
    blocked: Option<String>,
}

pub struct GitRepository {
    pub root: String,
    git: GitAt,
    move_to_trash: MoveToTrash,
    now: Rc<dyn Fn() -> i64>,
    home: String,
    worktree_lock: WorktreeLock,
    on_change: Rc<dyn Fn()>,
    snapshot: RefCell<Option<Rc<Snapshot>>>,
    tags_to_push: RefCell<IndexSet<String>>,
    error: RefCell<Option<String>>,
    notice: RefCell<Option<String>>,
    busy: RefCell<Option<Busy>>,
    selections: RefCell<IndexMap<String, FileSelection>>,
    committed: RefCell<Option<String>>,
    queue: RefCell<Deferred<()>>,
    queued: Cell<usize>,
}

impl GitRepository {
    pub fn new(init: RepositoryInit) -> Rc<Self> {
        Rc::new(GitRepository {
            git: GitAt::new(init.git, init.root.clone()),
            root: init.root,
            move_to_trash: init.move_to_trash,
            now: init.now.unwrap_or_else(|| Rc::new(jskit::time::now_ms)),
            home: init.home.unwrap_or_else(sys::homedir),
            worktree_lock: init.worktree_lock.unwrap_or_else(|| Rc::new(|_| None)),
            on_change: init.on_change,
            snapshot: RefCell::default(),
            tags_to_push: RefCell::default(),
            error: RefCell::default(),
            notice: RefCell::default(),
            busy: RefCell::default(),
            selections: RefCell::default(),
            committed: RefCell::default(),
            queue: RefCell::new(Deferred::resolved(())),
            queued: Cell::new(0),
        })
    }

    pub fn idle(&self) -> bool {
        self.queued.get() == 0
    }

    pub fn fetched_at(&self) -> Option<i64> {
        self.snapshot()?.fetched_at
    }

    pub fn has_remote(&self) -> bool {
        self.snapshot().is_some_and(|snapshot| !snapshot.remotes.is_empty())
    }

    pub fn worktrees(&self) -> Vec<WorktreeEntry> {
        self.snapshot().map(|snapshot| snapshot.worktrees.clone()).unwrap_or_default()
    }

    fn snapshot(&self) -> Option<Rc<Snapshot>> {
        self.snapshot.borrow().clone()
    }

    fn exclusive<T: Clone + 'static>(self: &Rc<Self>, options: Exclusive, work: impl AsyncFnOnce(Rc<Self>) -> Result<T> + 'static) -> LocalFuture<Result<T>> {
        self.queued.set(self.queued.get() + 1);
        let done = Deferred::new();
        let previous = self.queue.replace(done.clone());
        let outcome = Deferred::new();
        let settle = outcome.clone();
        let own = self.clone();
        rt::spawn(async move {
            previous.wait().await;
            let run = async {
                let shown = options.label.is_some();
                if let Some(label) = options.label {
                    own.busy.replace(Some(Busy { label, action: options.action }));
                    (own.on_change)();
                }
                let result = rt::caught(work(own.clone())).await.flatten();
                if shown {
                    own.busy.replace(None);
                }
                if options.refresh {
                    let _ = rt::caught(own.read()).await;
                }
                (own.on_change)();
                result
            };
            settle.resolve(rt::caught(run).await.flatten());
            rt::tick().await;
            own.queued.set(own.queued.get() - 1);
            done.resolve(());
        });
        rt::boxed(async move { outcome.wait().await })
    }

    pub fn refresh(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async |_| Ok(()))
    }

    async fn read(&self) {
        let previous = self.snapshot();
        match read_snapshot(&self.git, previous.as_deref()).await {
            Ok(snapshot) => {
                self.reconcile(&snapshot.status, &snapshot.marks).await;
                self.snapshot.replace(Some(Rc::new(snapshot)));
                self.error.replace(None);
            }
            Err(error) => {
                self.error.replace(Some(error_message(error)));
            }
        }
    }

    async fn reconcile(&self, status: &StatusSnapshot, marks: &IndexMap<String, String>) {
        let entries: IndexMap<&str, &StatusEntry> = status.entries.iter().map(|entry| (entry.path.as_str(), entry)).collect();
        self.selections.borrow_mut().retain(|path, _| entries.contains_key(path.as_str()));
        let selections = self.selections.borrow().clone();
        for (path, selection) in selections {
            let current = marks.get(&path).map_or("-", String::as_str);
            let FileSelection::Partial { version, selectable, included, mark } = selection else { continue };
            if current == mark {
                continue;
            }
            let Some(entry) = entries.get(path.as_str()) else { continue };
            let diff = working_diff(&self.git, entry, false, status.oid.as_deref(), DiffBase::Head).await.ok();
            if diff.is_some_and(|diff| diff.version == version) {
                self.select(&path, FileSelection::Partial { version, selectable, included, mark: current.to_owned() });
                continue;
            }
            self.select(&path, FileSelection::None);
            self.notice.replace(Some(t!("{path} changed, so its selected lines were cleared. Choose them again.", path = path)));
        }
    }

    async fn read_operation(&self) -> Option<Operation> {
        let git_dir = self.snapshot().map(|snapshot| snapshot.git_dir.clone());
        read_operation(&self.git, git_dir.as_deref()).await
    }

    pub fn value(&self, id: &str, name: &str) -> Option<GitRepositoryValue> {
        let error = self.error.borrow().clone();
        let Some(snapshot) = self.snapshot() else {
            return Some(GitRepositoryValue { commit_label: commit_label(None, 0), worktree_home: self.worktree_home(), ..blank_value(id, name, error?) });
        };
        let StatusSnapshot { oid, branch, upstream: _, ahead, behind, entries } = &snapshot.status;
        let operation = &snapshot.operation;
        let unborn = oid.is_none();
        let short = oid.as_deref().map(|oid| text::slice(oid, 0, 7).to_owned());
        let ours = branch.clone().or_else(|| short.clone());
        let theirs = operation.as_ref().and_then(|operation| operation.theirs.as_deref());
        let files: Vec<GitChangedFile> = entries
            .iter()
            .map(|entry| GitChangedFile {
                path: entry.path.clone(),
                old_path: entry.old_path.clone(),
                status: entry.status,
                status_label: status_label(entry.status),
                included: inclusion(&self.selection(&entry.path)),
                conflict: (entry.status == GitFileStatus::Conflicted)
                    .then(|| conflict_file(snapshot.markers.get(&entry.path).copied(), ours.as_deref(), theirs)),
            })
            .collect();
        let selections: Vec<FileSelection> = entries.iter().map(|entry| self.selection(&entry.path)).collect();
        let conflicted: Vec<&StatusEntry> = entries.iter().filter(|entry| entry.status == GitFileStatus::Conflicted).collect();
        let unresolved = conflicted.iter().filter(|entry| snapshot.markers.get(&entry.path) != Some(&0)).count();
        let remote = remote_action(&RemoteInput {
            remote: push_remote(&snapshot),
            branch: branch.clone(),
            unborn,
            tracking: ahead.is_some(),
            ahead: ahead.unwrap_or(0),
            behind: behind.unwrap_or(0),
            tags: Some(self.tags_to_push.borrow().len() as i64),
            fetched_at: snapshot.fetched_at,
            now: (self.now)(),
        });
        let included = files.iter().filter(|file| file.included != GitInclusion::None).count();
        let keys: Vec<String> = entries.iter().zip(&selections).map(|(entry, selection)| selection_key(&entry.path, selection)).collect();
        let busy = self.busy.borrow().clone();
        Some(GitRepositoryValue {
            id: id.to_owned(),
            name: name.to_owned(),
            worktrees: self.worktree_items(&snapshot),
            worktree_home: self.worktree_home(),
            branch: branch.clone(),
            branch_label: match (branch, &short) {
                (Some(branch), _) => branch.clone(),
                (None, None) => "HEAD".to_owned(),
                (None, Some(oid)) => t!("Detached HEAD ({oid})", oid = oid),
            },
            branch_detail: match branch {
                None => t!("Not on a branch"),
                Some(_) if unborn => t!("No commits yet"),
                Some(_) => tc!("git", "Current branch"),
            },
            unborn,
            remote,
            busy_action: busy.as_ref().and_then(|busy| busy.action),
            busy: busy.map(|busy| busy.label),
            include_all: combined(&selections),
            changes_label: changes_label(files.len()),
            commit_label: commit_label(branch.as_deref(), included),
            can_commit: operation.is_none() && included > 0,
            commit_hint: (operation.is_none() && !files.is_empty() && included == 0).then(|| t!("Choose files to commit.")),
            conflict: operation.as_ref().map(|operation| {
                conflict_value(&ConflictInput {
                    kind: operation.kind,
                    ours: ours.clone(),
                    theirs: operation.theirs.clone(),
                    conflicted: conflicted.len(),
                    unresolved,
                })
            }),
            stash: snapshot.stash.as_ref().map(|_| GitStashValue {
                label: t!("Stashed changes ({stashFilesCount, plural, one {# file} other {# files}})", stashFilesCount = snapshot.stash_files.len()),
                files: snapshot.stash_files.clone(),
            }),
            last_commit: snapshot.head.as_ref().map(|head| GitLastCommitValue {
                sha: head.sha.clone(),
                summary: head.summary.clone(),
                at: to_iso(head.authored_at * 1000),
                undoable: !snapshot.head_pushed && head.parents.len() <= 1 && operation.is_none(),
                message: commit_message(head),
                recent: self.committed.borrow().as_ref() == Some(&head.sha),
            }),
            author: snapshot.author.as_ref().map(|author| identity(&author.name, &author.email)),
            stamp: hash_text(&format!("{}\0{}", snapshot.stamp, keys.join(";"))),
            head: oid.clone(),
            notice: self.notice.borrow().clone(),
            error,
            files,
        })
    }

    fn selection(&self, path: &str) -> FileSelection {
        self.selections.borrow().get(path).cloned().unwrap_or(FileSelection::All)
    }

    fn select(&self, path: &str, selection: FileSelection) {
        self.selections.borrow_mut().insert(path.to_owned(), selection);
    }

    fn deselect(&self, path: &str) {
        self.selections.borrow_mut().shift_remove(path);
    }

    fn worktree_items(&self, snapshot: &Snapshot) -> Vec<GitWorktreeItem> {
        let mut items: Vec<GitWorktreeItem> = snapshot
            .worktrees
            .iter()
            .map(|entry| GitWorktreeItem {
                path: entry.path.clone(),
                name: sys::basename(&entry.path),
                location: self.shorten(&entry.path),
                description: worktree_description(entry),
                branch: entry.branch.clone(),
                main: entry.main,
                current: entry.path == self.root,
                missing: entry.prunable,
                locked: if entry.main { Some(t!("The main worktree can't be removed or moved.")) } else { self.locked(entry) },
            })
            .collect();
        items.sort_by(|left, right| right.main.cmp(&left.main).then_with(|| intl::compare(&left.name, &right.name)));
        items
    }

    fn locked(&self, entry: &WorktreeEntry) -> Option<String> {
        if entry.locked {
            Some(t!("This worktree is locked. Unlock it with git worktree unlock in Terminal first."))
        } else {
            (self.worktree_lock)(&entry.path)
        }
    }

    pub fn main_root(&self) -> String {
        self.snapshot()
            .and_then(|snapshot| snapshot.worktrees.iter().find(|entry| entry.main).map(|entry| entry.path.clone()))
            .unwrap_or_else(|| self.root.clone())
    }

    fn worktree_home(&self) -> GitWorktreeHome {
        let path = sys::join(&[&self.main_root(), ".claude", "worktrees"]);
        GitWorktreeHome { location: self.shorten(&path), path }
    }

    fn shorten(&self, path: &str) -> String {
        shortened(path, &self.home)
    }

    fn entry(&self, path: &str) -> Result<StatusEntry> {
        self.snapshot()
            .and_then(|snapshot| snapshot.status.entries.iter().find(|candidate| candidate.path == path).cloned())
            .ok_or_else(|| git_error(t!("This file isn't in the list of changes. Refresh the list.")))
    }

    pub fn include(self: &Rc<Self>, paths: Option<Vec<String>>, include: bool) -> LocalFuture<Result<()>> {
        self.exclusive(UNREAD, async move |own| {
            own.notice.replace(None);
            let listed = || own.snapshot().map(|snapshot| snapshot.status.entries.iter().map(|entry| entry.path.clone()).collect());
            let targets: Vec<String> = paths.or_else(listed).unwrap_or_default();
            for path in targets {
                own.select(&path, if include { FileSelection::All } else { FileSelection::None });
            }
            Ok(())
        })
    }

    pub fn include_lines(self: &Rc<Self>, path: String, version: String, lines: Vec<i64>, include: bool) -> LocalFuture<Result<()>> {
        self.exclusive(UNREAD, async move |own| {
            own.notice.replace(None);
            let entry = own.entry(&path)?;
            let diff = own.working_diff(&entry, DiffBase::Head).await?;
            if diff.version != version {
                return Err(git_error(t!("The file changed in the meantime. Choose again.")));
            }
            let mark = own.snapshot().and_then(|snapshot| snapshot.marks.get(&path).cloned()).unwrap_or_else(|| "-".to_owned());
            let shown = SelectableDiff { version: &version, selectable: selectable_lines(&diff).into(), mark: &mark };
            own.select(&path, with_lines(&own.selection(&path), shown, &lines, include));
            Ok(())
        })
    }

    pub async fn diff(&self, args: &GitDiffArgs) -> Result<GitDiffValue> {
        let snapshot = self.snapshot();
        let snapshot = snapshot.as_deref();
        if args.source != GitDiffSource::Working {
            return stored_file_diff(&self.git, args, &args.source, snapshot.and_then(|snapshot| snapshot.stash.as_ref())).await;
        }
        let entry = self.entry(&args.path)?;
        let hide = args.hide_whitespace == Some(true);
        let selectable = !hide && snapshot.is_none_or(|snapshot| snapshot.operation.is_none());
        let selection = selectable.then(|| self.selection(&entry.path));
        let options = WorkingDiffOptions {
            hide,
            force: args.force == Some(true),
            oid: snapshot.and_then(|snapshot| snapshot.status.oid.as_deref()),
            selection: selection.as_ref(),
        };
        working_file_diff(&self.git, &entry, options).await
    }

    async fn working_diff(&self, entry: &StatusEntry, base: DiffBase) -> Result<ParsedDiff> {
        let oid = self.snapshot().and_then(|snapshot| snapshot.status.oid.clone());
        working_diff(&self.git, entry, false, oid.as_deref(), base).await
    }

    pub fn commit(self: &Rc<Self>, args: GitCommitArgs) -> LocalFuture<Result<()>> {
        let options = Exclusive { action: Some(GitBusyAction::Commit), ..labelled(t!("Committing…")) };
        self.exclusive(options, async move |own| {
            own.notice.replace(None);
            let snapshot = own.settled_snapshot()?;
            let summary = text::trim(&args.summary);
            if summary.is_empty() {
                return Err(git_error(t!("Enter a summary.")));
            }
            let amend = args.amend == Some(true);
            if amend && snapshot.head.is_none() {
                return Err(git_error(t!("There's no commit to amend.")));
            }
            let files: Vec<&StatusEntry> = snapshot.status.entries.iter().filter(|entry| own.selection(&entry.path) != FileSelection::None).collect();
            if files.is_empty() && !amend {
                return Err(git_error(t!("Choose files to commit.")));
            }
            own.unstage_all(&snapshot).await?;
            own.stage_files(&files).await?;
            let message = message_text(summary, &args.description);
            with_temp_file(&message, async |path| {
                own.add_trailers(args.co_authors.as_deref(), &path).await?;
                let mut command = vec!["commit", "-F", &path];
                if amend {
                    command.push("--amend");
                }
                own.git.run(&command, acting(t!("Couldn't commit"))).await
            })
            .await?;
            let head = own.git.run(&["rev-parse", "HEAD"], GitRunOptions::default()).await?;
            own.committed.replace(Some(text::trim(&head).to_owned()));
            for selection in own.selections.borrow_mut().values_mut() {
                if matches!(selection, FileSelection::Partial { .. }) {
                    *selection = FileSelection::None;
                }
            }
            Ok(())
        })
    }

    async fn add_trailers(&self, co_authors: Option<&[GitIdentity]>, path: &str) -> Result<()> {
        let trailers: Vec<String> =
            co_authors.unwrap_or_default().iter().map(|person| format!("{CO_AUTHOR_TOKEN}: {} <{}>", person.name, person.email)).collect();
        if trailers.is_empty() {
            return Ok(());
        }
        let mut command = vec!["interpret-trailers", "--in-place"];
        command.extend(trailers.iter().flat_map(|trailer| ["--trailer", trailer.as_str()]));
        command.push(path);
        self.git.run(&command, acting(t!("Couldn't add co-authors"))).await.map(drop)
    }

    async fn unstage_all(&self, snapshot: &Snapshot) -> Result<()> {
        if snapshot.status.oid.is_none() {
            return self.git.run(&["read-tree", "--empty"], acting(t!("Couldn't clear the index"))).await.map(drop);
        }
        let options = GitRunOptions { ok_codes: Some(&[0, 1]), ..acting(t!("Couldn't reset the index")) };
        self.git.run(&["reset", "-q", "--", "."], options).await.map(drop)
    }

    async fn stage_files(&self, files: &[&StatusEntry]) -> Result<()> {
        let mut normal: Vec<&str> = Vec::new();
        let mut removed: Vec<&str> = Vec::new();
        let mut partial: Vec<&StatusEntry> = Vec::new();
        for file in files {
            if self.selection(&file.path) != FileSelection::All {
                partial.push(file);
                continue;
            }
            normal.push(&file.path);
            match (file.status, &file.old_path) {
                (GitFileStatus::Renamed, Some(old_path)) => removed.push(old_path),
                (GitFileStatus::Deleted, _) => removed.push(&file.path),
                _ => {}
            }
        }
        self.update_index(&normal, &STAGE).await?;
        self.update_index(&removed, &["--remove", "--force-remove"]).await?;
        for file in partial {
            self.apply_to_index(file).await?;
        }
        Ok(())
    }

    async fn update_index(&self, paths: &[&str], flags: &[&str]) -> Result<()> {
        let command = [&["update-index"], flags, &["--"]].concat();
        self.in_chunks(&command, paths, || acting(t!("Couldn't stage files"))).await
    }

    async fn in_chunks(&self, command: &[&str], paths: &[&str], options: impl Fn() -> GitRunOptions) -> Result<()> {
        for chunk in paths.chunks(PATH_CHUNK) {
            self.git.run(&[command, chunk].concat(), options()).await?;
        }
        Ok(())
    }

    async fn apply_to_index(&self, file: &StatusEntry) -> Result<()> {
        let FileSelection::Partial { version, included, .. } = self.selection(&file.path) else { return Ok(()) };
        let mut base = DiffBase::Head;
        if let (GitFileStatus::Renamed, Some(old_path)) = (file.status, &file.old_path) {
            self.git.run(&["add", "--update", "--", old_path], acting(t!("Couldn't stage files"))).await?;
            let output = self.git.run(&["ls-tree", "HEAD", "--", old_path], GitRunOptions::default()).await?;
            let mut tree = output.split('\t').next().unwrap_or_default().split(' ');
            let mode = tree.next().unwrap_or_default();
            let oid = tree.nth(1).unwrap_or_default();
            let cached = format!("{mode},{oid},{}", file.path);
            self.git.run(&["update-index", "--add", "--cacheinfo", &cached], acting(t!("Couldn't stage files"))).await?;
            base = DiffBase::Index;
        }
        let diff = self.working_diff(file, base).await?;
        if diff.version != version {
            self.select(&file.path, FileSelection::None);
            return Err(git_error(t!("{path} changed in the meantime. Choose again.", path = &file.path)));
        }
        let Some(patch) = format_patch(&file.path, is_new_file(file.status), &diff, |id| included.contains(&id)) else { return Ok(()) };
        with_temp_file(&patch, async |path| {
            let command = ["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", &path];
            self.git.run(&command, acting(t!("Couldn't stage the selected lines"))).await
        })
        .await
        .map(drop)
    }

    pub fn undo_commit(self: &Rc<Self>) -> LocalFuture<Result<GitCommitMessage>> {
        self.exclusive(labelled(t!("Undoing commit…")), async |own| {
            let snapshot = own.require_snapshot()?;
            let Some(head) = snapshot.head.as_ref().filter(|_| !snapshot.head_pushed) else {
                return Err(git_error(t!("A commit that's already pushed can't be undone.")));
            };
            if snapshot.operation.is_some() {
                return Err(git_error(t!("Resolve the conflicts first.")));
            }
            let command: &[&str] = if head.parents.is_empty() { &["update-ref", "-d", "HEAD"] } else { &["reset", "--soft", "HEAD^"] };
            own.git.run(command, acting(t!("Couldn't undo the commit"))).await?;
            own.committed.replace(None);
            Ok(commit_message(head))
        })
    }

    pub fn discard(self: &Rc<Self>, paths: Vec<String>) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Discarding changes…")), async move |own| {
            let snapshot = own.require_snapshot()?;
            let entries = paths.iter().map(|path| own.entry(path)).collect::<Result<Vec<_>>>()?;
            let mut reset: Vec<&str> = Vec::new();
            let mut checkout: Vec<&str> = Vec::new();
            let mut uncache: Vec<&str> = Vec::new();
            for entry in &entries {
                if entry.status != GitFileStatus::Deleted && !entry.submodule {
                    let absolute = sys::join(&[&own.root, &entry.path]);
                    if sys::stat(&absolute).is_ok() {
                        (own.move_to_trash)(absolute).await?;
                    }
                }
                match entry.status {
                    GitFileStatus::Untracked => continue,
                    GitFileStatus::Added => {
                        uncache.push(&entry.path);
                        continue;
                    }
                    _ => reset.push(&entry.path),
                }
                let moved = matches!(entry.status, GitFileStatus::Renamed | GitFileStatus::Copied);
                if let Some(old_path) = entry.old_path.as_deref().filter(|_| moved) {
                    reset.push(old_path);
                    checkout.push(old_path);
                    if entry.status == GitFileStatus::Renamed {
                        continue;
                    }
                }
                if entry.status != GitFileStatus::Copied {
                    checkout.push(&entry.path);
                }
            }
            let discarding = || acting(t!("Couldn't discard changes"));
            own.in_chunks(&["rm", "--cached", "-q", "--ignore-unmatch", "--"], &uncache, discarding).await?;
            if snapshot.status.oid.is_some() {
                let resetting = || GitRunOptions { ok_codes: Some(&[0, 1]), ..discarding() };
                own.in_chunks(&["reset", "-q", "HEAD", "--"], &reset, resetting).await?;
                own.in_chunks(&["checkout", "HEAD", "--"], &checkout, discarding).await?;
            }
            for path in &paths {
                own.deselect(path);
            }
            Ok(())
        })
    }

    pub fn discard_lines(self: &Rc<Self>, path: String, version: String, lines: Vec<i64>) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Discarding lines…")), async move |own| {
            let entry = own.entry(&path)?;
            let diff = own.working_diff(&entry, DiffBase::Head).await?;
            if diff.version != version {
                return Err(git_error(t!("The file changed in the meantime. Choose again.")));
            }
            let chosen: HashSet<i64> = lines.into_iter().collect();
            let Some(patch) = format_discard_patch(&path, &diff, |id| chosen.contains(&id)) else { return Ok(()) };
            with_temp_file(&patch, async |file| {
                own.git.run(&["apply", "--unidiff-zero", "--whitespace=nowarn", &file], acting(t!("Couldn't discard lines"))).await
            })
            .await?;
            own.deselect(&path);
            Ok(())
        })
    }

    pub fn ignore(self: &Rc<Self>, path: String) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async move |own| {
            let file = sys::join(&[&own.root, ".gitignore"]);
            let existing = sys::read_text(&file).unwrap_or_default();
            let shown = path.trim_end_matches(' ');
            let escape = if shown.starts_with(['#', '!']) { "\\" } else { "" };
            let spaces = "\\ ".repeat(path.len() - shown.len());
            let start = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
            let line = format!("{start}{escape}{shown}{spaces}\n");
            OpenOptions::new()
                .append(true)
                .create(true)
                .open(&file)
                .and_then(|mut opened| opened.write_all(line.as_bytes()))
                .map_err(|error| sys::system_error(&error, "open", &format!("'{file}'")))?;
            own.deselect(&path);
            Ok(())
        })
    }

    pub fn fetch(self: &Rc<Self>, quiet: bool) -> LocalFuture<Result<()>> {
        let options = Exclusive { label: (!quiet).then(|| t!("Fetching…")), refresh: true, action: Some(GitBusyAction::Fetch) };
        self.exclusive(options, async |own| {
            let remote = own.remote_for()?;
            own.git.run(&["fetch", "--prune", "--", &remote], network(t!("Couldn't fetch"))).await.map(drop)
        })
    }

    pub fn pull(self: &Rc<Self>) -> LocalFuture<Result<GitActionReply>> {
        self.exclusive(labelled(t!("Pulling…")), async |own| {
            let snapshot = own.require_snapshot()?;
            if snapshot.status.branch.is_none() {
                return Err(git_error(t!("Can't pull while not on a branch.")));
            }
            if snapshot.status.ahead.is_none() {
                return Err(git_error(t!("There's no upstream branch.")));
            }
            let mut command = vec!["pull"];
            if own.git.optional(&["config", "--get", "pull.ff"]).await.is_none() {
                command.push("--ff");
            }
            command.push("--recurse-submodules");
            let result = own.git.raw(&command, over_network()).await?;
            if result.exit_code == 0 {
                return Ok(GitActionReply::default());
            }
            if both(&result).contains("CONFLICT") {
                return Ok(reply(t!("Pulling caused conflicts. Resolve them, then continue.")));
            }
            Err(failed(result, t!("Couldn't pull")))
        })
    }

    pub fn push(self: &Rc<Self>, force: bool) -> LocalFuture<Result<()>> {
        let label = if force { t!("Force pushing…") } else { t!("Pushing…") };
        self.exclusive(labelled(label), async move |own| {
            let snapshot = own.require_snapshot()?;
            let status = &snapshot.status;
            let Some(branch) = &status.branch else { return Err(git_error(t!("Can't push while not on a branch."))) };
            if status.oid.is_none() {
                return Err(git_error(t!("Make the first commit before pushing.")));
            }
            let upstream = status.upstream.as_deref().filter(|_| status.ahead.is_some()).and_then(split_remote_branch);
            let tags: Vec<String> = own.tags_to_push.borrow().iter().map(|tag| format!("refs/tags/{tag}")).collect();
            let force: &[&str] = if force { &["--force-with-lease"] } else { &[] };
            let (start, remote, target, action): (&[&str], _, _, _) = match upstream {
                None => (&["push", "--set-upstream"], own.remote_for()?, branch.clone(), t!("Couldn't publish the branch")),
                Some(upstream) => (&["push"], upstream.remote, format!("{branch}:{}", upstream.branch), t!("Couldn't push")),
            };
            let mut command = [start, force, &["--", remote.as_str(), target.as_str()]].concat();
            command.extend(tags.iter().map(String::as_str));
            own.git.run(&command, network(action)).await?;
            own.tags_to_push.borrow_mut().clear();
            Ok(())
        })
    }

    fn remote_for(&self) -> Result<String> {
        push_remote(&*self.require_snapshot()?).ok_or_else(|| git_error(t!("This repository has no remote.")))
    }

    pub async fn branches(&self, filter: &str) -> Result<GitBranchesValue> {
        let refs = self.refs().await?;
        let snapshot = self.require_snapshot()?;
        let reflog = self.git.optional(&["log", "-g", "--format=%gs", "-n", "2500", "HEAD", "--"]).await.unwrap_or_default();
        let current = snapshot.status.branch.clone();
        let default_branch = self.default_branch(&refs).await;
        let elsewhere: IndexMap<String, GitBranchWorktree> = snapshot
            .worktrees
            .iter()
            .filter(|entry| entry.path != self.root && !entry.prunable)
            .filter_map(|entry| Some((entry.branch.clone()?, GitBranchWorktree { path: entry.path.clone(), name: sys::basename(&entry.path) })))
            .collect();
        let labels = carry_labels(current.as_deref());
        Ok(GitBranchesValue {
            groups: branch_groups(&BranchListInput {
                refs,
                current: current.clone(),
                default_branch,
                recent: recent_branch_names(&reflog, 10),
                filter: filter.to_owned(),
                worktrees: Some(elsewhere),
            }),
            current,
            has_changes: !snapshot.status.entries.is_empty(),
            leave_label: labels.leave_label,
            bring_label: labels.bring_label,
        })
    }

    async fn refs(&self) -> Result<Vec<RefRecord>> {
        let command = [&["for-each-ref"], &REF_FORMAT_ARGS[..], &["refs/heads", "refs/remotes"]].concat();
        Ok(parse_refs(&self.git.run(&command, acting(t!("Couldn't read branches"))).await?))
    }

    async fn remote_branch(&self, name: &str) -> Result<RefRecord> {
        remote_ref(&self.refs().await?, name).cloned().ok_or_else(|| git_error(t!("Couldn't find the remote branch.")))
    }

    async fn default_branch(&self, refs: &[RefRecord]) -> Option<String> {
        let head = self.git.optional(&["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"]).await;
        if let Some(name) = head.as_deref().and_then(|head| text::trim(head).strip_prefix("origin/")) {
            return Some(name.to_owned());
        }
        ["main", "master"]
            .into_iter()
            .find(|name| has_ref(refs, &format!("refs/heads/{name}")) || has_ref(refs, &format!("refs/remotes/origin/{name}")))
            .map(str::to_owned)
    }

    pub fn checkout(self: &Rc<Self>, args: GitCheckoutArgs) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Switching to {branch}…", branch = &args.branch)), async move |own| {
            let snapshot = own.settled_snapshot()?;
            let remote = args.remote == Some(true);
            if Some(&args.branch) == snapshot.status.branch.as_ref() && !remote {
                return Ok(());
            }
            let stashed = own.leave_changes(&snapshot, args.changes).await?;
            let switched = own.switch_to(&args.branch, remote).await;
            own.or_restore(switched, stashed).await?;
            own.selections.borrow_mut().clear();
            Ok(())
        })
    }

    async fn switch_to(&self, branch: &str, remote: bool) -> Result<()> {
        let action = || acting(t!("Couldn't switch branches"));
        if remote {
            let remote = self.remote_branch(branch).await?;
            self.git.run(&["checkout", "-b", branch, "--track", &remote.short_name], action()).await.map(drop)
        } else {
            self.git.run(&["checkout", branch, "--"], action()).await.map(drop)
        }
    }

    async fn or_restore<T>(&self, outcome: Result<T>, stashed: bool) -> Result<T> {
        if outcome.is_err() && stashed {
            let _ = self.git.run(&["stash", "pop", "--quiet"], GitRunOptions::default()).await;
        }
        outcome
    }

    pub fn create_branch(self: &Rc<Self>, args: GitCreateBranchArgs) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Creating {name}…", name = &args.name)), async move |own| {
            let snapshot = own.require_snapshot()?;
            own.git.run(&["check-ref-format", "--branch", &args.name], acting(t!("Couldn't create the branch"))).await?;
            let stashed = own.leave_changes(&snapshot, args.changes).await?;
            let mut command = vec!["checkout", "-b", &args.name];
            command.extend(args.from.as_deref());
            let created = own.git.run(&command, acting(t!("Couldn't create the branch"))).await;
            own.or_restore(created, stashed).await.map(drop)
        })
    }

    async fn leave_changes(&self, snapshot: &Snapshot, changes: Option<GitChangesChoice>) -> Result<bool> {
        if changes != Some(GitChangesChoice::Stash) || snapshot.status.entries.is_empty() {
            return Ok(false);
        }
        self.create_stash(snapshot).await?;
        Ok(true)
    }

    pub fn rename_branch(self: &Rc<Self>, name: String, next: String) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async move |own| {
            let action = || acting(t!("Couldn't rename the branch"));
            own.git.run(&["check-ref-format", "--branch", &next], action()).await?;
            own.git.run(&["branch", "-m", "--", &name, &next], action()).await.map(drop)
        })
    }

    pub fn delete_branch(self: &Rc<Self>, name: String, remote: bool) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Deleting {name}…", name = &name)), async move |own| {
            let snapshot = own.require_snapshot()?;
            if Some(&name) == snapshot.status.branch.as_ref() {
                return Err(git_error(t!("You can't delete the current branch. Switch to another branch first.")));
            }
            let full_name = format!("refs/heads/{name}");
            let upstream = own.refs().await?.into_iter().find(|reference| reference.full_name == full_name).and_then(|found| found.upstream);
            own.git.run(&["branch", "-D", "--", &name], acting(t!("Couldn't delete the branch"))).await?;
            if let Some(target) = upstream.as_deref().and_then(split_remote_branch).filter(|_| remote) {
                let deleted = format!(":refs/heads/{}", target.branch);
                own.git.run(&["push", "--", &target.remote, &deleted], network(t!("Couldn't delete the remote branch"))).await?;
            }
            Ok(())
        })
    }

    pub fn merge(self: &Rc<Self>, branch: String, remote: bool) -> LocalFuture<Result<GitActionReply>> {
        self.exclusive(labelled(t!("Merging {branch}…", branch = &branch)), async move |own| {
            own.settled_snapshot()?;
            let target = if remote { own.remote_branch(&branch).await?.short_name } else { branch.clone() };
            if target.starts_with('-') {
                return Err(git_error(t!("Couldn't find the branch to merge.")));
            }
            let result = own.git.raw(&["merge", "--no-edit", &target], GitRunOptions::default()).await?;
            let output = both(&result);
            if result.exit_code == 0 {
                let current = js!(r"Already up to date", "i").test(&output);
                return Ok(reply(if current { t!("Already up to date.") } else { t!("Merged {branch}.", branch = branch) }));
            }
            if output.contains("CONFLICT") {
                return Ok(reply(t!("There are conflicts. Resolve them, then commit the merge.")));
            }
            Err(failed(result, t!("Couldn't merge")))
        })
    }

    pub fn revert(self: &Rc<Self>, sha: String) -> LocalFuture<Result<GitActionReply>> {
        self.exclusive(labelled(t!("Reverting commit…")), async move |own| {
            own.settled_snapshot()?;
            let commit = require_commit(&own.git, &sha).await?;
            let mut command = vec!["revert", "--no-edit"];
            if commit.parents.len() > 1 {
                command.extend(["-m", "1"]);
            }
            command.push(&commit.sha);
            let result = own.git.raw(&command, GitRunOptions::default()).await?;
            if result.exit_code == 0 {
                return Ok(reply(t!("Created a commit that reverts {shortSha}.", shortSha = commit.short_sha)));
            }
            if js!(r"CONFLICT|could not revert", "i").test(&both(&result)) {
                return Ok(reply(t!("Reverting caused conflicts. Resolve them, then continue.")));
            }
            Err(failed(result, t!("Couldn't revert")))
        })
    }

    pub fn resolve_conflict(self: &Rc<Self>, path: String, side: GitConflictSide) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async move |own| {
            let side = format!("--{}", side.as_str());
            let result = own.git.raw(&["checkout", &side, "--", &path], GitRunOptions::default()).await?;
            let command: &[&str] = if result.exit_code == 0 { &["add", "--", &path] } else { &["rm", "-q", "--", &path] };
            own.git.run(command, acting(t!("Couldn't resolve the conflict"))).await.map(drop)
        })
    }

    pub fn continue_conflict(self: &Rc<Self>) -> LocalFuture<Result<GitActionReply>> {
        self.exclusive(labelled(t!("Continuing…")), async |own| {
            let snapshot = own.require_snapshot()?;
            let Some(operation) = &snapshot.operation else { return Ok(GitActionReply::default()) };
            let conflicted: Vec<&str> =
                snapshot.status.entries.iter().filter(|entry| entry.status == GitFileStatus::Conflicted).map(|entry| entry.path.as_str()).collect();
            let unresolved: Vec<&str> = conflicted.iter().copied().filter(|path| snapshot.markers.get(*path) != Some(&0)).collect();
            if !unresolved.is_empty() {
                return Err(git_error(t!("Some files still have conflicts: {paths}", paths = unresolved.join(", "))));
            }
            own.git.run(&["add", "-u", "--", "."], acting(t!("Couldn't stage changes"))).await?;
            own.update_index(&conflicted, &STAGE).await?;
            let committing = || acting(t!("Couldn't commit"));
            let (sequence, action) = match operation.kind {
                GitConflictKind::Merge | GitConflictKind::Revert => {
                    own.git.run(&["commit", "--no-edit", "--cleanup=strip"], committing()).await?;
                    return Ok(GitActionReply::default());
                }
                GitConflictKind::Rebase => ("rebase", t!("Couldn't continue the rebase")),
                GitConflictKind::CherryPick => ("cherry-pick", t!("Couldn't continue the cherry-pick")),
            };
            if operation.kind == GitConflictKind::CherryPick && own.git.raw(&["diff", "--cached", "--quiet"], GitRunOptions::default()).await?.exit_code == 0 {
                own.git.run(&["commit", "--allow-empty", "--no-edit", "--cleanup=strip"], committing()).await?;
                if !sys::exists(&sys::join(&[&snapshot.git_dir, "sequencer"])) {
                    return Ok(GitActionReply::default());
                }
            }
            let result = own.git.raw(&[sequence, "--continue"], GitRunOptions::default()).await?;
            if result.exit_code == 0 {
                return Ok(GitActionReply::default());
            }
            if own.read_operation().await.is_some() {
                return Ok(reply(t!("The next commit has conflicts too. Resolve them, then continue.")));
            }
            Err(failed(result, action))
        })
    }

    pub fn abort_conflict(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Aborting…")), async |own| {
            let snapshot = own.require_snapshot()?;
            let Some(operation) = &snapshot.operation else { return Ok(()) };
            let command = match operation.kind {
                GitConflictKind::Merge => "merge",
                GitConflictKind::Rebase => "rebase",
                GitConflictKind::CherryPick => "cherry-pick",
                GitConflictKind::Revert => "revert",
            };
            own.git.run(&[command, "--abort"], acting(t!("Couldn't abort"))).await.map(drop)
        })
    }

    pub fn stash(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Stashing changes…")), async |own| {
            let snapshot = own.require_snapshot()?;
            if snapshot.status.branch.is_some() && snapshot.status.entries.is_empty() {
                return Err(git_error(t!("There are no changes to stash.")));
            }
            own.create_stash(&snapshot).await?;
            own.selections.borrow_mut().clear();
            Ok(())
        })
    }

    async fn create_stash(&self, snapshot: &Snapshot) -> Result<()> {
        let Some(branch) = &snapshot.status.branch else {
            return Err(git_error(t!("Can't stash changes while not on a branch.")));
        };
        if snapshot.stash.is_some() {
            return Err(git_error(t!("{branch} already has stashed changes. Restore or discard them first.", branch = branch)));
        }
        let untracked: Vec<&str> =
            snapshot.status.entries.iter().filter(|entry| entry.status == GitFileStatus::Untracked).map(|entry| entry.path.as_str()).collect();
        self.update_index(&untracked, &["--add"]).await?;
        let message = format!("!!GitHub_Desktop<{branch}>");
        let result = self.git.raw(&["stash", "push", "-m", &message], GitRunOptions::default()).await?;
        let errors = || result.stderr.split(['\n', '\r', '\u{2028}', '\u{2029}']).any(|line| line.starts_with("error: "));
        if result.exit_code != 0 && (result.exit_code != 1 || errors()) {
            return Err(failed(result, t!("Couldn't stash changes")));
        }
        Ok(())
    }

    pub fn restore_stash(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Restoring stashed changes…")), async |own| {
            let stash = own.current_stash().await?;
            own.git.run(&["stash", "pop", "--quiet", &stash.name], acting(t!("Couldn't restore stashed changes"))).await.map(drop)
        })
    }

    pub fn drop_stash(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async |own| {
            let stash = own.current_stash().await?;
            own.git.run(&["stash", "drop", &stash.name], acting(t!("Couldn't discard stashed changes"))).await.map(drop)
        })
    }

    async fn current_stash(&self) -> Result<StashEntry> {
        let known = self.snapshot().and_then(|snapshot| snapshot.stash.as_ref().map(|stash| stash.sha.clone()));
        let found = match known {
            None => None,
            Some(known) => read_stashes(&self.git).await.into_iter().find(|entry| entry.sha == known),
        };
        found.ok_or_else(|| git_error(t!("Couldn't find the stashed changes.")))
    }

    async fn cleanup_plan(&self) -> Result<CleanupPlan> {
        let snapshot = self.require_snapshot()?;
        let input = CleanupInput {
            current: snapshot.status.branch.clone(),
            worktrees: &snapshot.worktrees,
            remote: push_remote(&snapshot),
            fetched_at: snapshot.fetched_at,
            now: (self.now)(),
            lock: &*self.worktree_lock,
            shorten: &|path| self.shorten(path),
        };
        read_cleanup(&self.git, input).await
    }

    pub async fn cleanup(&self) -> Result<GitCleanupValue> {
        Ok(self.cleanup_plan().await?.value)
    }

    pub fn delete_branches(self: &Rc<Self>, args: GitCleanupBranchesArgs) -> LocalFuture<Result<GitActionReply>> {
        self.exclusive(labelled(t!("Cleaning up branches…")), async move |own| {
            let plan = own.cleanup_plan().await?;
            let confirmed = args.force.unwrap_or_default();
            let mut deleted = 0;
            let mut kept: Vec<String> = Vec::new();
            for name in args.names.iter().collect::<IndexSet<_>>() {
                let Some(candidate) = plan.deletable.get(name) else {
                    kept.push(t!("{name} (no longer a cleanup candidate)", name = name));
                    continue;
                };
                if candidate.force && !confirmed.contains(name) {
                    kept.push(t!("{name} (unmerged branches need separate confirmation)", name = name));
                    continue;
                }
                let delete = async |flag: &str| own.git.raw(&["branch", flag, "--", name], GitRunOptions::default()).await;
                let mut result = delete(if candidate.force { "-D" } else { "-d" }).await?;
                if result.exit_code != 0 && !candidate.force && js!(r"not fully merged", "i").test(&result.stderr) {
                    result = delete("-D").await?;
                }
                if result.exit_code == 0 {
                    deleted += 1;
                } else {
                    kept.push(format!("{name}({})", git_failure(&result, None)));
                }
            }
            let failures = kept.join(", ");
            if deleted == 0 {
                return Err(git_error(t!("Couldn't delete branches: {failures}", failures = failures)));
            }
            let mut message = t!("Deleted {deletedCount, plural, one {# branch} other {# branches}}.", deletedCount = deleted);
            if !kept.is_empty() {
                message.push(' ');
                message.push_str(&t!("Not deleted: {failures}", failures = failures));
            }
            Ok(reply(message))
        })
    }

    pub fn drop_stashes(self: &Rc<Self>, shas: Vec<String>) -> LocalFuture<Result<GitActionReply>> {
        self.exclusive(labelled(t!("Discarding stashed changes…")), async move |own| {
            let mut dropped = 0;
            let mut missing = 0;
            for sha in shas.iter().collect::<IndexSet<_>>() {
                let Some(found) = read_all_stashes(&own.git).await.into_iter().find(|entry| entry.sha == *sha) else {
                    missing += 1;
                    continue;
                };
                own.git.run(&["stash", "drop", &found.name], acting(t!("Couldn't discard stashed changes"))).await?;
                dropped += 1;
            }
            if dropped == 0 {
                return Err(git_error(t!("Couldn't find the selected stashes. Refresh the list.")));
            }
            Ok(reply(if missing > 0 {
                t!(
                    "Discarded {dropped, plural, one {# stash} other {# stashes}}. Skipped {missing} that no longer exist.",
                    dropped = dropped,
                    missing = missing
                )
            } else {
                t!("Discarded {dropped, plural, one {# stash} other {# stashes}}.", dropped = dropped)
            }))
        })
    }

    pub fn sync(self: &Rc<Self>) -> LocalFuture<Result<SyncResult>> {
        self.exclusive(QUIET, async |own| {
            let result = |status, label: String, detail: String| Ok(SyncResult { status, label, detail: Some(detail) });
            own.read().await;
            let Some(before) = own.snapshot() else {
                let error = own.error.borrow().clone();
                return result(GitPullAllStatus::Failed, t!("Couldn't read"), error.unwrap_or_else(|| t!("Couldn't read the repository.")));
            };
            let Some(remote) = push_remote(&before) else {
                return result(GitPullAllStatus::Skipped, t!("Skipped"), t!("No remote."));
            };
            let fetched = own.git.raw(&["fetch", "--prune", "--", &remote], over_network()).await?;
            if fetched.exit_code != 0 {
                return result(GitPullAllStatus::Failed, t!("Couldn't fetch"), git_failure(&fetched, None));
            }
            own.read().await;
            let snapshot = own.snapshot().unwrap_or(before);
            let status = &snapshot.status;
            let skipped = |detail: String| result(GitPullAllStatus::Skipped, t!("Fetched only"), detail);
            let Some(branch) = &status.branch else { return skipped(t!("Not on a branch (detached HEAD).")) };
            if snapshot.operation.is_some() {
                return skipped(t!("A merge or rebase is in progress."));
            }
            let (Some(ahead), Some(upstream)) = (status.ahead, &status.upstream) else {
                return skipped(t!("{branch} has no upstream branch.", branch = branch));
            };
            if !status.entries.is_empty() {
                return skipped(t!("{entriesCount, plural, one {# uncommitted change} other {# uncommitted changes}}.", entriesCount = status.entries.len()));
            }
            let behind = status.behind.unwrap_or(0);
            if behind == 0 {
                let detail = if ahead > 0 {
                    t!("{branch} · {ahead, plural, one {# unpushed commit} other {# unpushed commits}}", branch = branch, ahead = ahead)
                } else {
                    branch.clone()
                };
                return result(GitPullAllStatus::Current, t!("Up to date"), detail);
            }
            if ahead > 0 {
                return skipped(t!(
                    "{branch} has diverged from {upstream} (↑{ahead} ↓{behind}), so it can't be fast-forwarded.",
                    branch = branch,
                    upstream = upstream,
                    ahead = ahead,
                    behind = behind
                ));
            }
            let pulled = own.git.raw(&["pull", "--ff-only"], over_network()).await?;
            if pulled.exit_code != 0 {
                return result(GitPullAllStatus::Failed, t!("Couldn't pull"), git_failure(&pulled, None));
            }
            let label = t!("Pulled {behind, plural, one {# commit} other {# commits}}", behind = behind);
            result(GitPullAllStatus::Updated, label, format!("{branch} ← {upstream}"))
        })
    }

    pub async fn history(&self, skip: i64) -> Result<GitHistoryValue> {
        let tags = self.tags_to_push.borrow().clone();
        read_history(&self.git, &*self.require_snapshot()?, skip, &tags).await
    }

    pub async fn co_author_candidates(&self, query: &str) -> Result<Vec<GitIdentity>> {
        Ok(co_author_candidates(&self.git, &*self.require_snapshot()?, query).await)
    }

    pub async fn commit_detail(&self, sha: &str) -> Result<GitCommitDetailValue> {
        commit_detail(&self.git, &*self.require_snapshot()?, sha).await
    }

    pub async fn commit_range(&self, shas: &[String]) -> Result<GitCommitRangeValue> {
        commit_range(&self.git, shas).await
    }

    pub fn reset(self: &Rc<Self>, sha: String) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Resetting to commit…")), async move |own| {
            own.settled_snapshot()?;
            let commit = require_commit(&own.git, &sha).await?;
            own.git.run(&["reset", "--mixed", "-q", &commit.sha, "--"], acting(t!("Couldn't reset to the commit"))).await?;
            own.selections.borrow_mut().clear();
            own.committed.replace(None);
            Ok(())
        })
    }

    pub fn checkout_commit(self: &Rc<Self>, sha: String) -> LocalFuture<Result<()>> {
        self.exclusive(labelled(t!("Checking out {sha}…", sha = text::slice(&sha, 0, 7))), async move |own| {
            let snapshot = own.settled_snapshot()?;
            let commit = require_commit(&own.git, &sha).await?;
            if Some(&commit.sha) == snapshot.status.oid.as_ref() {
                return Ok(());
            }
            own.git.run(&["checkout", "--detach", &commit.sha], acting(t!("Couldn't check out the commit"))).await?;
            own.selections.borrow_mut().clear();
            Ok(())
        })
    }

    pub fn cherry_pick(self: &Rc<Self>, args: GitCherryPickArgs) -> LocalFuture<Result<GitActionReply>> {
        let target = text::trim(&args.branch).to_owned();
        let label = t!("Cherry-picking {shasCount, plural, one {# commit} other {# commits}} to {target}…", shasCount = args.shas.len(), target = &target);
        self.exclusive(labelled(label), async move |own| {
            let snapshot = own.settled_snapshot()?;
            let create = args.create == Some(true);
            let remote = args.remote == Some(true);
            if !create && !remote && Some(&target) == snapshot.status.branch.as_ref() {
                return Err(git_error(t!("You can't cherry-pick onto the current branch. Choose another branch.")));
            }
            let mut commits = history_order(&own.git, &args.shas).await?;
            commits.reverse();
            let creating = || acting(t!("Couldn't create the branch"));
            let mut start = None;
            if create {
                own.git.run(&["check-ref-format", "--branch", &target], creating()).await?;
                start = own.default_start().await?;
                if start.is_none() {
                    return Err(git_error(t!("Couldn't find a default branch to start the new branch from.")));
                }
            }
            let stashed = own.set_aside(&snapshot, args.changes, Rewrite::CherryPick).await?;
            let switched = match &start {
                Some(start) => own.git.run(&["checkout", "--no-track", "-b", &target, start], creating()).await.map(drop),
                None => own.switch_to(&target, remote).await,
            };
            own.or_restore(switched, stashed).await?;
            own.selections.borrow_mut().clear();
            let mut command = vec!["cherry-pick"];
            command.extend(commits.iter().map(|commit| commit.sha.as_str()));
            command.extend(["--empty=keep", "-m", "1"]);
            let result = own.git.raw(&command, GitRunOptions::default()).await?;
            if result.exit_code == 0 {
                return Ok(reply(t!(
                    "Cherry-picked {commitsCount, plural, one {# commit} other {# commits}} to {target}.",
                    commitsCount = commits.len(),
                    target = target
                )));
            }
            if own.read_operation().await.is_some() {
                return Ok(reply(t!("Cherry-picking to {target} caused conflicts. Resolve them, then continue.", target = target)));
            }
            Err(failed(result, t!("Couldn't cherry-pick")))
        })
    }

    pub fn reorder(self: &Rc<Self>, args: GitReorderArgs) -> LocalFuture<Result<GitActionReply>> {
        let label = t!("Reordering {shasCount, plural, one {# commit} other {# commits}}…", shasCount = args.shas.len());
        self.exclusive(labelled(label), async move |own| {
            let shas: Vec<String> = args.shas.iter().chain(&args.before).cloned().collect();
            let range = own.rewrite_range(&shas, Rewrite::Reorder).await?;
            let moving: HashSet<String> = args.shas.iter().map(|sha| range.resolve(sha)).collect();
            let before = args.before.as_deref().map(|before| range.resolve(before));
            if before.as_ref().is_some_and(|before| moving.contains(before)) {
                return Ok(GitActionReply::default());
            }
            let lines = reorder_todo(&range.commits, &moving, before.as_deref())?;
            if unchanged(&range.commits, &lines) {
                return Ok(GitActionReply::default());
            }
            let done = t!("Reordered {shasCount, plural, one {# commit} other {# commits}}.", shasCount = args.shas.len());
            let options = RebaseOptions { what: Rewrite::Reorder, done, message: None };
            own.rebase_interactive(&todo_text(&lines), range.base.as_deref(), args.changes, options).await
        })
    }

    pub async fn squash_message(&self, shas: &[String], onto: &str) -> Result<GitCommitMessage> {
        let all: Vec<String> = shas.iter().cloned().chain([onto.to_owned()]).collect();
        let mut commits = history_order(&self.git, &all).await?;
        let Some(index) = commits.iter().position(|commit| commit.sha.starts_with(onto)) else {
            return Err(git_error(t!("Couldn't find the commit to squash onto.")));
        };
        let target = commits.remove(index);
        Ok(squash_message(&commits, &target))
    }

    pub fn squash(self: &Rc<Self>, args: GitSquashArgs) -> LocalFuture<Result<GitActionReply>> {
        let count = args.shas.len() + 1;
        let label = t!("Squashing {count, plural, one {# commit} other {# commits}}…", count = count);
        self.exclusive(labelled(label), async move |own| {
            let summary = text::trim(&args.summary);
            if summary.is_empty() {
                return Err(git_error(t!("Enter a summary.")));
            }
            let shas: Vec<String> = args.shas.iter().chain([&args.onto]).cloned().collect();
            let range = own.rewrite_range(&shas, Rewrite::Squash).await?;
            let moving: HashSet<String> = args.shas.iter().map(|sha| range.resolve(sha)).collect();
            let lines = squash_todo(&range.commits, &moving, &range.resolve(&args.onto))?;
            with_temp_file(&message_text(summary, &args.description), async |message| {
                own.add_trailers(args.co_authors.as_deref(), &message).await?;
                let done = t!("Squashed {count} commits into one.", count = count);
                let options = RebaseOptions { what: Rewrite::Squash, done, message: Some(message) };
                own.rebase_interactive(&todo_text(&lines), range.base.as_deref(), args.changes, options).await
            })
            .await
        })
    }

    async fn rewrite_range(&self, shas: &[String], what: Rewrite) -> Result<RewriteRange> {
        let snapshot = self.settled_snapshot()?;
        if snapshot.status.branch.is_none() {
            return Err(git_error(what.off_branch()));
        }
        let Some(oldest) = history_order(&self.git, shas).await?.pop() else { return Err(git_error(t!("Choose commits."))) };
        let base = oldest.parents.first().cloned();
        let range = base.as_ref().map_or_else(|| "HEAD".to_owned(), |base| format!("{base}..HEAD"));
        let merges = self.git.optional(&["rev-list", "--merges", "-n", "1", &range, "--"]).await.unwrap_or_default();
        if !text::trim(&merges).is_empty() {
            return Err(git_error(what.merge_in_range()));
        }
        let command = ["log", "--reverse", "--no-show-signature", "-z", "--format=%H%x00%s", &range, "--"];
        let output = self.git.run(&command, acting(t!("Couldn't read history"))).await?;
        let fields: Vec<&str> = output.split('\0').map(|field| field.strip_prefix('\n').unwrap_or(field)).collect();
        let commits = fields
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|pair| !pair[0].is_empty())
            .map(|pair| TodoCommit { sha: pair[0].to_owned(), summary: pair[1].to_owned() })
            .collect();
        Ok(RewriteRange { base, commits })
    }

    async fn rebase_interactive(&self, todo: &str, base: Option<&str>, changes: Option<GitChangesChoice>, options: RebaseOptions) -> Result<GitActionReply> {
        let stashed = self.set_aside(&*self.require_snapshot()?, changes, options.what).await?;
        with_temp_file(todo, async |path| {
            let mut environment = IndexMap::from([("GIT_SEQUENCE_EDITOR".to_owned(), format!("cat \"{path}\" >"))]);
            if let Some(message) = &options.message {
                environment.insert("GIT_EDITOR".to_owned(), format!("cat \"{message}\" >"));
            }
            let options_with_editor = GitRunOptions { environment: Some(environment), ..Default::default() };
            let result = self.git.raw(&["rebase", "-i", base.unwrap_or("--root")], options_with_editor).await?;
            self.committed.replace(None);
            if result.exit_code == 0 {
                return Ok(reply(options.done));
            }
            if self.read_operation().await.is_some() {
                return Ok(reply(t!("Rebasing caused conflicts. Resolve them, then continue.")));
            }
            self.or_restore(Err(failed(result, t!("Couldn't rebase"))), stashed).await
        })
        .await
    }

    async fn set_aside(&self, snapshot: &Snapshot, changes: Option<GitChangesChoice>, what: Rewrite) -> Result<bool> {
        if snapshot.status.entries.is_empty() {
            return Ok(false);
        }
        if changes != Some(GitChangesChoice::Stash) {
            return Err(git_error(what.uncommitted()));
        }
        let stashed = self.leave_changes(snapshot, changes).await?;
        self.selections.borrow_mut().clear();
        Ok(stashed)
    }

    async fn default_start(&self) -> Result<Option<String>> {
        let refs = self.refs().await?;
        let Some(name) = self.default_branch(&refs).await else { return Ok(None) };
        if has_ref(&refs, &format!("refs/heads/{name}")) {
            return Ok(Some(name));
        }
        Ok(has_ref(&refs, &format!("refs/remotes/origin/{name}")).then(|| format!("origin/{name}")))
    }

    pub fn create_tag(self: &Rc<Self>, name: String, sha: String) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async move |own| {
            let reference = format!("refs/tags/{name}");
            if own.git.raw(&["check-ref-format", &reference], GitRunOptions::default()).await?.exit_code != 0 {
                return Err(git_error(t!("The tag name has characters that aren't allowed.")));
            }
            own.git.run(&["tag", "-a", "-m", "", "--", &name, &sha], acting(t!("Couldn't create the tag"))).await?;
            own.tags_to_push.borrow_mut().insert(name);
            Ok(())
        })
    }

    pub fn delete_tag(self: &Rc<Self>, name: String) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async move |own| {
            own.git.run(&["tag", "-d", "--", &name], acting(t!("Couldn't delete the tag"))).await?;
            own.tags_to_push.borrow_mut().shift_remove(&name);
            Ok(())
        })
    }

    async fn plan_worktree(&self, args: &GitAddWorktreeArgs) -> Result<WorktreePlan> {
        let name = text::trim(&args.name);
        let branch = args.branch.as_deref().map(text::trim).filter(|branch| !branch.is_empty());
        let branch = branch.map_or_else(|| sanitized_ref_name(name), str::to_owned);
        let parent = args.parent.clone().unwrap_or_else(|| self.worktree_home().path);
        let path = sys::join(&[&parent, name]);
        let base = WorktreePlan { branch, parent, path, local: false, remote: None, hint: String::new(), blocked: None };
        let blocked = |base: WorktreePlan, reason: String| Ok(WorktreePlan { blocked: Some(reason), ..base });
        if !valid_folder_name(name) {
            let reason = if name.is_empty() { t!("Enter a name.") } else { t!("The worktree name has characters that aren't allowed.") };
            return blocked(base, reason);
        }
        if base.branch.is_empty() || self.git.raw(&["check-ref-format", "--branch", &base.branch], GitRunOptions::default()).await?.exit_code != 0 {
            return blocked(base, t!("The branch name has characters that aren't allowed."));
        }
        if sys::exists(&base.path) {
            return blocked(base, t!("A folder already exists there. Choose another name."));
        }
        let refs = self.refs().await?;
        if has_ref(&refs, &format!("refs/heads/{}", base.branch)) {
            let user = self
                .snapshot()
                .and_then(|snapshot| snapshot.worktrees.iter().find(|entry| entry.branch.as_ref() == Some(&base.branch) && !entry.prunable).cloned());
            let base = WorktreePlan { local: true, ..base };
            if let Some(user) = user {
                let reason =
                    t!("{branch} is in use by the {path} worktree, so it can't be checked out.", branch = &base.branch, path = sys::basename(&user.path));
                return blocked(base, reason);
            }
            return Ok(WorktreePlan { hint: t!("Checks out the existing branch {branch}.", branch = &base.branch), ..base });
        }
        let remote = remote_ref(&refs, &base.branch).cloned();
        let hint = match &remote {
            Some(remote) => t!("Creates {branch} tracking the remote branch {shortName}.", branch = &base.branch, shortName = &remote.short_name),
            None => t!("Creates a new branch {branch} from the current HEAD.", branch = &base.branch),
        };
        Ok(WorktreePlan { remote, hint, ..base })
    }

    pub async fn preview_worktree(&self, args: &GitAddWorktreeArgs) -> Result<GitWorktreePreview> {
        let plan = self.plan_worktree(args).await?;
        Ok(GitWorktreePreview { location: self.shorten(&plan.path), branch: plan.branch, hint: plan.hint, blocked: plan.blocked })
    }

    pub fn add_worktree(self: &Rc<Self>, args: GitAddWorktreeArgs) -> LocalFuture<Result<String>> {
        let label = t!("Creating worktree {name}…", name = text::trim(&args.name));
        self.exclusive(labelled(label), async move |own| {
            let WorktreePlan { branch, parent, path, local, remote, blocked, .. } = own.plan_worktree(&args).await?;
            if let Some(blocked) = blocked {
                return Err(git_error(blocked));
            }
            if args.parent.is_none() {
                exclude_worktree_folder(&*own.git.process(), &own.main_root(), None).await;
            }
            sys::mkdir_all(&parent)?;
            let command = match &remote {
                _ if local => vec!["worktree", "add", "--", &path, &branch],
                Some(remote) => vec!["worktree", "add", "--track", "-b", &branch, "--", &path, &remote.short_name],
                None => vec!["worktree", "add", "-b", &branch, "--", &path],
            };
            own.git.run(&command, acting(t!("Couldn't create the worktree"))).await?;
            Ok(sys::real_path(&path).unwrap_or(path))
        })
    }

    pub fn remove_worktree(self: &Rc<Self>, path: String, force: bool) -> LocalFuture<Result<()>> {
        let label = t!("Removing worktree {path}…", path = sys::basename(&path));
        self.exclusive(labelled(label), async move |own| {
            if path == own.root {
                return Err(git_error(t!("Switch to another worktree before removing this one.")));
            }
            if own.require_worktree(&path)?.prunable {
                return own.prune().await;
            }
            let mut command = vec!["worktree", "remove"];
            if force {
                command.push("--force");
            }
            command.push(&path);
            own.git.run(&command, acting(t!("Couldn't remove the worktree"))).await.map(drop)
        })
    }

    pub fn move_worktree(self: &Rc<Self>, path: String, name: &str) -> LocalFuture<Result<String>> {
        let next = text::trim(name).to_owned();
        self.exclusive(labelled(t!("Renaming {path}…", path = sys::basename(&path))), async move |own| {
            if !valid_folder_name(&next) {
                return Err(git_error(t!("The worktree name has characters that aren't allowed.")));
            }
            if own.require_worktree(&path)?.main {
                return Err(git_error(t!("The main worktree can't be moved.")));
            }
            let target = sys::join(&[&sys::dirname(&path), &next]);
            if sys::exists(&target) {
                return Err(git_error(t!("A folder already exists there. Choose another name.")));
            }
            own.git.run(&["worktree", "move", &path, &target], acting(t!("Couldn't move the worktree"))).await?;
            Ok(sys::real_path(&target).unwrap_or(target))
        })
    }

    pub fn prune_worktrees(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        self.exclusive(QUIET, async |own| own.prune().await)
    }

    async fn prune(&self) -> Result<()> {
        self.git.run(&["worktree", "prune"], acting(t!("Couldn't prune worktrees"))).await.map(drop)
    }

    fn require_worktree(&self, path: &str) -> Result<WorktreeEntry> {
        let snapshot = self.require_snapshot()?;
        let Some(entry) = snapshot.worktrees.iter().find(|candidate| candidate.path == path) else {
            return Err(git_error(t!("Couldn't find the worktree. Refresh the list.")));
        };
        match self.locked(entry).filter(|_| !entry.main) {
            Some(locked) => Err(git_error(locked)),
            None => Ok(entry.clone()),
        }
    }

    fn require_snapshot(&self) -> Result<Rc<Snapshot>> {
        self.snapshot().ok_or_else(|| git_error(self.error.borrow().clone().unwrap_or_else(|| t!("The repository hasn't been read yet."))))
    }

    fn settled_snapshot(&self) -> Result<Rc<Snapshot>> {
        let snapshot = self.require_snapshot()?;
        if snapshot.operation.is_some() {
            return Err(git_error(t!("Resolve the conflicts first.")));
        }
        Ok(snapshot)
    }
}

pub(crate) fn blank_value(id: &str, name: &str, error: String) -> GitRepositoryValue {
    GitRepositoryValue {
        id: id.to_owned(),
        name: name.to_owned(),
        worktrees: Vec::new(),
        worktree_home: GitWorktreeHome { path: id.to_owned(), location: id.to_owned() },
        branch: None,
        branch_label: "—".to_owned(),
        branch_detail: String::new(),
        unborn: false,
        remote: GitRemoteAction {
            kind: GitRemoteActionKind::None,
            label: t!("No remote"),
            detail: String::new(),
            ahead: 0,
            behind: 0,
            enabled: false,
            diverged: false,
            tags: 0,
        },
        busy: None,
        busy_action: None,
        files: Vec::new(),
        include_all: GitInclusion::None,
        changes_label: changes_label(0),
        commit_label: t!("Commit"),
        can_commit: false,
        commit_hint: None,
        conflict: None,
        stash: None,
        last_commit: None,
        author: None,
        stamp: String::new(),
        head: None,
        notice: None,
        error: Some(error),
    }
}

fn commit_message(commit: &LogCommit) -> GitCommitMessage {
    let people: Vec<GitIdentity> = commit.co_authors.iter().map(|person| identity(&person.name, &person.email)).collect();
    GitCommitMessage {
        summary: commit.summary.clone(),
        description: without_co_authors(&commit.body, &commit.co_authors),
        co_authors: (!people.is_empty()).then_some(people),
    }
}

fn message_text(summary: &str, description: &str) -> String {
    match text::trim(description) {
        "" => format!("{summary}\n"),
        description => format!("{summary}\n\n{description}\n"),
    }
}

fn has_ref(refs: &[RefRecord], full_name: &str) -> bool {
    refs.iter().any(|reference| reference.full_name == full_name)
}

fn remote_ref<'a>(refs: &'a [RefRecord], branch: &str) -> Option<&'a RefRecord> {
    let named = |reference: &&RefRecord| {
        reference.full_name.starts_with("refs/remotes/")
            && reference.short_name.split_once('/').map_or(reference.short_name.as_str(), |(_, name)| name) == branch
    };
    let origin = refs.iter().filter(named).find(|reference| reference.short_name.starts_with("origin/"));
    origin.or_else(|| refs.iter().find(named))
}

fn reply(message: String) -> GitActionReply {
    GitActionReply { message: Some(message) }
}

fn both(result: &ProcessResult) -> String {
    format!("{}{}", result.stdout, result.stderr)
}

fn failed(result: ProcessResult, action: String) -> Error {
    GitError { message: git_failure(&result, Some(&action)), result: Some(result) }.into()
}

fn over_network() -> GitRunOptions {
    GitRunOptions { network: true, ..Default::default() }
}

fn network(action: String) -> GitRunOptions {
    GitRunOptions { network: true, ..acting(action) }
}
