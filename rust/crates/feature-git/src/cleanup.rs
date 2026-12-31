use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::{Result, intl, num, text};
use server_data::sys;
use shared_base::{t, tc, to_iso};
use shared_protocol::{GitCleanupBranch, GitCleanupBranchGroup, GitCleanupStash, GitCleanupValue, GitCleanupWorktree, GitCleanupWorktreeAction};

use crate::git_runner::{GitAt, acting};
use crate::log::whole_number;
use crate::presentation::since_label;
use crate::worktrees::WorktreeEntry;

pub fn protected_branch(name: &str) -> bool {
    js!(r"^(?:main|master|develop|trunk)$|^releases?(?:[/-]|$)").test(name)
}

const SEPARATOR: char = '\x1f';
const BRANCH_FORMAT: &str = "--format=%(refname:short)%1f%(objectname)%1f%(upstream:short)%1f%(upstream:track)%1f%(committerdate:unix)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalBranch {
    pub name: String,
    pub sha: String,
    pub upstream: Option<String>,
    pub gone: bool,
    pub committed_at: i64,
}

pub fn parse_local_branches(output: &str) -> Vec<LocalBranch> {
    let mut branches = Vec::new();
    for line in output.split('\n') {
        let mut parts = line.split(SEPARATOR);
        let mut part = || parts.next().unwrap_or("");
        let (name, sha, upstream, track, committed) = (part(), part(), part(), part(), part());
        if name.is_empty() {
            continue;
        }
        branches.push(LocalBranch {
            name: name.to_owned(),
            sha: sha.to_owned(),
            upstream: (!upstream.is_empty()).then(|| upstream.to_owned()),
            gone: text::trim(track) == "[gone]",
            committed_at: whole_number(committed),
        });
    }
    branches
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashRecord {
    pub name: String,
    pub sha: String,
    pub subject: String,
    pub at: i64,
}

pub async fn read_all_stashes(git: &GitAt) -> Vec<StashRecord> {
    let Some(output) = git.optional(&["log", "-g", "-z", "--format=%gD%x00%H%x00%gs%x00%ct", "refs/stash", "--"]).await else {
        return Vec::new();
    };
    let records: Vec<&str> = output.split('\0').map(text::trim).collect();
    records
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|record| !record[0].is_empty() && !record[1].is_empty())
        .map(|record| StashRecord { name: record[0].to_owned(), sha: record[1].to_owned(), subject: record[2].to_owned(), at: whole_number(record[3]) })
        .collect()
}

pub fn stash_item(record: &StashRecord, current: Option<&str>) -> GitCleanupStash {
    let found = js!(r"^(?:WIP on|On) (.+?): ([\s\S]*)$").captures(&record.subject).ok().flatten();
    let raw = found.as_ref().map_or(record.subject.as_str(), |found| text::trim(found.get(2).map_or("", |part| part.as_str())));
    let place = found.as_ref().and_then(|found| found.get(1)).map(|part| part.as_str());
    let desktop = js!(r"^!!GitHub_Desktop<(.+)>$").group(raw, 1);
    let branch = desktop.as_deref().or(place.filter(|place| *place != "(no branch)"));
    let message = if desktop.is_some() {
        t!("Changes left behind when switching branches")
    } else if record.subject.starts_with("WIP on ") {
        t!("Work in progress · {raw}", raw = raw)
    } else if raw.is_empty() {
        t!("No message")
    } else {
        raw.to_owned()
    };
    GitCleanupStash {
        sha: record.sha.clone(),
        name: record.name.strip_prefix("refs/").unwrap_or(&record.name).to_owned(),
        message,
        at: to_iso(record.at * 1000),
        desktop: desktop.is_some(),
        current: desktop.is_some() && branch == current,
        branch: branch.map(str::to_owned),
    }
}

pub struct CleanupInput<'a> {
    pub current: Option<String>,
    pub worktrees: &'a [WorktreeEntry],
    pub remote: Option<String>,
    pub fetched_at: Option<i64>,
    pub now: i64,
    pub lock: &'a dyn Fn(&str) -> Option<String>,
    pub shorten: &'a dyn Fn(&str) -> String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deletable {
    pub force: bool,
}

#[derive(Clone, Debug)]
pub struct CleanupPlan {
    pub value: GitCleanupValue,
    pub deletable: IndexMap<String, Deletable>,
}

struct Base {
    name: String,
    refs: Vec<String>,
}

pub async fn read_cleanup(git: &GitAt, input: CleanupInput<'_>) -> Result<CleanupPlan> {
    let branches = parse_local_branches(&git.run(&["for-each-ref", BRANCH_FORMAT, "refs/heads"], acting(t!("Couldn't read branches"))).await?);
    let base = resolve_base(git, &input, &branches).await;
    let mut merged: HashSet<String> = HashSet::new();
    for reference in base.iter().flat_map(|base| &base.refs) {
        let output = git.optional(&["for-each-ref", &format!("--merged={reference}"), "--format=%(refname:short)", "refs/heads"]).await.unwrap_or_default();
        merged.extend(output.split('\n').map(text::trim).filter(|name| !name.is_empty()).map(str::to_owned));
    }
    let holders: IndexMap<&str, &WorktreeEntry> = input.worktrees.iter().filter_map(|entry| Some((entry.branch.as_deref()?, entry))).collect();
    let base_name = base.as_ref().map(|base| base.name.as_str());
    let named = base_name.unwrap_or_default();
    let mut candidates: Vec<GitCleanupBranch> = Vec::new();
    let mut unmerged: Vec<GitCleanupBranch> = Vec::new();
    let mut kept: Vec<GitCleanupBranch> = Vec::new();
    let mut deletable = IndexMap::new();
    for branch in &branches {
        if Some(branch.name.as_str()) == base_name || protected_branch(&branch.name) {
            continue;
        }
        let is_merged = merged.contains(&branch.name);
        if !is_merged && !branch.gone {
            continue;
        }
        let item = |detail: String, force: bool, checked: bool, kept: bool| GitCleanupBranch {
            name: branch.name.clone(),
            detail,
            at: (branch.committed_at > 0).then(|| to_iso(branch.committed_at * 1000)),
            force,
            checked,
            kept,
        };
        let holder = holders.get(branch.name.as_str());
        let keep = if input.current.as_deref() == Some(&branch.name) {
            Some(t!("This is the current branch."))
        } else {
            holder.map(|holder| {
                let path = sys::basename(&holder.path);
                if holder.prunable {
                    t!("Held by the {path} worktree, whose folder is gone. Prune that worktree first.", path = path)
                } else {
                    t!("In use by the {path} worktree.", path = path)
                }
            })
        };
        if let Some(keep) = keep {
            kept.push(item(keep, !is_merged, false, true));
            continue;
        }
        let upstream = branch.upstream.as_deref();
        if is_merged {
            let detail = match upstream {
                _ if branch.gone => t!("{upstream} is gone from the remote.", upstream = upstream.unwrap_or_default()),
                Some(upstream) => t!("Tracks {upstream}.", upstream = upstream),
                None => t!("Local only."),
            };
            candidates.push(item(detail, false, true, false));
            deletable.insert(branch.name.clone(), Deletable { force: false });
            continue;
        }
        let extra = match &base {
            None => None,
            Some(base) => {
                let mut args = vec!["rev-list", "--count", &branch.sha, "--not"];
                args.extend(base.refs.iter().map(String::as_str));
                git.optional(&args).await.map(|output| num::parse(text::trim(&output))).filter(|ahead| ahead.is_finite() && *ahead > 0.0)
            }
        };
        let detail = match (extra, upstream) {
            (None, None) => t!("The remote branch is gone from the remote."),
            (None, Some(upstream)) => t!("{upstream} is gone from the remote.", upstream = upstream),
            (Some(extra), None) => t!(
                "The remote branch is gone from the remote · {extra, plural, one {# commit} other {# commits}} not in {baseName}.",
                extra = extra,
                baseName = named
            ),
            (Some(extra), Some(upstream)) => t!(
                "{upstream} is gone from the remote · {extra, plural, one {# commit} other {# commits}} not in {baseName}.",
                upstream = upstream,
                extra = extra,
                baseName = named
            ),
        };
        unmerged.push(item(detail, true, false, false));
        deletable.insert(branch.name.clone(), Deletable { force: true });
    }
    let by_name = |mut branches: Vec<GitCleanupBranch>| {
        branches.sort_by(|left, right| intl::compare(&left.name, &right.name));
        branches
    };
    let nothing_to_delete = candidates.is_empty() && unmerged.is_empty();
    let mut branch_groups = Vec::new();
    if !candidates.is_empty() {
        branch_groups.push(GitCleanupBranchGroup {
            title: t!("Merged into {baseName}", baseName = named),
            detail: t!("All their commits are in {baseName}, so deleting them loses nothing.", baseName = named),
            branches: by_name(candidates),
        });
    }
    if !unmerged.is_empty() {
        let (title, detail) = match base_name {
            None => (
                t!("Gone from remote"),
                t!(
                    "Their upstream branches are gone. Without a default branch, there's no way to tell whether they were merged. Only the ones you check are force-deleted."
                ),
            ),
            Some(base_name) => (
                t!("Gone from remote · Not merged"),
                t!(
                    "Their upstream branches are gone, but they have commits that aren't in {baseName}. Squash merges don't show up in the history. Only the ones you check are force-deleted.",
                    baseName = base_name
                ),
            ),
        };
        branch_groups.push(GitCleanupBranchGroup { title, detail, branches: by_name(unmerged) });
    }
    if !kept.is_empty() {
        branch_groups.push(GitCleanupBranchGroup {
            title: t!("Kept branches"),
            detail: t!("Merged or gone from the remote, but in use, so they won't be deleted."),
            branches: by_name(kept),
        });
    }

    let stashes: Vec<GitCleanupStash> = read_all_stashes(git).await.iter().map(|record| stash_item(record, input.current.as_deref())).collect();
    let gone: HashSet<&str> = branches.iter().filter(|branch| branch.gone).map(|branch| branch.name.as_str()).collect();
    let worktrees = cleanup_worktrees(&input, &merged, &gone, base_name);
    let fetched = match (&input.remote, input.fetched_at) {
        (None, _) => tc!("git", "No remote"),
        (Some(_), None) => t!("Never fetched"),
        (Some(_), Some(at)) => t!("Last fetched {since}", since = since_label(at, input.now)),
    };
    let protected_note = "보호 이름(main·master·develop·trunk·release 류)";
    let protected_note_en = "protected names (main, master, develop, trunk, release and the like)";
    Ok(CleanupPlan {
        deletable,
        value: GitCleanupValue {
            base: base_name.map(str::to_owned),
            base_label: match base_name {
                None => t!("Couldn't find the default branch · {fetched}", fetched = fetched),
                Some(base_name) => t!("Compared with {baseName} · {fetched}", baseName = base_name, fetched = fetched),
            },
            can_fetch: input.remote.is_some(),
            branch_groups,
            branch_note: match base_name {
                None => t!("Branches with {protectedNoteEn} aren't listed.", protectedNoteEn = protected_note_en, protectedNote = protected_note),
                Some(base_name) => t!(
                    "The default branch ({baseName}) and branches with {protectedNoteEn} aren't listed.",
                    baseName = base_name,
                    protectedNoteEn = protected_note_en,
                    protectedNote = protected_note
                ),
            },
            empty: nothing_to_delete && stashes.is_empty() && worktrees.is_empty(),
            stashes,
            worktrees,
        },
    })
}

fn cleanup_worktrees(input: &CleanupInput<'_>, merged: &HashSet<String>, gone: &HashSet<&str>, base: Option<&str>) -> Vec<GitCleanupWorktree> {
    let mut items = Vec::new();
    for entry in input.worktrees.iter().filter(|entry| !entry.main && !entry.bare) {
        let item = |action: GitCleanupWorktreeAction, detail: String, locked: Option<String>| GitCleanupWorktree {
            path: entry.path.clone(),
            name: sys::basename(&entry.path),
            location: (input.shorten)(&entry.path),
            description: worktree_description(entry),
            detail,
            action,
            locked,
        };
        if entry.prunable {
            items.push(item(GitCleanupWorktreeAction::Prune, t!("The folder is gone. Only its registration in the repository is pruned."), None));
            continue;
        }
        let Some(branch) = entry.branch.as_deref().filter(|branch| Some(*branch) != base && !protected_branch(branch)) else { continue };
        let detail = if merged.contains(branch) {
            t!("Uses a branch merged into {base}.", base = base.unwrap_or_default())
        } else if gone.contains(branch) {
            t!("Uses a branch that's gone from the remote.")
        } else {
            continue;
        };
        let locked =
            if entry.locked { Some(t!("This worktree is locked. Unlock it with git worktree unlock in Terminal first.")) } else { (input.lock)(&entry.path) };
        items.push(item(GitCleanupWorktreeAction::Remove, detail, locked));
    }
    items.sort_by(|left, right| {
        let kept = |item: &GitCleanupWorktree| item.action != GitCleanupWorktreeAction::Prune;
        kept(left).cmp(&kept(right)).then_with(|| intl::compare(&left.name, &right.name))
    });
    items
}

pub(crate) fn worktree_description(entry: &WorktreeEntry) -> String {
    match &entry.branch {
        Some(branch) => branch.clone(),
        None if entry.head.is_empty() => "—".to_owned(),
        None => text::slice(&entry.head, 0, 7).to_owned(),
    }
}

async fn resolve_base(git: &GitAt, input: &CleanupInput<'_>, branches: &[LocalBranch]) -> Option<Base> {
    let remote_head = match &input.remote {
        None => None,
        Some(remote) => git.optional(&["symbolic-ref", "--quiet", "--short", &format!("refs/remotes/{remote}/HEAD")]).await,
    };
    let remote_head = remote_head
        .zip(input.remote.as_ref())
        .and_then(|(head, remote)| Some(text::trim(&head).strip_prefix(&format!("{remote}/"))?.to_owned()))
        .filter(|name| !name.is_empty());
    let names: IndexSet<String> = remote_head.into_iter().chain(["main".to_owned(), "master".to_owned()]).collect();
    for name in names {
        let mut refs = Vec::new();
        if branches.iter().any(|branch| branch.name == name) {
            refs.push(format!("refs/heads/{name}"));
        }
        if let Some(remote) = &input.remote {
            let reference = format!("refs/remotes/{remote}/{name}");
            if git.optional(&["rev-parse", "--verify", "--quiet", &reference]).await.is_some() {
                refs.push(reference);
            }
        }
        if !refs.is_empty() {
            return Some(Base { name, refs });
        }
    }
    None
}
