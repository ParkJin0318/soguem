use std::collections::HashMap;
use std::fmt;

use jskit::regex::RegexExt;
use jskit::{re, text};
use serde::{Deserialize, Serialize};
use shared_base::t;

use crate::tool_presentation::{DiffLine, DiffLineKind, ToolPresentation};

jskit::string_enum! {
    pub enum ChangedFileStatus { Modified = "modified", Added = "added", Deleted = "deleted", Renamed = "renamed", Untracked = "untracked" }
    pub enum ReviewSide { Old = "old", New = "new" }
    pub enum FileTreeKind { File = "file", Directory = "directory" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub status: ChangedFileStatus,
    pub added: i64,
    pub removed: i64,
    pub is_binary: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffSection {
    pub file: ChangedFile,
    pub raw: String,
}

fn strip_prefix(path: &str) -> String {
    let plain = SessionChangesParser::unquote(path);
    match plain.strip_prefix("a/").or_else(|| plain.strip_prefix("b/")) {
        Some(rest) => rest.to_owned(),
        None => plain,
    }
}

fn file_of(raw: &str) -> Option<ChangedFile> {
    let (header, body) = raw.split_once("\n@@").unwrap_or((raw, ""));
    let mut path = None;
    let mut old_path = None;
    let mut status = ChangedFileStatus::Modified;
    let mut is_binary = false;
    for line in header.split('\n') {
        if let Some(name) = line.strip_prefix("+++ ") {
            if name != "/dev/null" {
                path = Some(strip_prefix(name));
            }
        } else if let Some(name) = line.strip_prefix("--- ") {
            if name != "/dev/null" {
                old_path = Some(strip_prefix(name));
            }
        } else if line.starts_with("new file mode") {
            status = ChangedFileStatus::Added;
        } else if line.starts_with("deleted file mode") {
            status = ChangedFileStatus::Deleted;
        } else if let Some(name) = line.strip_prefix("rename from ") {
            status = ChangedFileStatus::Renamed;
            old_path = Some(SessionChangesParser::unquote(name));
        } else if let Some(name) = line.strip_prefix("rename to ") {
            path = Some(SessionChangesParser::unquote(name));
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            is_binary = true;
        }
    }
    if path.is_none() && old_path.is_none() {
        let first = header.split('\n').next().unwrap_or_default();
        path = Some(re!(r#"^diff --git (?:"?a/([^\n\r\x{2028}\x{2029}]+?)"?) (?:"?b/([^\n\r\x{2028}\x{2029}]+?)"?)$"#).group(first, 2)?);
    }
    let path = path.or_else(|| old_path.clone())?;
    let changed = |marker: char| body.split('\n').skip(1).filter(|line| line.starts_with(marker)).count() as i64;
    Some(ChangedFile {
        old_path: old_path.filter(|old| status == ChangedFileStatus::Renamed && *old != path),
        path,
        status,
        added: changed('+'),
        removed: changed('-'),
        is_binary,
    })
}

fn diff_line(id: usize, kind: DiffLineKind, text: String, old_number: Option<i64>, new_number: Option<i64>) -> DiffLine {
    DiffLine { id: id as i64, kind, text, old_number, new_number }
}

pub struct SessionChangesParser;

impl SessionChangesParser {
    pub const MAX_LINES: usize = 4000;

    pub fn sections(output: &str) -> Vec<DiffSection> {
        let mut starts: Vec<usize> = output.match_indices("\ndiff --git ").map(|(at, _)| at + 1).collect();
        if output.starts_with("diff --git ") {
            starts.insert(0, 0);
        }
        let ends = starts.iter().skip(1).copied().chain([output.len()]);
        starts
            .iter()
            .zip(ends)
            .filter_map(|(start, end)| Some(DiffSection { file: file_of(&output[*start..end])?, raw: output[*start..end].to_owned() }))
            .collect()
    }

    pub fn lines(raw: &str, max_lines: usize) -> Vec<DiffLine> {
        let mut result = Vec::new();
        let (mut old, mut next) = (0, 0);
        let mut in_hunk = false;
        for line in raw.split('\n') {
            if line.starts_with("@@ ")
                && let Some(hunk) = re!(r"^@@ -([0-9]+)(?:,[0-9]+)? \+([0-9]+)(?:,[0-9]+)? @@").captures(line).ok().flatten()
            {
                if in_hunk {
                    result.push(diff_line(result.len(), DiffLineKind::Gap, String::new(), None, None));
                }
                let number = |index: usize| hunk.get(index).and_then(|digits| digits.as_str().parse::<i64>().ok()).unwrap_or(0);
                (old, next) = (number(1), number(2));
                in_hunk = true;
                continue;
            }
            if !in_hunk {
                continue;
            }
            let id = result.len();
            if id >= max_lines {
                result.push(diff_line(id, DiffLineKind::Gap, t!("… more"), None, None));
                return result;
            }
            if let Some(text) = line.strip_prefix('+') {
                result.push(diff_line(id, DiffLineKind::Added, text.to_owned(), None, Some(next)));
                next += 1;
            } else if let Some(text) = line.strip_prefix('-') {
                result.push(diff_line(id, DiffLineKind::Removed, text.to_owned(), Some(old), None));
                old += 1;
            } else if let Some(text) = line.strip_prefix(' ') {
                result.push(diff_line(id, DiffLineKind::Context, text.to_owned(), Some(old), Some(next)));
                old += 1;
                next += 1;
            }
        }
        result
    }

    pub fn lines_of_new_file(content: &str, max_lines: usize) -> Vec<DiffLine> {
        let all = ToolPresentation::split_lines(content);
        let mut result: Vec<DiffLine> = all
            .iter()
            .take(max_lines)
            .enumerate()
            .map(|(index, text)| diff_line(index, DiffLineKind::Added, (*text).to_owned(), None, Some(index as i64 + 1)))
            .collect();
        if all.len() > max_lines {
            let more = t!("… {allCount, plural, one {# more line} other {# more lines}}", allCount = all.len() - max_lines);
            result.push(diff_line(max_lines, DiffLineKind::Gap, more, None, None));
        }
        result
    }

    pub fn sorted(files: &[ChangedFile]) -> Vec<ChangedFile> {
        let mut files = files.to_vec();
        files.sort_by(|left, right| text::compare(&left.path, &right.path));
        files
    }

    pub fn unquote(path: &str) -> String {
        if !path.starts_with('"') || !path.ends_with('"') {
            return path.to_owned();
        }
        let inner = path.get(1..path.len() - 1).unwrap_or_default().as_bytes();
        let mut bytes = Vec::with_capacity(inner.len());
        let mut index = 0;
        while let Some(byte) = inner.get(index) {
            index += 1;
            if *byte != b'\\' {
                bytes.push(*byte);
                continue;
            }
            if let Some(octal) = inner.get(index..index + 3).filter(|digits| digits.iter().all(|digit| (b'0'..=b'7').contains(digit))) {
                bytes.push(octal.iter().fold(0u32, |value, digit| value * 8 + u32::from(digit - b'0')) as u8);
                index += 3;
                continue;
            }
            bytes.extend(inner.get(index).map(|next| match next {
                b'n' => b'\n',
                b't' => b'\t',
                other => *other,
            }));
            index += 1;
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    pub fn status_label(status: ChangedFileStatus) -> String {
        match status {
            ChangedFileStatus::Modified => t!("Modified"),
            ChangedFileStatus::Added => t!("Added"),
            ChangedFileStatus::Deleted => t!("Deleted"),
            ChangedFileStatus::Renamed => t!("Renamed"),
            ChangedFileStatus::Untracked => t!("New file"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<ReviewSide>,
    pub line_text: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewAnchor {
    pub side: ReviewSide,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
}

pub fn review_anchor(line: &DiffLine) -> ReviewAnchor {
    if line.kind == DiffLineKind::Removed {
        ReviewAnchor { side: ReviewSide::Old, line: line.old_number }
    } else {
        ReviewAnchor { side: ReviewSide::New, line: line.new_number }
    }
}

pub fn review_anchor_key(side: Option<ReviewSide>, line: Option<i64>) -> String {
    format!("{}:{}", side.unwrap_or(ReviewSide::New), line.map(|line| line.to_string()).unwrap_or_default())
}

pub fn review_where(path: &str, line: Option<i64>, side: Option<ReviewSide>) -> String {
    match line {
        None => path.to_owned(),
        Some(line) if side == Some(ReviewSide::Old) => t!("{path}:{line} (deleted line)", path = path, line = line),
        Some(line) => format!("{path}:{line}"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ChangesScope {
    Base,
    Uncommitted,
    Commit(String),
}

impl ChangesScope {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "base" => Some(ChangesScope::Base),
            "uncommitted" => Some(ChangesScope::Uncommitted),
            _ => {
                let sha = value.strip_prefix("commit:")?;
                let hex = sha.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
                (hex && (7..=40).contains(&sha.len())).then(|| ChangesScope::Commit(sha.to_owned()))
            }
        }
    }
}

impl fmt::Display for ChangesScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChangesScope::Base => f.write_str("base"),
            ChangesScope::Uncommitted => f.write_str("uncommitted"),
            ChangesScope::Commit(sha) => write!(f, "commit:{sha}"),
        }
    }
}

impl From<ChangesScope> for String {
    fn from(scope: ChangesScope) -> Self {
        scope.to_string()
    }
}

impl TryFrom<String> for ChangesScope {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        ChangesScope::parse(&value).ok_or(value)
    }
}

pub fn is_changes_scope(value: &str) -> bool {
    ChangesScope::parse(value).is_some()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangesScopeOption {
    pub value: ChangesScope,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionChangesState {
    pub available: bool,
    pub files: Vec<ChangedFile>,
    pub added: i64,
    pub removed: i64,
    pub stamp: String,
    pub comments: Vec<ReviewComment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<ChangesScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_options: Option<Vec<ChangesScopeOption>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncommitted: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub path: String,
    pub content: String,
    pub truncated: bool,
    pub is_binary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTreeNode {
    pub name: String,
    pub path: String,
    pub kind: FileTreeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<FileTreeNode>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFileTree {
    pub nodes: Vec<FileTreeNode>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SessionFileSaveReply {
    Saved { stamp: String },
    Conflict { conflict: bool },
}

#[derive(Default)]
struct Folder<'a> {
    files: Vec<&'a str>,
    folders: HashMap<&'a str, Folder<'a>>,
}

impl Folder<'_> {
    fn nodes(self, parent: &str) -> Vec<FileTreeNode> {
        let Folder { mut files, folders } = self;
        let path_of = |name: &str| if parent.is_empty() { name.to_owned() } else { format!("{parent}/{name}") };
        let mut folders: Vec<_> = folders.into_iter().collect();
        folders.sort_by(|(left, _), (right, _)| text::compare(left, right));
        files.sort_by(|left, right| text::compare(left, right));
        files.dedup();
        let folders = folders.into_iter().map(|(name, folder)| {
            let path = path_of(name);
            FileTreeNode { name: name.to_owned(), kind: FileTreeKind::Directory, children: Some(folder.nodes(&path)), path }
        });
        let files = files.iter().map(|name| FileTreeNode { name: (*name).to_owned(), path: path_of(name), kind: FileTreeKind::File, children: None });
        folders.chain(files).collect()
    }
}

pub fn file_tree<T: AsRef<str>>(paths: &[T]) -> Vec<FileTreeNode> {
    let mut root = Folder::default();
    for path in paths {
        let mut parts: Vec<&str> = path.as_ref().split('/').filter(|part| !part.is_empty()).collect();
        let Some(file) = parts.pop() else { continue };
        parts.into_iter().fold(&mut root, |folder, part| folder.folders.entry(part).or_default()).files.push(file);
    }
    root.nodes("")
}
