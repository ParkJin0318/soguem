use std::collections::HashSet;

use jskit::{Error, Result, text};
use serde::Serialize;
use shared_base::t;
use shared_protocol::GitCommitMessage;

use crate::log::{LogCommit, Person, without_co_authors};
use crate::presentation::identity;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoCommit {
    pub sha: String,
    pub summary: String,
}

impl From<&LogCommit> for TodoCommit {
    fn from(commit: &LogCommit) -> Self {
        TodoCommit { sha: commit.sha.clone(), summary: commit.summary.clone() }
    }
}

jskit::string_enum! {
    pub enum TodoAction { Pick = "pick", Squash = "squash" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TodoLine {
    pub action: TodoAction,
    pub sha: String,
    pub summary: String,
}

fn line(action: TodoAction, commit: &TodoCommit) -> TodoLine {
    TodoLine { action, sha: commit.sha.clone(), summary: commit.summary.clone() }
}

fn pick(commit: &TodoCommit) -> TodoLine {
    line(TodoAction::Pick, commit)
}

pub fn reorder_todo(commits: &[TodoCommit], to_move: &HashSet<String>, before: Option<&str>) -> Result<Vec<TodoLine>> {
    let mut lines = Vec::new();
    let mut held: Vec<&TodoCommit> = Vec::new();
    let mut after: Vec<&TodoCommit> = Vec::new();
    let mut found = false;
    for commit in commits {
        if to_move.contains(&commit.sha) {
            if found {
                lines.push(pick(commit));
            } else {
                held.push(commit);
            }
            continue;
        }
        if before == Some(commit.sha.as_str()) {
            found = true;
            after.push(commit);
            lines.extend(held.iter().map(|held| pick(held)));
            continue;
        }
        if found {
            after.push(commit);
        } else {
            lines.push(pick(commit));
        }
    }
    lines.extend(after.into_iter().map(pick));
    if before.is_none() {
        lines.extend(held.into_iter().map(pick));
    } else if !found {
        return Err(Error::msg(t!("The commit to move next to isn't in the range being rebuilt.")));
    }
    Ok(lines)
}

pub fn squash_todo(commits: &[TodoCommit], to_squash: &HashSet<String>, onto: &str) -> Result<Vec<TodoLine>> {
    if to_squash.contains(onto) {
        return Err(Error::msg(t!("The commit to squash onto can't also be one of the commits being squashed.")));
    }
    let mut lines = Vec::new();
    let mut held: Vec<&TodoCommit> = Vec::new();
    let mut after: Vec<&TodoCommit> = Vec::new();
    let mut found = false;
    for commit in commits {
        if to_squash.contains(&commit.sha) {
            if found {
                lines.push(line(TodoAction::Squash, commit));
            } else {
                held.push(commit);
            }
            continue;
        }
        if commit.sha == onto {
            found = true;
            for (index, one) in held.iter().copied().chain([commit]).enumerate() {
                lines.push(line(if index == 0 { TodoAction::Pick } else { TodoAction::Squash }, one));
            }
            continue;
        }
        if found {
            after.push(commit);
        } else {
            lines.push(pick(commit));
        }
    }
    if !found {
        return Err(Error::msg(t!("The commit to squash onto isn't in the range being rebuilt.")));
    }
    lines.extend(after.into_iter().map(pick));
    Ok(lines)
}

pub fn todo_text(lines: &[TodoLine]) -> String {
    lines.iter().map(|line| format!("{} {} {}\n", line.action, line.sha, line.summary)).collect()
}

pub fn unchanged(commits: &[TodoCommit], lines: &[TodoLine]) -> bool {
    lines.len() == commits.len() && lines.iter().zip(commits).all(|(line, commit)| line.action == TodoAction::Pick && line.sha == commit.sha)
}

pub fn squash_message(to_squash: &[LogCommit], onto: &LogCommit) -> GitCommitMessage {
    let body = |commit: &LogCommit| text::trim(&without_co_authors(&commit.body, &commit.co_authors)).to_owned();
    let parts: Vec<String> = [body(onto)]
        .into_iter()
        .chain(to_squash.iter().map(|commit| format!("{}\n\n{}", text::trim(&commit.summary), body(commit))))
        .map(|part| text::trim(&part).to_owned())
        .filter(|part| !part.is_empty())
        .collect();
    let mut co_authors: Vec<&Person> = Vec::new();
    for person in [onto].into_iter().chain(to_squash).flat_map(|commit| &commit.co_authors) {
        if !co_authors.contains(&person) {
            co_authors.push(person);
        }
    }
    GitCommitMessage {
        summary: onto.summary.clone(),
        description: parts.join("\n\n"),
        co_authors: (!co_authors.is_empty()).then(|| co_authors.iter().map(|person| identity(&person.name, &person.email)).collect()),
    }
}
