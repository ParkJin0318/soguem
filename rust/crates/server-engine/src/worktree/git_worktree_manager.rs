use std::rc::Rc;

use jskit::Result;
use shared_base::t;

pub use server_data::{ProcessError, ProcessErrorKind, ProcessResult, ProcessRunOptions, ProcessRunning, ShellProcessRunner};
use server_data::{succeeded, sys};

#[derive(Clone, Default)]
pub struct GitWorktreeManagerInit {
    pub repo_root: String,
    pub worktrees_root: String,
    pub runner: Option<Rc<dyn ProcessRunning>>,
}

#[derive(Clone)]
pub struct GitWorktreeManager {
    pub repo_root: String,
    pub worktrees_root: String,
    runner: Rc<dyn ProcessRunning>,
}

impl GitWorktreeManager {
    pub fn new(init: GitWorktreeManagerInit) -> Self {
        GitWorktreeManager {
            repo_root: init.repo_root,
            worktrees_root: init.worktrees_root,
            runner: init.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner)),
        }
    }

    pub async fn prepare_at(&self, directory_name: &str, reference: &str) -> Result<String> {
        sys::mkdir_all(&self.worktrees_root)?;
        let path = sys::join(&[&self.worktrees_root, directory_name]);
        if sys::exists(&path) {
            return Ok(path);
        }
        let added = self.worktree(&["add", "--detach", &path, reference], 300.0).await?;
        if !succeeded(&added) {
            return Err(launch_failed(t!("git worktree add failed: {stderr}", stderr = added.stderr)));
        }
        Ok(path)
    }

    pub async fn remove(&self, worktree_path: &str) -> Result<()> {
        let removed = self.worktree(&["remove", "--force", worktree_path], 120.0).await?;
        if !succeeded(&removed) {
            return Err(launch_failed(t!("git worktree remove failed: {stderr}", stderr = removed.stderr)));
        }
        Ok(())
    }

    async fn worktree(&self, args: &[&str], timeout: f64) -> Result<ProcessResult> {
        let args = [&["-C", &self.repo_root, "worktree"], args].concat();
        self.runner.run("git", &args, ProcessRunOptions { timeout: Some(timeout), ..Default::default() }).await
    }
}

fn launch_failed(message: String) -> jskit::Error {
    ProcessError::new(ProcessErrorKind::LaunchFailed, message, None).into()
}
