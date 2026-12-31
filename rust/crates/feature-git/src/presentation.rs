use jskit::regex::RegexExt;
use jskit::{num, text};
use shared_base::{t, tc};
use shared_protocol::{
    GitCommitPerson, GitConflictValue, GitFileConflict, GitIdentity, GitImageChange, GitPullAllRow, GitPullAllStatus, GitPullAllValue, GitRemoteAction,
    GitRemoteActionKind, GitTextToken,
};
use soguem_tools::encode_uri_component;

use crate::diff::LineEndings;
use crate::log::LogCommit;
use crate::snapshot::OperationKind;

pub fn since_label(at: i64, now: i64) -> String {
    let seconds = (num::round((now - at) as f64 / 1000.0) as i64).max(0);
    if seconds < 60 {
        return t!("just now");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return t!("{minutes, plural, one {# minute} other {# minutes}} ago", minutes = minutes);
    }
    let hours = minutes / 60;
    if hours < 24 {
        return t!("{hours, plural, one {# hour} other {# hours}} ago", hours = hours);
    }
    let days = hours / 24;
    t!("{days, plural, one {# day} other {# days}} ago", days = days)
}

#[derive(Clone, Debug, Default)]
pub struct RemoteInput {
    pub remote: Option<String>,
    pub branch: Option<String>,
    pub unborn: bool,
    pub tracking: bool,
    pub ahead: i64,
    pub behind: i64,
    pub tags: Option<i64>,
    pub fetched_at: Option<i64>,
    pub now: i64,
}

pub fn remote_action(input: &RemoteInput) -> GitRemoteAction {
    let tags = input.tags.unwrap_or(0);
    let action = |kind: GitRemoteActionKind, label: String, detail: String, enabled: bool| GitRemoteAction {
        kind,
        label,
        detail,
        ahead: input.ahead,
        behind: input.behind,
        enabled,
        diverged: input.ahead > 0 && input.behind > 0,
        tags,
    };
    let fetched = match input.fetched_at {
        None => t!("Never fetched"),
        Some(at) => t!("Last fetched {since}", since = since_label(at, input.now)),
    };
    let Some(remote) = &input.remote else {
        return action(GitRemoteActionKind::None, t!("No remote"), t!("This repository has no remote"), false);
    };
    let Some(branch) = &input.branch else {
        return action(GitRemoteActionKind::Fetch, t!("Fetch {remote}", remote = remote), fetched, true);
    };
    if input.unborn {
        return action(GitRemoteActionKind::Publish, t!("Publish branch"), t!("You can publish after the first commit"), false);
    }
    if !input.tracking {
        let detail = t!("Publish {branch} to {remote}", branch = branch, remote = remote);
        return action(GitRemoteActionKind::Publish, t!("Publish branch"), detail, true);
    }
    if input.behind > 0 {
        return action(GitRemoteActionKind::Pull, t!("Pull {remote}", remote = remote), fetched, true);
    }
    if input.ahead > 0 || tags > 0 {
        let detail = if tags > 0 { t!("Also pushes {tags, plural, one {# tag} other {# tags}}", tags = tags) } else { fetched };
        return action(GitRemoteActionKind::Push, t!("Push {remote}", remote = remote), detail, true);
    }
    action(GitRemoteActionKind::Fetch, t!("Fetch {remote}", remote = remote), fetched, true)
}

pub fn pull_all_value(rows: &[GitPullAllRow], running: bool) -> GitPullAllValue {
    let count = |status: GitPullAllStatus| rows.iter().filter(|row| row.status == status).count();
    let total = rows.len();
    let done = total - count(GitPullAllStatus::Waiting) - count(GitPullAllStatus::Running);
    let mut parts = Vec::new();
    let updated = count(GitPullAllStatus::Updated);
    if updated != 0 {
        parts.push(t!("{value} updated", value = updated));
    }
    let current = count(GitPullAllStatus::Current);
    if current != 0 {
        parts.push(t!("{value} up to date", value = current));
    }
    let skipped = count(GitPullAllStatus::Skipped);
    if skipped != 0 {
        parts.push(t!("{value} skipped", value = skipped));
    }
    let failed = count(GitPullAllStatus::Failed);
    if failed != 0 {
        parts.push(t!("{value} failed", value = failed));
    }
    let title = if running {
        t!("Pulling {total, plural, one {# repository} other {# repositories}} · {done} done", total = total, done = done)
    } else {
        t!("{total, plural, one {# repository} other {# repositories}} · {parts}", total = total, parts = parts.join(" · "))
    };
    GitPullAllValue { running, title, rows: rows.to_vec() }
}

pub fn changes_label(count: usize) -> String {
    if count == 0 {
        return t!("No changes");
    }
    t!("{count, plural, one {# changed file} other {# changed files}}", count = count)
}

pub fn commit_label(branch: Option<&str>, count: usize) -> String {
    match branch {
        None if count > 0 => t!("Commit {count, plural, one {# file} other {# files}} to detached HEAD", count = count),
        None => t!("Commit to detached HEAD"),
        Some(branch) if count > 0 => {
            t!("Commit {count, plural, one {# file} other {# files}} to {branch}", count = count, branch = branch)
        }
        Some(branch) => t!("Commit to {branch}", branch = branch),
    }
}

#[derive(Clone, Debug)]
pub struct ConflictInput {
    pub kind: OperationKind,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    pub conflicted: usize,
    pub unresolved: usize,
}

pub fn conflict_value(input: &ConflictInput) -> GitConflictValue {
    let ours = input.ours.as_deref().unwrap_or("HEAD");
    let pair = match &input.theirs {
        None => ours.to_owned(),
        Some(theirs) => format!("{theirs} → {ours}"),
    };
    let (conflicted, unresolved) = (input.conflicted, input.unresolved);
    let left = if conflicted == 0 {
        t!("All conflicts resolved")
    } else if unresolved == 0 {
        t!("All {conflicted, plural, one {# conflicted file} other {# conflicted files}} resolved", conflicted = conflicted)
    } else {
        t!("{unresolved} of {conflicted, plural, one {# conflicted file} other {# conflicted files}} left", unresolved = unresolved, conflicted = conflicted)
    };
    let (title, continue_label, abort_label) = match input.kind {
        OperationKind::Merge => (t!("Merging"), t!("Commit merge"), t!("Abort merge")),
        OperationKind::Rebase => (t!("Rebasing"), t!("Continue rebase"), t!("Abort rebase")),
        OperationKind::CherryPick => (t!("Cherry-picking"), t!("Continue cherry-pick"), t!("Abort cherry-pick")),
        OperationKind::Revert => (t!("Reverting"), t!("Commit revert"), t!("Abort revert")),
    };
    GitConflictValue { kind: input.kind, title, detail: format!("{pair} · {left}"), can_continue: unresolved == 0, continue_label, abort_label }
}

pub fn conflict_file(markers: Option<i64>, ours: Option<&str>, theirs: Option<&str>) -> GitFileConflict {
    let incoming = theirs.map_or_else(|| tc!("git", "the incoming side"), str::to_owned);
    GitFileConflict {
        resolved: markers == Some(0),
        label: match markers {
            None => t!("Choose which version to use"),
            Some(0) => t!("No conflict markers"),
            Some(markers) => t!("{markers, plural, one {# conflict} other {# conflicts}}", markers = markers),
        },
        ours_label: t!("Use the file from {ours}", ours = ours.unwrap_or("HEAD")),
        theirs_label: t!("Use the file from {theirs}", theirs = incoming),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CarryLabels {
    pub leave_label: String,
    pub bring_label: String,
}

pub fn carry_labels(current: Option<&str>) -> CarryLabels {
    CarryLabels {
        leave_label: match current {
            None => t!("Stash my changes"),
            Some(current) => t!("Leave my changes on {current}", current = current),
        },
        bring_label: t!("Bring my changes to the new branch"),
    }
}

const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

pub fn bytes_label(bytes: i64) -> String {
    let bytes = bytes as f64;
    let size = bytes.abs();
    let unit = if size < 1.0 { 0 } else { ((size.ln() / 1024_f64.ln()).floor() as usize).min(UNITS.len() - 1) };
    let value = bytes / 1024_f64.powi(unit as i32);
    let rounded = if unit == 0 {
        num::to_string(num::round(value))
    } else {
        num::to_fixed(value, if value.abs() < 10.0 { 2 } else { 1 }).trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    format!("{rounded} {}", UNITS[unit])
}

pub fn size_change(before: i64, after: i64) -> (String, GitImageChange) {
    let delta = after - before;
    if delta == 0 {
        return (t!("Same size"), GitImageChange::Same);
    }
    let percent = if before == 0 { String::new() } else { format!(" ({}%)", num::to_string(num::round(after as f64 / before as f64 * 100.0).abs())) };
    let label = format!("{}{}{percent}", if delta > 0 { "+" } else { "−" }, bytes_label(delta.abs()));
    (label, if delta > 0 { GitImageChange::Grew } else { GitImageChange::Shrank })
}

#[derive(Clone, Debug, Default)]
pub struct EmptyDiffInput<'a> {
    pub created: bool,
    pub renamed: bool,
    pub old_mode: Option<&'a str>,
    pub new_mode: Option<&'a str>,
    pub hide_whitespace: bool,
    pub conflicted: bool,
    pub lossy: bool,
}

pub fn empty_diff_message(input: &EmptyDiffInput<'_>) -> String {
    if input.conflicted {
        return t!("This file was deleted on one side. Choose which version to use.");
    }
    if input.created {
        return t!("This is an empty file.");
    }
    if let (Some(old_mode), Some(new_mode)) = (input.old_mode, input.new_mode)
        && old_mode != new_mode
    {
        return t!("Only the file mode changed ({oldMode} → {newMode}).", oldMode = old_mode, newMode = new_mode);
    }
    if input.renamed {
        return t!("Only the name changed. The contents are the same.");
    }
    if input.hide_whitespace {
        return t!("Only whitespace changed.");
    }
    t!("There are no line changes to show.")
}

#[derive(Clone, Debug, Default)]
pub struct DiffWarningInput<'a> {
    pub line_endings: Option<&'a LineEndings>,
    pub hidden_bidi: bool,
    pub old_mode: Option<&'a str>,
    pub new_mode: Option<&'a str>,
    pub lossy: bool,
}

pub fn diff_warnings(input: &DiffWarningInput<'_>) -> Vec<String> {
    let mut warnings = Vec::new();
    if input.lossy {
        warnings.push(t!("This file has non-UTF-8 characters, so some text may look garbled. You can't commit selected lines from it."));
    }
    if input.hidden_bidi {
        warnings.push(t!(
            "This diff contains bidirectional Unicode text that may be interpreted or compiled differently than what appears. To review, open the file in an editor that reveals hidden Unicode characters."
        ));
    }
    if let Some(LineEndings { from, to }) = input.line_endings {
        warnings.push(t!("This file uses {from} line endings, but your Git settings will change them to {to} on the next checkout.", from = from, to = to));
    }
    if let (Some(old_mode), Some(new_mode)) = (input.old_mode, input.new_mode)
        && old_mode != new_mode
    {
        warnings.push(t!("File mode changed ({oldMode} → {newMode}).", oldMode = old_mode, newMode = new_mode));
    }
    warnings
}

const AVATAR_SIZE: u32 = 64;

pub fn identity(name: &str, email: &str) -> GitIdentity {
    let trimmed = text::trim(email);
    let avatar = if trimmed.is_empty() {
        None
    } else if let Some(id) = js!(r"^(\d+)\+[^@]+@users\.noreply\.github\.com$", "i").group(trimmed, 1) {
        Some(format!("https://avatars.githubusercontent.com/u/{id}?s={AVATAR_SIZE}"))
    } else {
        Some(format!("https://avatars.githubusercontent.com/u/e?email={}&s={AVATAR_SIZE}", encode_uri_component(trimmed)))
    };
    GitIdentity { name: name.to_owned(), email: email.to_owned(), avatar }
}

fn person(name: &str, email: &str, role: String) -> GitCommitPerson {
    let GitIdentity { name, email, avatar } = identity(name, email);
    GitCommitPerson { name, email, avatar, role }
}

pub fn commit_people(commit: &LogCommit) -> Vec<GitCommitPerson> {
    let mut people = vec![person(&commit.author, &commit.author_email, t!("Author"))];
    people.extend(commit.co_authors.iter().map(|one| person(&one.name, &one.email, t!("Co-author"))));
    let web_flow = commit.committer == "GitHub" && commit.committer_email == "noreply@github.com";
    if !web_flow && !commit.committer.is_empty() {
        people.push(person(&commit.committer, &commit.committer_email, t!("Committer")));
    }
    let mut seen: Vec<GitCommitPerson> = Vec::new();
    for person in people {
        if !seen.iter().any(|known| known.name == person.name && known.email == person.email) {
            seen.push(person);
        }
    }
    seen
}

pub fn attribution(people: &[GitCommitPerson]) -> String {
    if people.len() <= 2 {
        return people.iter().map(|person| person.name.as_str()).collect::<Vec<_>>().join(", ");
    }
    t!("{peopleCount} people", peopleCount = people.len())
}

pub fn git_hub_web_url(remote: &str) -> Option<String> {
    let pattern = js!(r"^(?:git@github\.com:|(?:ssh:\/\/)?git@github\.com\/|https?:\/\/(?:[^@/]+@)?github\.com\/)([\w.-]+)\/([\w.-]+?)(?:\.git)?\/?$", "i");
    let found = pattern.captures(text::trim(remote)).ok()??;
    Some(format!("https://github.com/{}/{}", &found[1], &found[2]))
}

fn word_at(text: &str, from: usize) -> &str {
    let rest = &text[from..];
    &rest[..rest.find([' ', '\n']).unwrap_or(rest.len())]
}

pub fn message_tokens(message: &str, repository: Option<&str>) -> Vec<GitTextToken> {
    fn flush(tokens: &mut Vec<GitTextToken>, plain: &mut String) {
        if !plain.is_empty() {
            tokens.push(GitTextToken { text: std::mem::take(plain), href: None });
        }
    }
    let mut tokens = Vec::new();
    let mut plain = String::new();
    let mut index = 0;
    while let Some(letter) = message[index..].chars().next() {
        let after_space = plain.chars().next_back().is_none_or(text::is_space);
        if letter == '#'
            && let Some(repository) = repository
        {
            let word = word_at(message, index).trim_end_matches([')', ',', '.']);
            if js!(r"^#\d+$").test(word) {
                flush(&mut tokens, &mut plain);
                tokens.push(GitTextToken { text: word.to_owned(), href: Some(format!("{repository}/issues/{}", &word[1..])) });
                index += word.len();
                continue;
            }
        }
        if letter == 'h' && after_space {
            let word = word_at(message, index).trim_end_matches(['.', ',']);
            if js!(r"^https?:\/\/.+").test(word) {
                flush(&mut tokens, &mut plain);
                let here = repository.is_some_and(|repository| word.to_lowercase().starts_with(&format!("{}/issues/", repository.to_lowercase())));
                let issue = if here { js!(r"\/issues\/(\d+)").group(word, 1) } else { None };
                tokens.push(GitTextToken { text: issue.map_or_else(|| word.to_owned(), |issue| format!("#{issue}")), href: Some(word.to_owned()) });
                index += word.len();
                continue;
            }
        }
        plain.push(letter);
        index += letter.len_utf8();
    }
    flush(&mut tokens, &mut plain);
    tokens
}
