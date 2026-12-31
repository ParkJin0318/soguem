use jskit::regex::RegexExt;
use jskit::{re, text};

use crate::sys::{dirname, is_absolute, join, read_text, resolve, stat};

const WORKTREE_MARK: &str = "/.git/worktrees/";

struct DotGit {
    path: String,
    directory: bool,
    checkout: String,
}

pub fn main_repository_root(directory: &str) -> Option<String> {
    let found = find_dot_git(directory)?;
    if found.directory {
        return Some(found.checkout);
    }
    Some(worktree_origin(&found.path, &found.checkout).unwrap_or(found.checkout))
}

pub fn current_branch(directory: &str) -> Option<String> {
    let found = find_dot_git(directory)?;
    branch_of(&if found.directory { found.path } else { worktree_git_dir(&found.path, &found.checkout)? })
}

fn find_dot_git(directory: &str) -> Option<DotGit> {
    let mut current = resolve(&[directory]);
    loop {
        let path = join(&[&current, ".git"]);
        if let Ok(entry) = stat(&path)
            && (entry.is_dir() || entry.is_file())
        {
            return Some(DotGit { path, directory: entry.is_dir(), checkout: current });
        }
        let parent = dirname(&current);
        if parent == current {
            return None;
        }
        current = parent;
    }
}

fn worktree_origin(dot_git_file: &str, checkout: &str) -> Option<String> {
    let gitdir = worktree_git_dir(dot_git_file, checkout)?;
    let at = gitdir.rfind(WORKTREE_MARK)?;
    Some(gitdir[..at].to_owned())
}

fn worktree_git_dir(dot_git_file: &str, checkout: &str) -> Option<String> {
    let raw = re!(r"(?m)^gitdir:\s*(.+)$").group(&read_text(dot_git_file).ok()?, 1)?;
    let raw = text::trim(&raw);
    if raw.is_empty() {
        return None;
    }
    Some(if is_absolute(raw) { raw.to_owned() } else { resolve(&[checkout, raw]) })
}

fn branch_of(git_dir: &str) -> Option<String> {
    let head = read_text(&join(&[git_dir, "HEAD"])).ok()?;
    re!(r"^ref:\s*refs/heads/(.+)$").group(text::trim(&head), 1)
}
