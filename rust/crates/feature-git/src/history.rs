use std::cmp::Reverse;
use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use jskit::{Result, num, text};
use shared_base::{t, to_iso};
use shared_protocol::{GitCommitDetailValue, GitCommitFile, GitCommitItem, GitCommitRangeItem, GitCommitRangeValue, GitHistoryValue, GitIdentity};

use crate::git_runner::{GitAt, acting, git_error};
use crate::log::{LogCommit, Person, parse_person, parse_raw_numstat, read_commits, require_commit};
use crate::presentation::{attribution, commit_people, git_hub_web_url, identity, message_tokens};
use crate::snapshot::{Snapshot, push_remote};
use crate::status::status_label;

const HISTORY_BATCH: usize = 100;
const CO_AUTHOR_SCAN: usize = 500;
const CO_AUTHOR_LIMIT: usize = 8;

pub async fn read_history(git: &GitAt, snapshot: &Snapshot, skip: i64, tags_to_push: &IndexSet<String>) -> Result<GitHistoryValue> {
    let Some(oid) = snapshot.status.oid.as_deref() else {
        return Ok(GitHistoryValue { commits: Vec::new(), more: false });
    };
    let commits = read_commits(git, &[&format!("--max-count={}", HISTORY_BATCH + 1), &format!("--skip={skip}"), "HEAD"]).await;
    let local: Option<HashSet<String>> = if snapshot.remotes.is_empty() {
        None
    } else {
        let output = git.optional(&["rev-list", "--max-count=1000", "HEAD", "--not", "--remotes"]).await.unwrap_or_default();
        Some(output.split('\n').map(text::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect())
    };
    let local_count = local.as_ref().map_or(i64::MAX, |local| local.len() as i64);
    let web = git_hub_url(git, snapshot).await;
    Ok(GitHistoryValue {
        more: commits.len() > HISTORY_BATCH,
        commits: commits
            .into_iter()
            .take(HISTORY_BATCH)
            .enumerate()
            .map(|(offset, commit)| {
                let people = commit_people(&commit);
                let unpushed = local.as_ref().is_some_and(|local| local.contains(&commit.sha));
                let row = skip + offset as i64;
                GitCommitItem {
                    attribution: attribution(&people),
                    people,
                    at: to_iso(commit.authored_at * 1000),
                    unpushed_tags: commit.tags.iter().filter(|tag| tags_to_push.contains(*tag)).cloned().collect(),
                    unpushed,
                    local: local.is_none() || unpushed,
                    resettable: row > 0 && row <= local_count,
                    merge: commit.parents.len() > 1,
                    head: commit.sha == oid,
                    web_url: web.as_ref().filter(|_| !unpushed).map(|web| format!("{web}/commit/{}", commit.sha)),
                    sha: commit.sha,
                    short_sha: commit.short_sha,
                    summary: commit.summary,
                    tags: commit.tags,
                }
            })
            .collect(),
    })
}

pub async fn co_author_candidates(git: &GitAt, snapshot: &Snapshot, query: &str) -> Vec<GitIdentity> {
    let mut counts: IndexMap<String, (Person, usize)> = IndexMap::new();
    if snapshot.status.oid.is_some() {
        let own = snapshot.author.as_ref().map(|author| author.email.as_str());
        for commit in read_commits(git, &[&format!("--max-count={CO_AUTHOR_SCAN}"), "HEAD"]).await {
            let author = Person { name: commit.author, email: commit.author_email };
            for person in [author].into_iter().chain(commit.co_authors) {
                if text::trim(&person.email).is_empty() || Some(person.email.as_str()) == own {
                    continue;
                }
                counts.entry(person.email.to_lowercase()).or_insert_with(|| (person, 0)).1 += 1;
            }
        }
    }
    let query = text::trim(query);
    let needle = query.to_lowercase();
    let typed = parse_person(query)
        .filter(|typed| !text::trim(&typed.name).is_empty() && typed.email.contains('@') && !counts.contains_key(&typed.email.to_lowercase()));
    let mut found: Vec<&(Person, usize)> = counts
        .values()
        .filter(|(person, _)| needle.is_empty() || person.name.to_lowercase().contains(&needle) || person.email.to_lowercase().contains(&needle))
        .collect();
    found.sort_by_key(|(_, count)| Reverse(*count));
    typed
        .map(|typed| identity(text::trim(&typed.name), text::trim(&typed.email)))
        .into_iter()
        .chain(found.into_iter().map(|(person, _)| identity(&person.name, &person.email)))
        .take(CO_AUTHOR_LIMIT)
        .collect()
}

pub async fn commit_detail(git: &GitAt, snapshot: &Snapshot, sha: &str) -> Result<GitCommitDetailValue> {
    let commit = require_commit(git, sha).await?;
    let web = git_hub_url(git, snapshot).await;
    let pushed =
        web.is_some() && git.optional(&["rev-list", "-n", "1", &commit.sha, "--not", "--remotes"]).await.is_some_and(|output| text::trim(&output).is_empty());
    let output = git
        .run(
            &["log", &commit.sha, "-C", "-M", "-m", "-1", "--first-parent", "--no-show-signature", "--raw", "--numstat", "-z", "--format=format:", "--"],
            acting(t!("Couldn't read the commit's files")),
        )
        .await?;
    let people = commit_people(&commit);
    let (change_label, files) = changed_files(&output);
    Ok(GitCommitDetailValue {
        summary_tokens: message_tokens(&commit.summary, web.as_deref()),
        body_tokens: message_tokens(&commit.body, web.as_deref()),
        attribution: attribution(&people),
        people,
        web_url: web.filter(|_| pushed).map(|web| format!("{web}/commit/{}", commit.sha)),
        at: to_iso(commit.authored_at * 1000),
        parents: commit.parents.iter().map(|parent| text::slice(parent, 0, 7).to_owned()).collect(),
        sha: commit.sha,
        short_sha: commit.short_sha,
        summary: commit.summary,
        body: commit.body,
        tags: commit.tags,
        files,
        change_label,
    })
}

pub async fn commit_range(git: &GitAt, shas: &[String]) -> Result<GitCommitRangeValue> {
    let commits = history_order(git, shas).await?;
    let (newest, oldest) = (&commits[0], &commits[commits.len() - 1]);
    let contiguous = commits.windows(2).all(|pair| pair[0].parents.first() == Some(&pair[1].sha));
    let (change_label, files) = if contiguous {
        let tree = parent_tree(git, oldest).await?;
        let output = git
            .run(&["diff", "--no-ext-diff", "-M", "-C", "--raw", "--numstat", "-z", &tree, &newest.sha, "--"], acting(t!("Couldn't read the commit's files")))
            .await?;
        changed_files(&output)
    } else {
        (String::new(), Vec::new())
    };
    Ok(GitCommitRangeValue {
        contiguous,
        from: oldest.sha.clone(),
        to: newest.sha.clone(),
        title: t!("{commitsCount, plural, one {# commit} other {# commits}}", commitsCount = commits.len()),
        commits: commits
            .iter()
            .map(|commit| GitCommitRangeItem { sha: commit.sha.clone(), short_sha: commit.short_sha.clone(), summary: commit.summary.clone() })
            .collect(),
        files,
        change_label,
    })
}

fn changed_files(output: &str) -> (String, Vec<GitCommitFile>) {
    let files = parse_raw_numstat(output);
    let added: i64 = files.iter().map(|file| file.added).sum();
    let removed: i64 = files.iter().map(|file| file.removed).sum();
    let label = t!("{filesCount, plural, one {# file} other {# files}} · +{added} −{removed}", filesCount = files.len(), added = added, removed = removed);
    let files = files
        .into_iter()
        .map(|file| GitCommitFile {
            change_label: file.change_label(),
            path: file.path,
            old_path: file.old_path,
            status: file.status,
            status_label: status_label(file.status),
        })
        .collect();
    (label, files)
}

pub async fn parent_tree(git: &GitAt, commit: &LogCommit) -> Result<String> {
    if let Some(parent) = commit.parents.first() {
        return Ok(parent.clone());
    }
    let output = git.run(&["hash-object", "-t", "tree", "/dev/null"], acting(t!("Couldn't build an empty tree"))).await?;
    Ok(text::trim(&output).to_owned())
}

pub async fn history_order(git: &GitAt, shas: &[String]) -> Result<Vec<LogCommit>> {
    if shas.is_empty() {
        return Err(git_error(t!("Choose commits.")));
    }
    let mut found: Vec<(LogCommit, f64)> = Vec::new();
    for sha in shas.iter().collect::<IndexSet<_>>() {
        let missing = || git_error(t!("That commit isn't in the current history. Refresh the history."));
        let commit = read_commits(git, &["-1", sha]).await.into_iter().next().ok_or_else(missing)?;
        if git.raw(&["merge-base", "--is-ancestor", &commit.sha, "HEAD"], Default::default()).await?.exit_code != 0 {
            return Err(missing());
        }
        let count = git.run(&["rev-list", "--count", &format!("{}..HEAD", commit.sha)], Default::default()).await?;
        if !found.iter().any(|(known, _)| known.sha == commit.sha) {
            found.push((commit, num::parse(text::trim(&count))));
        }
    }
    found.sort_by(|left, right| left.1.total_cmp(&right.1));
    Ok(found.into_iter().map(|(commit, _)| commit).collect())
}

async fn git_hub_url(git: &GitAt, snapshot: &Snapshot) -> Option<String> {
    let remote = push_remote(snapshot)?;
    git_hub_web_url(&git.optional(&["remote", "get-url", &remote]).await?)
}
