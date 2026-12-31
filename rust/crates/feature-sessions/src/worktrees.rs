use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::{Result, bail, num};
use serde::{Deserialize, Serialize};
use server_data::sys::{basename, exists, join};
use server_data::{EntityKind, LocalStore, ProcessRunning, ShellProcessRunner, git_text};
use server_engine::{GitWorktreeManager, GitWorktreeManagerInit, exclude_worktree_folder, seed_worktree};
use shared_base::{last_path_component, new_id, now, t};
use shared_session::{TerminalLaunchTarget, TerminalLaunchTargetKind};
use zodlite::{Schema, object, shape, string};

static SESSION_WORKTREE: LazyLock<Schema> = LazyLock::new(|| {
    object(shape! {
        "id": string(),
        "repoRoot": string(),
        "source": string(),
        "baseCommit": string().optional(),
        "createdAt": string().optional(),
    })
});

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorktree {
    pub id: String,
    pub repo_root: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedWorktree {
    pub worktree: SessionWorktree,
    pub cwd: String,
}

pub fn inside_directory(directory: &str, root: &str) -> bool {
    directory.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub struct SessionWorktrees {
    store: Rc<LocalStore>,
    runner: Rc<dyn ProcessRunning>,
    root: Option<String>,
    known: RefCell<IndexMap<String, SessionWorktree>>,
    inherited: RefCell<Vec<SessionWorktree>>,
}

impl SessionWorktrees {
    pub fn new(store: Rc<LocalStore>, root: Option<String>) -> Result<Rc<Self>> {
        let inherited: Vec<SessionWorktree> = store.fetch_all(EntityKind::SessionWorktree, &SESSION_WORKTREE, None)?;
        Ok(Rc::new(SessionWorktrees {
            store,
            runner: Rc::new(ShellProcessRunner),
            root,
            known: RefCell::new(inherited.iter().map(|worktree| (worktree.id.clone(), worktree.clone())).collect()),
            inherited: RefCell::new(inherited),
        }))
    }

    pub fn list(&self) -> Vec<SessionWorktree> {
        self.known.borrow().values().cloned().collect()
    }

    pub fn owning(&self, directory: &str) -> Option<SessionWorktree> {
        self.known.borrow().values().find(|worktree| inside_directory(directory, &worktree.id)).cloned()
    }

    pub fn target_at(&self, directory: &str) -> TerminalLaunchTarget {
        let directory = directory.to_owned();
        match self.owning(&directory) {
            None => {
                TerminalLaunchTarget { kind: TerminalLaunchTargetKind::Repo, label: last_path_component(&directory).to_owned(), directory, worktree_of: None }
            }
            Some(worktree) => TerminalLaunchTarget {
                kind: TerminalLaunchTargetKind::Worktree,
                label: format!("{} · worktree", last_path_component(&worktree.source)),
                directory,
                worktree_of: Some(worktree.source),
            },
        }
    }

    pub async fn create(&self, directory: &str) -> Result<CreatedWorktree> {
        let probe = self.git(directory, &["rev-parse", "--show-toplevel", "--show-prefix"]).await.unwrap_or_default();
        let mut lines = probe.split('\n');
        let repo_root = lines.next().unwrap_or_default();
        let prefix = lines.next().unwrap_or_default().trim_end_matches('/');
        if repo_root.is_empty() {
            bail!("{}", t!("Can't create a worktree because this isn't a git repository. Turn off the worktree option and start again."));
        }
        let name = format!("{}-{}", basename(repo_root), new_id()[..6].to_lowercase());
        let path = self.manager(repo_root).prepare_at(&name, "HEAD").await?;
        if self.root.is_none() {
            exclude_worktree_folder(&*self.runner, repo_root, None).await;
        }
        seed_worktree(&*self.runner, repo_root, &path).await?;
        let base_commit = self.git(&path, &["rev-parse", "HEAD"]).await.filter(|commit| !commit.is_empty());
        let worktree =
            SessionWorktree { id: path.clone(), repo_root: repo_root.to_owned(), source: directory.to_owned(), base_commit, created_at: Some(now()) };
        self.store.upsert(EntityKind::SessionWorktree, &worktree)?;
        self.known.borrow_mut().insert(path.clone(), worktree.clone());
        let cwd = if prefix.is_empty() { path.clone() } else { join(&[&path, prefix]) };
        Ok(CreatedWorktree { worktree, cwd: if exists(&cwd) { cwd } else { path } })
    }

    pub async fn unsaved(&self, worktree: &SessionWorktree) -> Option<String> {
        if !exists(&worktree.id) {
            return None;
        }
        let status = self.git(&worktree.id, &["status", "--porcelain"]).await;
        let mut args = vec!["rev-list", "--count", "HEAD", "--not", "--branches", "--remotes"];
        args.extend(worktree.base_commit.as_deref());
        let loose = self.git(&worktree.id, &args).await;
        let (Some(status), Some(loose)) = (status, loose) else { return Some(t!("Couldn't check the worktree for changes.")) };
        let changed = if status.is_empty() { 0 } else { status.split('\n').count() as i64 };
        let commits = num::parse_int(&loose).unwrap_or(0.0) as i64;
        match (changed > 0, commits > 0) {
            (true, true) => Some(t!(
                "The worktree still has {changed, plural, one {# uncommitted change} other {# uncommitted changes}} and {commits, plural, one {# commit} other {# commits}} not on any branch.",
                changed = changed,
                commits = commits
            )),
            (true, false) => Some(t!("The worktree still has {changed, plural, one {# uncommitted change} other {# uncommitted changes}}.", changed = changed)),
            (false, true) => Some(t!("The worktree still has {commits, plural, one {# commit} other {# commits}} not on any branch.", commits = commits)),
            (false, false) => None,
        }
    }

    pub async fn remove(&self, worktree: &SessionWorktree) -> Result<()> {
        if exists(&worktree.id) {
            self.manager(&worktree.repo_root).remove(&worktree.id).await?;
        } else {
            self.git(&worktree.repo_root, &["worktree", "prune"]).await;
        }
        self.known.borrow_mut().shift_remove(&worktree.id);
        self.store.delete(EntityKind::SessionWorktree, &worktree.id)
    }

    pub async fn sweep(&self, in_use: impl Fn(&SessionWorktree) -> bool) {
        for worktree in self.inherited.take() {
            if in_use(&worktree) || self.unsaved(&worktree).await.is_some() || in_use(&worktree) {
                continue;
            }
            let _ = self.remove(&worktree).await;
        }
    }

    fn manager(&self, repo_root: &str) -> GitWorktreeManager {
        GitWorktreeManager::new(GitWorktreeManagerInit {
            repo_root: repo_root.to_owned(),
            worktrees_root: self.root.clone().unwrap_or_else(|| join(&[repo_root, ".claude", "worktrees"])),
            runner: Some(self.runner.clone()),
        })
    }

    async fn git(&self, directory: &str, args: &[&str]) -> Option<String> {
        git_text(&*self.runner, directory, args, None).await
    }
}
