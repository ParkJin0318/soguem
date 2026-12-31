use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures::future::try_join_all;
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, Deferred, LocalFuture, Timer, boxed};
use jskit::{Error, Result, time};
use server_data::{ProcessRunning, ShellProcessRunner, sys};
use server_host::{AppHost, AppModule, BaseServices, SessionsSeam};
use shared_base::{error_message, t, tc};
use shared_protocol::{
    GitAddWorktreeArgs, GitCheckoutArgs, GitCloneArgs, GitCloningItem, GitHubRepositoriesValue, GitPullAllRow, GitPullAllStatus, GitPullAllValue,
    GitRepositoryItem, GitRepositoryValue, GitStateValue, intents, protocol, topics,
};

use crate::clone::{ClonePlan, ClonePlanInput, clone_repository, plan_clone};
use crate::git_runner::GitRunner;
use crate::github::{GitHubRepositories, git_hub_groups};
use crate::presentation::pull_all_value;
use crate::repositories::RepositoryList;
use crate::repository::{GitRepository, RepositoryInit, SyncResult, blank_value};
use crate::trash::{MoveToTrash, trash_mover};

pub const GIT_MODULE: &str = "git";

const SESSIONS_MODULE: &str = "sessions";
const POLL_MS: u64 = 3_000;
const PULL_ALL_LANES: usize = 4;
const AUTO_FETCH_MS: i64 = 60 * 60 * 1000;

#[derive(Clone, Default)]
pub struct GitOptions {
    pub runner: Option<Rc<dyn ProcessRunning>>,
    pub home: Option<String>,
    pub move_to_trash: Option<MoveToTrash>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub poll_ms: Option<u64>,
    pub auto_fetch_ms: Option<i64>,
}

pub fn install(host: &Rc<AppHost>, options: GitOptions) -> Result<Rc<GitModule>> {
    GitModule::new(host, options)
}

pub struct GitModule {
    host: Weak<AppHost>,
    git: Rc<GitRunner>,
    home: String,
    list: RepositoryList,
    move_to_trash: MoveToTrash,
    now: Rc<dyn Fn() -> i64>,
    poll_ms: u64,
    auto_fetch_ms: i64,
    repositories: RefCell<IndexMap<String, Rc<GitRepository>>>,
    watchers: RefCell<IndexSet<String>>,
    auto_fetch_tried: RefCell<IndexMap<String, i64>>,
    git_hub: Rc<GitHubRepositories>,
    cloning: RefCell<IndexMap<String, GitCloningItem>>,
    clone_parent: RefCell<Option<String>>,
    pulling: RefCell<Option<GitPullAllValue>>,
    selected_id: RefCell<Option<String>>,
    timer: RefCell<Option<Timer>>,
    resolving: RefCell<Deferred<Result<()>>>,
}

impl GitModule {
    fn new(host: &Rc<AppHost>, options: GitOptions) -> Result<Rc<Self>> {
        let git = Rc::new(GitRunner::new(options.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner))));
        let home = options.home.unwrap_or_else(sys::homedir);
        let now = options.now.unwrap_or_else(|| Rc::new(time::now_ms));
        let module = Rc::new(GitModule {
            host: Rc::downgrade(host),
            list: RepositoryList::new(host.store.clone(), git.clone(), home.clone()),
            move_to_trash: options.move_to_trash.unwrap_or_else(|| trash_mover(home.clone())),
            git_hub: GitHubRepositories::new(git.process(), now.clone()),
            git,
            home,
            now,
            poll_ms: options.poll_ms.unwrap_or(POLL_MS),
            auto_fetch_ms: options.auto_fetch_ms.unwrap_or(AUTO_FETCH_MS),
            repositories: RefCell::default(),
            watchers: RefCell::default(),
            auto_fetch_tried: RefCell::default(),
            cloning: RefCell::default(),
            clone_parent: RefCell::default(),
            pulling: RefCell::default(),
            selected_id: RefCell::default(),
            timer: RefCell::default(),
            resolving: RefCell::new(Deferred::resolved(Ok(()))),
        });
        module.handle(host)?;
        Ok(module)
    }

    fn handle(self: &Rc<Self>, host: &Rc<AppHost>) -> Result<()> {
        macro_rules! on {
            ($intent:ident, |$own:ident, $args:pat_param| $reply:expr) => {{
                let module = self.clone();
                host.handle::<intents::$intent>(async move |$args| {
                    let $own = &module;
                    $reply
                })?;
            }};
        }
        on!(GitWatch, |own, args| own.watch(args.viewer, args.on));
        on!(GitSelect, |own, args| own.select(&args.id).await);
        on!(GitRepositoryAdd, |own, args| own.add(&args.path).await);
        on!(GitRepositoryRemove, |own, args| own.remove(&args.id).await);
        on!(GitGithubRepositories, |own, args| own.git_hub_repositories(args.refresh == Some(true)).await);
        on!(GitClonePreview, |own, args| own.preview_clone(&args).await);
        on!(GitClone, |own, args| {
            let own = own.clone();
            rt::start(async move { own.clone_from(&args).await }).wait().await
        });
        on!(GitInclude, |own, args| own.current()?.include(args.paths, args.include).await);
        on!(GitIncludeLines, |own, args| own.current()?.include_lines(args.path, args.version, args.lines, args.include).await);
        on!(GitDiff, |own, args| own.current()?.diff(&args).await);
        on!(GitCommit, |own, args| own.current()?.commit(args).await);
        on!(GitCoAuthors, |own, args| own.current()?.co_author_candidates(args.query.as_deref().unwrap_or_default()).await);
        on!(GitUndoCommit, |own, _| own.current()?.undo_commit().await);
        on!(GitDiscard, |own, args| own.current()?.discard(args.paths).await);
        on!(GitDiscardLines, |own, args| own.current()?.discard_lines(args.path, args.version, args.lines).await);
        on!(GitIgnore, |own, args| own.current()?.ignore(args.path).await);
        on!(GitFetch, |own, _| own.current()?.fetch(false).await);
        on!(GitPull, |own, _| own.current()?.pull().await);
        on!(GitPush, |own, args| own.current()?.push(args.force == Some(true)).await);
        on!(GitBranches, |own, args| own.current()?.branches(args.filter.as_deref().unwrap_or_default()).await);
        on!(GitCheckout, |own, args| own.checkout(args).await);
        on!(GitBranchCreate, |own, args| own.current()?.create_branch(args).await);
        on!(GitBranchRename, |own, args| own.current()?.rename_branch(args.name, args.next).await);
        on!(GitBranchDelete, |own, args| own.current()?.delete_branch(args.name, args.remote == Some(true)).await);
        on!(GitMerge, |own, args| own.current()?.merge(args.branch, args.remote == Some(true)).await);
        on!(GitConflictResolve, |own, args| own.current()?.resolve_conflict(args.path, args.side).await);
        on!(GitConflictContinue, |own, _| own.current()?.continue_conflict().await);
        on!(GitConflictAbort, |own, _| own.current()?.abort_conflict().await);
        on!(GitStash, |own, _| own.current()?.stash().await);
        on!(GitStashRestore, |own, _| own.current()?.restore_stash().await);
        on!(GitStashDrop, |own, _| own.current()?.drop_stash().await);
        on!(GitHistory, |own, args| own.current()?.history(args.skip.unwrap_or(0)).await);
        on!(GitCommitDetail, |own, args| own.current()?.commit_detail(&args.sha).await);
        on!(GitCommitRange, |own, args| own.current()?.commit_range(&args.shas).await);
        on!(GitRevert, |own, args| own.current()?.revert(args.sha).await);
        on!(GitReset, |own, args| own.current()?.reset(args.sha).await);
        on!(GitCheckoutCommit, |own, args| own.current()?.checkout_commit(args.sha).await);
        on!(GitCherryPick, |own, args| own.current()?.cherry_pick(args).await);
        on!(GitReorder, |own, args| own.current()?.reorder(args).await);
        on!(GitSquashMessage, |own, args| own.current()?.squash_message(&args.shas, &args.onto).await);
        on!(GitSquash, |own, args| own.current()?.squash(args).await);
        on!(GitTagCreate, |own, args| own.current()?.create_tag(args.name, args.sha).await);
        on!(GitTagDelete, |own, args| own.current()?.delete_tag(args.name).await);
        on!(GitWorktreeSwitch, |own, args| own.switch_worktree(&args.path).await);
        on!(GitWorktreePreview, |own, args| own.current()?.preview_worktree(&args).await);
        on!(GitWorktreeAdd, |own, args| own.add_worktree(args).await);
        on!(GitWorktreeRemove, |own, args| own.remove_worktree(args.path, args.force == Some(true)).await);
        on!(GitWorktreeMove, |own, args| own.move_worktree(args.path, &args.name).await);
        on!(GitWorktreePrune, |own, _| own.current()?.prune_worktrees().await);
        on!(GitCleanup, |own, _| own.current()?.cleanup().await);
        on!(GitCleanupBranches, |own, args| own.current()?.delete_branches(args).await);
        on!(GitCleanupStashes, |own, args| own.current()?.drop_stashes(args.shas).await);
        on!(GitPullAll, |own, _| {
            let own = own.clone();
            rt::start(async move { own.pull_all().await }).wait().await
        });
        Ok(())
    }

    fn selected_item(&self) -> Option<GitRepositoryItem> {
        let selected = self.selected_id.borrow().clone()?;
        self.list.items().iter().find(|item| item.id == selected).cloned()
    }

    fn root_of(&self, id: &str) -> Result<String> {
        Ok(self.list.worktree(id)?.unwrap_or_else(|| id.to_owned()))
    }

    fn resolve(self: &Rc<Self>) -> LocalFuture<Result<()>> {
        let previous = self.resolving.borrow().clone();
        let own = self.clone();
        let run = rt::start(async move {
            previous.ended().await;
            own.read_list().await
        });
        self.resolving.replace(run.clone());
        boxed(run.wait())
    }

    async fn read_list(self: &Rc<Self>) -> Result<()> {
        self.list.resolve().await?;
        let items = self.list.items();
        if self.selected_item().is_none() {
            let first = || items.iter().find(|item| !item.missing).or(items.first()).map(|item| item.id.clone());
            let selected = self.list.last_opened()?.or_else(first);
            self.selected_id.replace(selected);
        }
        let mut roots: IndexSet<String> = IndexSet::new();
        for item in items.iter() {
            roots.insert(item.id.clone());
            roots.insert(self.root_of(&item.id)?);
        }
        self.repositories.borrow_mut().retain(|root, _| roots.contains(root));
        self.publish()?;
        if !self.watchers.borrow().is_empty() {
            self.refresh_selected()?;
        }
        Ok(())
    }

    fn refresh_selected(self: &Rc<Self>) -> Result<()> {
        if let Some(repository) = self.selected()? {
            drop(repository.refresh());
        }
        Ok(())
    }

    async fn select(self: &Rc<Self>, id: &str) -> Result<()> {
        if !self.list.items().iter().any(|item| item.id == id) {
            return Err(Error::msg(t!("This repository isn't in the list.")));
        }
        self.selected_id.replace(Some(id.to_owned()));
        self.list.opened(id, (self.now)())?;
        self.publish()?;
        if let Some(repository) = self.selected()? {
            repository.refresh().await?;
        }
        self.maybe_auto_fetch()
    }

    async fn add(self: &Rc<Self>, path: &str) -> Result<()> {
        let id = self.list.add(path).await?;
        self.resolve().await?;
        self.select(&id).await
    }

    async fn remove(self: &Rc<Self>, id: &str) -> Result<()> {
        self.list.remove(id)?;
        self.selected_id.borrow_mut().take_if(|selected| selected == id);
        self.resolve().await
    }

    async fn git_hub_repositories(&self, refresh: bool) -> Result<GitHubRepositoriesValue> {
        let list = self.git_hub.list(refresh).wait().await;
        Ok(GitHubRepositoriesValue {
            groups: git_hub_groups(&list.rows, list.login.as_deref(), &self.list.by_git_hub()),
            login: list.login.clone(),
            error: list.error.clone(),
        })
    }

    fn clone_parent_for(&self, parent: Option<&str>) -> String {
        if let Some(parent) = parent {
            return sys::resolve(&[&self.home, &self.list.expand(parent)]);
        }
        if let Some(parent) = &*self.clone_parent.borrow() {
            return parent.clone();
        }
        if let Some(listed) = self.list.items().iter().find(|item| !item.missing) {
            return sys::dirname(&listed.id);
        }
        let documents = sys::join(&[&self.home, "Documents", "GitHub"]);
        if sys::exists(&documents) { documents } else { self.home.clone() }
    }

    async fn plan_clone(&self, args: &GitCloneArgs) -> (ClonePlan, String) {
        let parent = self.clone_parent_for(args.parent.as_deref());
        let protocol = self.git_hub.protocol().await;
        let input = ClonePlanInput {
            input: &args.url,
            parent: &parent,
            protocol,
            home: &self.home,
            listed: &self.list.by_git_hub(),
            cloning: &|path| self.cloning.borrow().contains_key(path),
        };
        (plan_clone(&self.git, input).await, parent)
    }

    async fn preview_clone(&self, args: &GitCloneArgs) -> Result<protocol::GitClonePreview> {
        let (plan, parent) = self.plan_clone(args).await;
        let path = plan.path().to_owned();
        let location = self.list.shorten(&path);
        let (hint, confirm_label, blocked) = match plan {
            ClonePlan::Blocked { blocked, .. } => (String::new(), t!("Clone"), Some(blocked)),
            ClonePlan::Open { hint, .. } => (hint, t!("Open"), None),
            ClonePlan::Add { hint, .. } => (hint, t!("Add to list"), None),
            ClonePlan::Clone { hint, .. } => (hint, t!("Clone"), None),
        };
        Ok(protocol::GitClonePreview { parent, path, location, hint, confirm_label, blocked })
    }

    async fn clone_from(self: &Rc<Self>, args: &GitCloneArgs) -> Result<()> {
        let (plan, parent) = self.plan_clone(args).await;
        let (path, url) = match plan {
            ClonePlan::Blocked { blocked, .. } => return Err(Error::msg(blocked)),
            ClonePlan::Open { id, .. } => return self.select(&id).await,
            ClonePlan::Add { path, .. } => return self.add(&path).await,
            ClonePlan::Clone { path, url, .. } => (path, url),
        };
        let item = GitCloningItem { name: sys::basename(&path), location: self.list.shorten(&path) };
        self.cloning.borrow_mut().insert(path.clone(), item);
        self.publish()?;
        let cloned = self.clone_into(&url, &path, parent).await;
        self.cloning.borrow_mut().shift_remove(&path);
        self.publish()?;
        cloned
    }

    async fn clone_into(self: &Rc<Self>, url: &str, path: &str, parent: String) -> Result<()> {
        sys::mkdir_all(&parent)?;
        clone_repository(&self.git, url, path, &parent).await?;
        self.clone_parent.replace(Some(parent));
        self.add(path).await
    }

    fn selected(self: &Rc<Self>) -> Result<Option<Rc<GitRepository>>> {
        let Some(item) = self.selected_item().filter(|item| !item.missing) else { return Ok(None) };
        Ok(Some(self.repository_at(&self.root_of(&item.id)?)))
    }

    fn repository_at(self: &Rc<Self>, root: &str) -> Rc<GitRepository> {
        if let Some(repository) = self.repositories.borrow().get(root) {
            return repository.clone();
        }
        let (locking, changing) = (Rc::downgrade(self), Rc::downgrade(self));
        let repository = GitRepository::new(RepositoryInit {
            root: root.to_owned(),
            git: self.git.clone(),
            move_to_trash: self.move_to_trash.clone(),
            now: Some(self.now.clone()),
            home: Some(self.home.clone()),
            worktree_lock: Some(Rc::new(move |path| locking.upgrade()?.worktree_lock(path))),
            on_change: Rc::new(move || {
                if let Some(module) = changing.upgrade() {
                    let _ = module.publish();
                }
            }),
        });
        self.repositories.borrow_mut().insert(root.to_owned(), repository.clone());
        repository
    }

    fn worktree_lock(&self, path: &str) -> Option<String> {
        self.host.upgrade()?.module::<dyn SessionsSeam>(SESSIONS_MODULE)?.worktree_open_in(path)
    }

    fn current(self: &Rc<Self>) -> Result<Rc<GitRepository>> {
        self.selected()?
            .ok_or_else(|| Error::msg(if self.list.items().is_empty() { t!("Add a repository first.") } else { t!("Couldn't open the repository.") }))
    }

    fn publish(&self) -> Result<()> {
        let Some(host) = self.host.upgrade() else { return Ok(()) };
        let item = self.selected_item();
        let repository = match &item {
            None => None,
            Some(item) if item.missing => Some(missing_value(item)),
            Some(item) => {
                let root = self.root_of(&item.id)?;
                let repository = self.repositories.borrow().get(&root).cloned();
                repository.and_then(|repository| repository.value(&root, &item.name))
            }
        };
        let cloning: Vec<GitCloningItem> = self.cloning.borrow().values().cloned().collect();
        host.publish_topic::<topics::GitState>(&GitStateValue {
            repositories: self.list.items().to_vec(),
            selected_id: item.map(|item| item.id),
            repository,
            cloning: (!cloning.is_empty()).then_some(cloning),
            pull_all: self.pulling.borrow().clone(),
        });
        Ok(())
    }

    async fn pull_all(self: &Rc<Self>) -> Result<GitPullAllValue> {
        if self.pulling.borrow().is_some() {
            return Err(Error::msg(t!("Already pulling all repositories. Try again when it's done.")));
        }
        let items = self.list.items();
        if items.is_empty() {
            return Err(Error::msg(t!("Add a repository first.")));
        }
        let waiting = |item| row(item, SyncResult { status: GitPullAllStatus::Waiting, label: t!("Waiting"), detail: None });
        let rows = RefCell::new(items.iter().map(waiting).collect::<Vec<GitPullAllRow>>());
        let pulled = self.pull_rows(&items, &rows).await;
        self.pulling.replace(None);
        self.publish()?;
        pulled?;
        Ok(pull_all_value(&rows.borrow(), false))
    }

    async fn pull_rows(self: &Rc<Self>, items: &[GitRepositoryItem], rows: &RefCell<Vec<GitPullAllRow>>) -> Result<()> {
        let update = || {
            self.pulling.replace(Some(pull_all_value(&rows.borrow(), true)));
            self.publish()
        };
        let show = |index: usize, result: SyncResult| {
            rows.borrow_mut()[index] = row(&items[index], result);
            update()
        };
        update()?;
        let next = Cell::new(0);
        let lane = async || -> Result<()> {
            loop {
                let index = next.replace(next.get() + 1);
                let Some(item) = items.get(index) else { return Ok(()) };
                show(index, SyncResult { status: GitPullAllStatus::Running, label: t!("Pulling…"), detail: None })?;
                let result = if item.missing {
                    let detail = t!("The folder is missing or isn't a Git repository.");
                    SyncResult { status: GitPullAllStatus::Skipped, label: t!("Skipped"), detail: Some(detail) }
                } else {
                    self.repository_at(&self.root_of(&item.id)?).sync().await.unwrap_or_else(|error| SyncResult {
                        status: GitPullAllStatus::Failed,
                        label: tc!("git", "Failed"),
                        detail: Some(error_message(error)),
                    })
                };
                show(index, result)?;
            }
        };
        try_join_all((0..PULL_ALL_LANES.min(items.len())).map(|_| lane())).await.map(drop)
    }

    async fn switch_worktree(self: &Rc<Self>, path: &str) -> Result<()> {
        let item = self.selected_item();
        let entry = self.current()?.worktrees().into_iter().find(|candidate| candidate.path == path);
        let Some((item, entry)) = item.zip(entry) else {
            return Err(Error::msg(t!("That isn't a worktree of this repository. Refresh the list.")));
        };
        if entry.prunable || !sys::exists(path) {
            return Err(Error::msg(t!("This worktree's folder is gone. Remove it from the list with [Clean up].")));
        }
        self.list.set_worktree(&item.id, (!entry.main).then_some(path))?;
        self.publish()?;
        match self.selected()? {
            Some(repository) => repository.refresh().await,
            None => Ok(()),
        }
    }

    async fn add_worktree(self: &Rc<Self>, args: GitAddWorktreeArgs) -> Result<()> {
        let path = self.current()?.add_worktree(args).await?;
        self.switch_worktree(&path).await
    }

    async fn remove_worktree(self: &Rc<Self>, path: String, force: bool) -> Result<()> {
        let mut repository = self.current()?;
        if repository.root == path {
            let main = repository.main_root();
            if main == path {
                return Err(Error::msg(t!("The main worktree can't be removed.")));
            }
            if let Some(locked) = self.worktree_lock(&path) {
                return Err(Error::msg(locked));
            }
            self.switch_worktree(&main).await?;
            repository = self.current()?;
        }
        repository.remove_worktree(path.clone(), force).await?;
        self.repositories.borrow_mut().shift_remove(&path);
        Ok(())
    }

    async fn move_worktree(self: &Rc<Self>, path: String, name: &str) -> Result<()> {
        let repository = self.current()?;
        let current = repository.root == path;
        let runner = if current { self.repository_at(&repository.main_root()) } else { repository };
        if current {
            runner.refresh().await?;
        }
        let next = runner.move_worktree(path.clone(), name).await?;
        self.repositories.borrow_mut().shift_remove(&path);
        if current {
            self.switch_worktree(&next).await?;
        }
        Ok(())
    }

    async fn checkout(self: &Rc<Self>, args: GitCheckoutArgs) -> Result<()> {
        let repository = self.current()?;
        let elsewhere = repository
            .worktrees()
            .into_iter()
            .find(|entry| args.remote != Some(true) && entry.branch.as_ref() == Some(&args.branch) && entry.path != repository.root && !entry.prunable);
        match elsewhere {
            Some(elsewhere) => self.switch_worktree(&elsewhere.path).await,
            None => repository.checkout(args).await,
        }
    }

    fn watch(self: &Rc<Self>, viewer: String, on: bool) -> Result<()> {
        if on {
            self.watchers.borrow_mut().insert(viewer);
        } else {
            self.watchers.borrow_mut().shift_remove(&viewer);
        }
        if self.watchers.borrow().is_empty() {
            self.stop_polling();
            return Ok(());
        }
        if self.timer.borrow().is_none() {
            let own = Rc::downgrade(self);
            let timer = rt::set_interval(self.poll_ms, move || {
                if let Some(module) = own.upgrade() {
                    let _ = module.tick();
                }
            });
            self.timer.replace(Some(timer));
        }
        if on {
            self.refresh_selected()?;
            self.maybe_auto_fetch()?;
        }
        Ok(())
    }

    fn stop_polling(&self) {
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
    }

    fn tick(self: &Rc<Self>) -> Result<()> {
        let Some(repository) = self.selected()?.filter(|repository| repository.idle()) else { return Ok(()) };
        drop(repository.refresh());
        self.maybe_auto_fetch()
    }

    fn maybe_auto_fetch(self: &Rc<Self>) -> Result<()> {
        if self.auto_fetch_ms <= 0 {
            return Ok(());
        }
        let Some(repository) = self.selected()?.filter(|repository| repository.has_remote() && repository.idle()) else { return Ok(()) };
        let now = (self.now)();
        let tried = self.auto_fetch_tried.borrow().get(&repository.root).copied().unwrap_or(0);
        if now - repository.fetched_at().unwrap_or(0).max(tried) < self.auto_fetch_ms {
            return Ok(());
        }
        self.auto_fetch_tried.borrow_mut().insert(repository.root.clone(), now);
        drop(repository.fetch(true));
        Ok(())
    }
}

impl AppModule for GitModule {
    fn name(&self) -> &str {
        GIT_MODULE
    }

    fn assembled(self: Rc<Self>, _base: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.resolve()
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        rt::ready(self.publish())
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.stop_polling();
        rt::ready(Ok(()))
    }
}

fn row(item: &GitRepositoryItem, result: SyncResult) -> GitPullAllRow {
    GitPullAllRow {
        id: item.id.clone(),
        name: item.name.clone(),
        location: item.location.clone(),
        status: result.status,
        label: result.label,
        detail: result.detail,
    }
}

fn missing_value(item: &GitRepositoryItem) -> GitRepositoryValue {
    let error = t!("The folder is missing or isn't a Git repository. Restore the folder or remove it from the list.");
    blank_value(&item.id, &item.name, error)
}
