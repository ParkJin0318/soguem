use jskit::{Result, num, text};
use serde::Serialize;
use shared_base::t;
use shared_protocol::GitFileStatus;

use crate::git_runner::{GitAt, git_error};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Person {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogCommit {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
    pub body: String,
    pub author: String,
    pub author_email: String,
    pub authored_at: i64,
    pub parents: Vec<String>,
    pub tags: Vec<String>,
    pub committer: String,
    pub committer_email: String,
    pub co_authors: Vec<Person>,
}

const FIELDS: usize = 12;

pub const LOG_FORMAT_ARGS: [&str; 2] = ["-z", "--format=%H%x00%h%x00%s%x00%b%x00%an%x00%ae%x00%at%x00%P%x00%D%x00%cn%x00%ce%x00%(trailers:unfold,only)"];

pub(crate) fn whole_number(text: &str) -> i64 {
    let value = num::parse(text);
    if value.is_finite() { value as i64 } else { 0 }
}

pub async fn read_commits(git: &GitAt, args: &[&str]) -> Vec<LogCommit> {
    let mut all = vec!["log"];
    all.extend(LOG_FORMAT_ARGS);
    all.push("--no-show-signature");
    all.extend_from_slice(args);
    all.push("--");
    git.optional(&all).await.map(|output| parse_log(&output)).unwrap_or_default()
}

pub async fn require_commit(git: &GitAt, sha: &str) -> Result<LogCommit> {
    read_commits(git, &["-1", sha]).await.into_iter().next().ok_or_else(|| git_error(t!("Couldn't find the commit.")))
}

pub fn parse_log(output: &str) -> Vec<LogCommit> {
    let records: Vec<&str> = output.split('\0').collect();
    let mut commits = Vec::new();
    for record in records.as_chunks::<FIELDS>().0 {
        let id = text::trim(record[0]);
        if !(40..=64).contains(&id.len()) || !id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
            continue;
        }
        let parents = text::trim(record[7]);
        commits.push(LogCommit {
            sha: id.to_owned(),
            short_sha: record[1].to_owned(),
            summary: record[2].to_owned(),
            body: record[3].trim_end_matches('\n').to_owned(),
            author: record[4].to_owned(),
            author_email: record[5].to_owned(),
            authored_at: whole_number(record[6]),
            parents: if parents.is_empty() { Vec::new() } else { parents.split(' ').map(str::to_owned).collect() },
            tags: record[8].split(", ").filter_map(|name| name.strip_prefix("tag: ")).map(str::to_owned).collect(),
            committer: record[9].to_owned(),
            committer_email: record[10].to_owned(),
            co_authors: co_author_trailers(record[11]),
        });
    }
    commits
}

pub fn co_author_trailers(trailers: &str) -> Vec<Person> {
    trailers
        .split('\n')
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            if text::trim(key).to_lowercase() != "co-authored-by" {
                return None;
            }
            parse_person(text::trim(value))
        })
        .collect()
}

pub fn parse_person(text: &str) -> Option<Person> {
    let found = js!(r"^(.*?)\s+<(.*?)>").captures(text).ok()??;
    Some(Person { name: found[1].to_owned(), email: found[2].to_owned() })
}

pub fn without_co_authors(body: &str, co_authors: &[Person]) -> String {
    if co_authors.is_empty() {
        return body.to_owned();
    }
    let mut left = co_authors.to_vec();
    let mut lines: Vec<&str> = body.split('\n').collect();
    for index in (0..lines.len()).rev() {
        if left.is_empty() {
            break;
        }
        let Some(person) = co_author_trailers(lines[index]).into_iter().next() else { continue };
        let Some(found) = left.iter().position(|candidate| *candidate == person) else { continue };
        left.remove(found);
        lines.remove(index);
    }
    text::trim(&lines.join("\n")).to_owned()
}

pub fn parse_ident(output: &str) -> Option<Person> {
    let found = js!(r"^(.*?)\s*<([^>]*)>").captures(text::trim(output)).ok()??;
    Some(Person { name: found[1].to_owned(), email: found[2].to_owned() })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitFile {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: GitFileStatus,
    pub added: i64,
    pub removed: i64,
    pub binary: bool,
}

pub fn parse_raw_numstat(output: &str) -> Vec<CommitFile> {
    let mut tokens = output.split('\0');
    let mut files: Vec<CommitFile> = Vec::new();
    let mut counted = 0;
    while let Some(token) = tokens.next() {
        let token = token.trim_start_matches('\n');
        if token.is_empty() {
            continue;
        }
        if token.starts_with(':') {
            let code = token.rsplit(' ').next().unwrap_or("M");
            let old_path = if code.starts_with(['R', 'C']) { tokens.next() } else { None };
            let Some(path) = tokens.next() else { break };
            files.push(CommitFile {
                path: path.to_owned(),
                old_path: old_path.map(str::to_owned),
                status: raw_status(code),
                added: 0,
                removed: 0,
                binary: false,
            });
            continue;
        }
        let Some(Some(found)) = js!(r"^(\d+|-)\t(\d+|-)\t").captures(token).ok() else { continue };
        let file = files.get_mut(counted);
        counted += 1;
        let Some(file) = file else { continue };
        if &found[1] == "-" || &found[2] == "-" {
            file.binary = true;
        } else {
            file.added = whole_number(&found[1]);
            file.removed = whole_number(&found[2]);
        }
        if file.old_path.is_some() && token.ends_with('\t') {
            tokens.next();
            tokens.next();
        }
    }
    files
}

fn raw_status(code: &str) -> GitFileStatus {
    match code.as_bytes().first() {
        Some(b'A') => GitFileStatus::Added,
        Some(b'D') => GitFileStatus::Deleted,
        Some(b'R') => GitFileStatus::Renamed,
        Some(b'C') => GitFileStatus::Copied,
        Some(b'U') => GitFileStatus::Conflicted,
        _ => GitFileStatus::Modified,
    }
}

pub fn change_label(added: i64, removed: i64, binary: bool) -> String {
    if binary { t!("Binary") } else { format!("+{added} −{removed}") }
}

impl CommitFile {
    pub fn change_label(&self) -> String {
        change_label(self.added, self.removed, self.binary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 형식은_열두_칸이다() {
        assert_eq!(LOG_FORMAT_ARGS[1].split("%x00").count(), FIELDS);
    }
}
