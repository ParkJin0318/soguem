use std::os::unix::fs::MetadataExt;
use std::rc::Rc;

use futures::future::{join4, join5};
use indexmap::IndexMap;
use jskit::{Result, json, num, rt, text};
use serde::Serialize;
use server_data::sys;
use shared_base::t;
use shared_protocol::{GitConflictKind, GitStashFile};

use crate::branches::split_remote_branch;
use crate::git_runner::{GitAt, acting};
use crate::log::{LogCommit, Person, parse_ident, parse_raw_numstat, read_commits};
use crate::status::{StatusEntry, StatusSnapshot, parse_status, status_label};
use crate::worktrees::{WorktreeEntry, parse_worktrees};

pub type OperationKind = GitConflictKind;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Operation {
    pub kind: OperationKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theirs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashEntry {
    pub name: String,
    pub sha: String,
    pub branch: String,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub status: StatusSnapshot,
    pub marks: IndexMap<String, String>,
    pub operation: Option<Operation>,
    pub markers: IndexMap<String, i64>,
    pub stash: Option<StashEntry>,
    pub stash_files: Vec<GitStashFile>,
    pub remotes: Vec<String>,
    pub worktrees: Vec<WorktreeEntry>,
    pub fetched_at: Option<i64>,
    pub head: Option<Rc<LogCommit>>,
    pub head_pushed: bool,
    pub author: Option<Person>,
    pub git_dir: String,
    pub fetch_head: Option<String>,
    pub stamp: String,
}

const MARKER_BYTES: u64 = 5 * 1024 * 1024;
const MARKED_FILES: usize = 2_000;

fn modified_ms(stats: &std::fs::Metadata) -> f64 {
    stats.mtime() as f64 * 1000.0 + stats.mtime_nsec() as f64 / 1_000_000.0
}

fn mark(path: &str) -> String {
    sys::stat(path).map_or_else(|_| "-".to_owned(), |stats| format!("{}:{}", stats.len(), num::round(modified_ms(&stats))))
}

pub async fn read_snapshot(git: &GitAt, previous: Option<&Snapshot>) -> Result<Snapshot> {
    let known_fetch_head = previous.and_then(|before| before.fetch_head.clone());
    let (raw, remote_names, fetch_head, worktrees, ident) = join5(
        git.run(
            &["--no-optional-locks", "status", "--untracked-files=all", "--branch", "--porcelain=2", "-z"],
            acting(t!("Couldn't read the repository status")),
        ),
        git.optional(&["remote"]),
        async {
            match known_fetch_head {
                Some(path) => Some(path),
                None => fetch_head_path(git).await,
            }
        },
        read_worktrees(git),
        git.optional(&["var", "GIT_AUTHOR_IDENT"]),
    )
    .await;
    let raw = raw?;
    let status = parse_status(&raw);
    let git_dir = match previous {
        Some(before) => before.git_dir.clone(),
        None => text::trim(&git.run(&["rev-parse", "--absolute-git-dir"], Default::default()).await?).to_owned(),
    };
    let marked: Vec<(String, String)> =
        status.entries.iter().take(MARKED_FILES).map(|entry| (entry.path.clone(), sys::join(&[&git.root, &entry.path]))).collect();
    let marks: IndexMap<String, String> = rt::blocking(move || marked.into_iter().map(|(path, full)| (path, mark(&full))).collect()).await?;
    let operation = read_operation(git, Some(&git_dir)).await;
    let conflicted: Vec<(String, String, String)> = status
        .entries
        .iter()
        .filter(|entry| entry.status == shared_protocol::GitFileStatus::Conflicted)
        .map(|entry: &StatusEntry| (entry.path.clone(), sys::join(&[&git.root, &entry.path]), entry.code.clone()))
        .collect();
    let markers: IndexMap<String, i64> = if conflicted.is_empty() {
        IndexMap::new()
    } else {
        rt::blocking(move || conflicted.into_iter().filter_map(|(path, full, code)| Some((path, count_markers(&full, &code)?))).collect()).await?
    };
    let remotes: Vec<String> = remote_names.as_deref().unwrap_or("").split('\n').map(text::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect();
    let oid = status.oid.as_deref();
    let branch = status.branch.as_deref();
    let (fetched_at, head, head_pushed, stash) = join4(
        async { fetch_head.as_deref().and_then(|path| sys::stat(path).ok()).map(|stats| modified_ms(&stats).floor() as i64) },
        async {
            let oid = oid?;
            match previous.and_then(|before| before.head.as_ref()).filter(|head| head.sha == oid) {
                Some(head) => Some(head.clone()),
                None => read_commits(git, &["-1", oid]).await.into_iter().next().map(Rc::new),
            }
        },
        async {
            match oid {
                Some(oid) if !remotes.is_empty() => {
                    let output = git.optional(&["rev-list", "-n", "1", oid, "--not", "--remotes"]).await;
                    output.is_some_and(|output| text::trim(&output).is_empty())
                }
                _ => false,
            }
        },
        async {
            let branch = branch?;
            read_stashes(git).await.into_iter().find(|entry| entry.branch == branch)
        },
    )
    .await;
    let stash_files = match &stash {
        None => Vec::new(),
        Some(stash) => match previous.filter(|before| before.stash.as_ref().is_some_and(|known| known.sha == stash.sha)) {
            Some(before) => before.stash_files.clone(),
            None => read_stash_files(git, &stash.sha).await,
        },
    };
    let author = parse_ident(ident.as_deref().unwrap_or(""));
    let pairs = |parts: Vec<String>| parts.join(";");
    let stamp = crate::wyhash::hash_text(
        &[
            raw,
            pairs(marks.iter().map(|(path, mark)| format!("{path},{mark}")).collect()),
            json::stringify(&operation),
            pairs(markers.iter().map(|(path, count)| format!("{path},{count}")).collect()),
            stash.as_ref().map(|stash| stash.sha.clone()).unwrap_or_default(),
        ]
        .join("\0"),
    );
    Ok(Snapshot {
        status,
        marks,
        operation,
        markers,
        stash,
        stash_files,
        remotes,
        worktrees,
        fetched_at,
        head,
        head_pushed,
        author,
        git_dir,
        fetch_head,
        stamp,
    })
}

pub async fn read_operation(git: &GitAt, git_dir: Option<&str>) -> Option<Operation> {
    let git_dir = git_dir?;
    let has = |name: &str| sys::exists(&sys::join(&[git_dir, name]));
    let read = |name: &str| text::trim(&sys::read_text(&sys::join(&[git_dir, name])).unwrap_or_default()).to_owned();
    let short = |name: &str| Some(text::slice(&read(name), 0, 7).to_owned());
    if has("rebase-merge") || has("rebase-apply") {
        let mut onto = read("rebase-merge/onto");
        if onto.is_empty() {
            onto = read("rebase-apply/onto");
        }
        let name = if onto.is_empty() { None } else { git.optional(&["name-rev", "--name-only", "--no-undefined", &onto]).await };
        let theirs = name.as_deref().map(text::trim).filter(|name| !name.is_empty());
        return Some(Operation { kind: OperationKind::Rebase, theirs: theirs.map(|name| name.strip_prefix("remotes/").unwrap_or(name).to_owned()) });
    }
    if has("MERGE_HEAD") {
        let message = read("MERGE_MSG");
        let found = js!(r"^Merge (?:remote-tracking )?branch '([^']+)'").captures(&message).ok().flatten();
        return Some(Operation { kind: OperationKind::Merge, theirs: found.map(|found| found[1].to_owned()) });
    }
    if has("CHERRY_PICK_HEAD") {
        return Some(Operation { kind: OperationKind::CherryPick, theirs: short("CHERRY_PICK_HEAD") });
    }
    if has("REVERT_HEAD") {
        return Some(Operation { kind: OperationKind::Revert, theirs: short("REVERT_HEAD") });
    }
    None
}

pub async fn read_stashes(git: &GitAt) -> Vec<StashEntry> {
    let Some(output) = git.optional(&["log", "-g", "-z", "--format=%gD%x00%H%x00%gs", "refs/stash", "--"]).await else {
        return Vec::new();
    };
    let records: Vec<&str> = output.split('\0').collect();
    records
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|record| {
            let name = text::trim(record[0]);
            let found = js!(r"!!GitHub_Desktop<(.+)>$").captures(text::trim(record[2])).ok()??;
            (!name.is_empty()).then(|| StashEntry { name: name.to_owned(), sha: text::trim(record[1]).to_owned(), branch: found[1].to_owned() })
        })
        .collect()
}

async fn fetch_head_path(git: &GitAt) -> Option<String> {
    let output = git.optional(&["rev-parse", "--git-path", "FETCH_HEAD"]).await?;
    let path = text::trim(&output);
    if path.is_empty() {
        return None;
    }
    Some(if sys::is_absolute(path) { path.to_owned() } else { sys::join(&[&git.root, path]) })
}

async fn read_stash_files(git: &GitAt, sha: &str) -> Vec<GitStashFile> {
    let output = git.optional(&["log", sha, "-m", "-1", "--first-parent", "--raw", "--numstat", "-z", "--format=format:", "--"]).await;
    parse_raw_numstat(output.as_deref().unwrap_or(""))
        .into_iter()
        .map(|file| GitStashFile { path: file.path, status_label: status_label(file.status) })
        .collect()
}

async fn read_worktrees(git: &GitAt) -> Vec<WorktreeEntry> {
    let output = git.optional(&["worktree", "list", "--porcelain", "-z"]).await;
    let entries = parse_worktrees(output.as_deref().unwrap_or(""));
    entries
        .into_iter()
        .filter(|entry| !entry.bare)
        .map(|entry| {
            let path = if entry.prunable { None } else { sys::real_path(&entry.path).ok() };
            WorktreeEntry { path: path.unwrap_or_else(|| entry.path.clone()), ..entry }
        })
        .collect()
}

fn count_markers(path: &str, code: &str) -> Option<i64> {
    if matches!(code, "DD" | "UD" | "DU") {
        return None;
    }
    if sys::stat(path).ok()?.len() > MARKER_BYTES {
        return None;
    }
    let content = sys::read_text(path).ok()?;
    Some(content.split('\n').filter(|line| line.starts_with("<<<<<<< ")).count() as i64)
}

pub fn push_remote(snapshot: &Snapshot) -> Option<String> {
    let upstream = snapshot.status.upstream.as_deref().and_then(split_remote_branch);
    if let Some(upstream) = upstream.filter(|upstream| snapshot.remotes.contains(&upstream.remote)) {
        return Some(upstream.remote);
    }
    snapshot.remotes.iter().find(|name| *name == "origin").or_else(|| snapshot.remotes.first()).cloned()
}
