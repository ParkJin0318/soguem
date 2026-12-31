use std::collections::HashSet;

use indexmap::IndexMap;
use jskit::{intl, text};
use serde::Serialize;
use shared_base::{t, to_iso};
use shared_protocol::{GitBranchGroup, GitBranchItem, GitBranchWorktree};

use crate::log::whole_number;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RefRecord {
    pub full_name: String,
    pub short_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    pub sha: String,
    pub committed_at: i64,
}

const SEPARATOR: char = '\x1f';

pub const REF_FORMAT_ARGS: [&str; 1] = ["--format=%(refname)%1f%(refname:short)%1f%(upstream:short)%1f%(objectname)%1f%(symref)%1f%(committerdate:unix)"];

pub fn parse_refs(output: &str) -> Vec<RefRecord> {
    let mut refs = Vec::new();
    for line in output.split('\n') {
        let mut parts = line.split(SEPARATOR);
        let mut part = || parts.next().unwrap_or("");
        let (full_name, short_name, upstream, sha, symref, committed) = (part(), part(), part(), part(), part(), part());
        if full_name.is_empty() || !symref.is_empty() {
            continue;
        }
        refs.push(RefRecord {
            full_name: full_name.to_owned(),
            short_name: short_name.to_owned(),
            upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
            sha: sha.to_owned(),
            committed_at: whole_number(committed),
        });
    }
    refs
}

pub fn recent_branch_names(reflog: &str, limit: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in reflog.split('\n') {
        let moving = js!(r"^checkout: moving from (?:refs\/heads\/)?(.+?) to (?:refs\/heads\/)?(.+?)$");
        let Some(Some(found)) = moving.captures(text::trim(line)).ok() else { continue };
        for name in [&found[2], &found[1]] {
            let commit = (7..=40).contains(&name.len()) && name.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
            if commit || names.iter().any(|known| known == name) {
                continue;
            }
            names.push(name.to_owned());
            if names.len() >= limit {
                return names;
            }
        }
    }
    names
}

#[derive(Clone, Debug, Default)]
pub struct BranchListInput {
    pub refs: Vec<RefRecord>,
    pub current: Option<String>,
    pub default_branch: Option<String>,
    pub recent: Vec<String>,
    pub filter: String,
    pub worktrees: Option<IndexMap<String, GitBranchWorktree>>,
}

const RECENT_LIMIT: usize = 5;

pub fn branch_groups(input: &BranchListInput) -> Vec<GitBranchGroup> {
    let current = input.current.as_deref();
    let local: Vec<&RefRecord> = input.refs.iter().filter(|record| record.full_name.starts_with("refs/heads/")).collect();
    let local_names: HashSet<&str> = local.iter().map(|record| record.short_name.as_str()).collect();
    let mut items: Vec<GitBranchItem> = local
        .iter()
        .map(|record| GitBranchItem {
            worktree: input.worktrees.as_ref().and_then(|worktrees| worktrees.get(&record.short_name)).cloned(),
            ..item(&record.short_name, false, record, current)
        })
        .collect();
    let tracked: HashSet<&str> = local.iter().filter_map(|record| record.upstream.as_deref()).collect();
    let mut remote_names: HashSet<&str> = HashSet::new();
    for record in &input.refs {
        if !record.full_name.starts_with("refs/remotes/") || tracked.contains(record.short_name.as_str()) {
            continue;
        }
        let name = record.short_name.split_once('/').map_or(record.short_name.as_str(), |(_, name)| name);
        if local_names.contains(name) || !remote_names.insert(name) {
            continue;
        }
        items.push(item(name, true, record, current));
    }
    let needle = text::trim(&input.filter).to_lowercase();
    let mut by_name: IndexMap<String, GitBranchItem> = IndexMap::new();
    for branch in items.into_iter().filter(|branch| needle.is_empty() || branch.name.to_lowercase().contains(&needle)) {
        by_name.insert(branch.name.clone(), branch);
    }
    let mut names: Vec<String> = by_name.keys().cloned().collect();
    names.sort_by(|left, right| intl::compare(left, right));
    let mut take = |name: &str| by_name.shift_remove(name);
    let mut groups = Vec::new();
    if let Some(found) = input.default_branch.as_deref().and_then(&mut take) {
        groups.push(GitBranchGroup { title: t!("Default branch"), branches: vec![found] });
    }
    let recent: Vec<GitBranchItem> =
        input.recent.iter().filter(|name| Some(name.as_str()) != input.default_branch.as_deref()).take(RECENT_LIMIT).filter_map(|name| take(name)).collect();
    if !recent.is_empty() {
        groups.push(GitBranchGroup { title: t!("Recent branches"), branches: recent });
    }
    let others: Vec<GitBranchItem> = names.iter().filter_map(|name| take(name)).collect();
    if !others.is_empty() {
        groups.push(GitBranchGroup { title: t!("Other branches"), branches: others });
    }
    groups
}

fn item(name: &str, remote_only: bool, record: &RefRecord, current: Option<&str>) -> GitBranchItem {
    GitBranchItem {
        name: name.to_owned(),
        remote_only,
        current: !remote_only && Some(name) == current,
        at: (record.committed_at > 0).then(|| to_iso(record.committed_at * 1000)),
        upstream: record.upstream.clone(),
        worktree: None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteBranch {
    pub remote: String,
    pub branch: String,
}

pub fn split_remote_branch(upstream: &str) -> Option<RemoteBranch> {
    let (remote, branch) = upstream.split_once('/').filter(|(remote, _)| !remote.is_empty())?;
    Some(RemoteBranch { remote: remote.to_owned(), branch: branch.to_owned() })
}
