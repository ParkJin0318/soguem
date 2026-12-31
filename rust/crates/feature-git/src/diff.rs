use jskit::{num, text};
use serde::Serialize;
use shared_protocol::GitDiffLine;
use shared_session::DiffLineKind;

use crate::wyhash::hash_text;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HunkLine {
    pub id: i64,
    pub kind: DiffLineKind,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_number: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_number: Option<i64>,
    pub no_newline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub id: i64,
    pub old_start: i64,
    pub new_start: i64,
    pub heading: String,
    pub lines: Vec<HunkLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LineEndings {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedDiff {
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    pub version: String,
    pub truncated: bool,
    pub too_long: bool,
    pub size: usize,
    pub header: DiffHeader,
    pub lossy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_endings: Option<LineEndings>,
    pub hidden_bidi: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHeader {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_mode: Option<String>,
    pub created: bool,
    pub deleted: bool,
    pub renamed: bool,
}

const MAX_LINES: usize = 20_000;
const MAX_LINE_CHARACTERS: usize = 5_000;
pub const SUBMODULE_MODE: &str = "160000";

fn hides_direction(text: &str) -> bool {
    text.chars().any(|char| matches!(char, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
}

fn hunk_line(line: &str) -> Option<(i64, i64, String)> {
    if !line.starts_with("@@ -") {
        return None;
    }
    let found = js!(r"^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$").captures(line).ok()??;
    Some((num::parse(&found[1]) as i64, num::parse(&found[2]) as i64, found[3].to_owned()))
}

pub fn parse_diff(output: &str, lossy: bool, stderr: Option<&str>) -> ParsedDiff {
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut binary = false;
    let mut truncated = false;
    let mut too_long = false;
    let mut hidden_bidi = false;
    let mut header = DiffHeader::default();
    let mut id = 0;
    let mut old = 0;
    let mut next = 0;
    let mut count = 0;
    let mut body: Vec<&str> = Vec::new();
    for line in output.split('\n') {
        if let Some((old_start, new_start, heading)) = hunk_line(line) {
            if count >= MAX_LINES {
                truncated = true;
                break;
            }
            old = old_start;
            next = new_start;
            hunks.push(Hunk { id, old_start, new_start, heading, lines: Vec::new() });
            id += 1;
            body.push(line);
            continue;
        }
        let Some(current) = hunks.last_mut() else {
            read_header(&mut header, line);
            if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
                binary = true;
            }
            continue;
        };
        let kind = match line.as_bytes().first() {
            Some(b'\\') => {
                if let Some(last) = current.lines.last_mut() {
                    last.no_newline = true;
                }
                body.push(line);
                continue;
            }
            Some(b'+') => DiffLineKind::Added,
            Some(b'-') => DiffLineKind::Removed,
            Some(b' ') => DiffLineKind::Context,
            _ => continue,
        };
        if count >= MAX_LINES {
            truncated = true;
            break;
        }
        let content = &line[1..];
        if content.len() > MAX_LINE_CHARACTERS && text::len(content) > MAX_LINE_CHARACTERS {
            too_long = true;
        }
        hidden_bidi = hidden_bidi || hides_direction(content);
        current.lines.push(HunkLine {
            id,
            kind,
            text: content.to_owned(),
            old_number: (kind != DiffLineKind::Added).then_some(old),
            new_number: (kind != DiffLineKind::Removed).then_some(next),
            no_newline: false,
        });
        id += 1;
        old += i64::from(kind != DiffLineKind::Added);
        next += i64::from(kind != DiffLineKind::Removed);
        count += 1;
        body.push(line);
    }
    let endings = stderr.and_then(|stderr| js!(r"', (CRLF|CR|LF) will be replaced by (CRLF|CR|LF) the ").captures(stderr).ok().flatten());
    ParsedDiff {
        binary,
        hunks,
        version: hash_text(&body.join("\n")),
        truncated,
        too_long,
        size: text::len(output),
        header,
        lossy,
        line_endings: endings.map(|found| LineEndings { from: found[1].to_owned(), to: found[2].to_owned() }),
        hidden_bidi,
    }
}

fn read_header(header: &mut DiffHeader, line: &str) {
    if let Ok(Some(found)) = js!(r"^(old mode|new mode|new file mode|deleted file mode) (\d{6})$").captures(line) {
        let mode = Some(found[2].to_owned());
        match &found[1] {
            "old mode" => header.old_mode = mode,
            "new mode" => header.new_mode = mode,
            "new file mode" => {
                header.new_mode = mode;
                header.created = true;
            }
            _ => {
                header.old_mode = mode;
                header.deleted = true;
            }
        }
        return;
    }
    if line.starts_with("rename from ") || line.starts_with("copy from ") {
        header.renamed = true;
        return;
    }
    if let Ok(Some(found)) = js!(r"^index [0-9a-f]+\.\.[0-9a-f]+ (\d{6})$").captures(line) {
        header.old_mode.get_or_insert_with(|| found[1].to_owned());
        header.new_mode.get_or_insert_with(|| found[1].to_owned());
    }
}

pub fn is_submodule_diff(diff: &ParsedDiff) -> bool {
    diff.header.old_mode.as_deref() == Some(SUBMODULE_MODE) || diff.header.new_mode.as_deref() == Some(SUBMODULE_MODE)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SubmoduleCommits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    pub dirty: bool,
}

pub fn submodule_commits(diff: &ParsedDiff) -> SubmoduleCommits {
    let mut commits = SubmoduleCommits::default();
    for line in diff.hunks.iter().flat_map(|hunk| &hunk.lines) {
        let Some(Some(found)) = js!(r"^Subproject commit ([0-9a-f]+)(-dirty)?$").captures(&line.text).ok() else { continue };
        let sha = Some(found[1].to_owned());
        if line.kind == DiffLineKind::Removed {
            commits.before = sha;
        } else if line.kind == DiffLineKind::Added {
            commits.after = sha;
            commits.dirty = commits.dirty || found.get(2).is_some();
        }
    }
    commits
}

pub fn selectable_lines(diff: &ParsedDiff) -> Vec<i64> {
    diff.hunks.iter().flat_map(|hunk| &hunk.lines).filter(|line| line.kind != DiffLineKind::Context).map(|line| line.id).collect()
}

pub fn diff_lines(diff: &ParsedDiff, included: Option<&dyn Fn(i64) -> bool>) -> Vec<GitDiffLine> {
    let mut rows = Vec::new();
    for (index, hunk) in diff.hunks.iter().enumerate() {
        let heading = if hunk.heading.is_empty() { String::new() } else { format!(" {}", hunk.heading) };
        rows.push(GitDiffLine {
            id: hunk.id,
            kind: DiffLineKind::Gap,
            text: format!("@@ -{} +{} @@{heading}", hunk.old_start, hunk.new_start),
            old_number: None,
            new_number: None,
            hunk: Some(index as i64),
            included: None,
        });
        rows.extend(hunk.lines.iter().map(|line| GitDiffLine {
            id: line.id,
            kind: line.kind,
            text: line.text.clone(),
            old_number: line.old_number,
            new_number: line.new_number,
            hunk: Some(index as i64),
            included: included.filter(|_| line.kind != DiffLineKind::Context).map(|included| included(line.id)),
        }));
    }
    rows
}

fn hunk_header(old_start: i64, old_count: i64, new_start: i64, new_count: i64) -> String {
    let side = |start: i64, count: i64| if count == 1 { start.to_string() } else { format!("{start},{count}") };
    format!("@@ -{} +{} @@\n", side(old_start, old_count), side(new_start, new_count))
}

fn patch_body(diff: &ParsedDiff, mark: impl Fn(&HunkLine) -> Option<char>, starts: impl Fn(&Hunk) -> (i64, i64)) -> String {
    let mut patch = String::new();
    for hunk in &diff.hunks {
        let mut buffer = String::new();
        let mut before_count = 0;
        let mut after_count = 0;
        let mut changed = false;
        for line in &hunk.lines {
            let Some(head) = mark(line) else { continue };
            buffer.push(head);
            buffer.push_str(&line.text);
            buffer.push('\n');
            before_count += i64::from(head != '+');
            after_count += i64::from(head != '-');
            changed = changed || head != ' ';
            if line.no_newline {
                buffer.push_str("\\ No newline at end of file\n");
            }
        }
        if !changed {
            continue;
        }
        let (before, after) = starts(hunk);
        patch.push_str(&hunk_header(before, before_count, after, after_count));
        patch.push_str(&buffer);
    }
    patch
}

pub fn format_patch(path: &str, is_new: bool, diff: &ParsedDiff, included: impl Fn(i64) -> bool) -> Option<String> {
    let patch = patch_body(
        diff,
        |line| match line.kind {
            DiffLineKind::Context => Some(' '),
            DiffLineKind::Added if included(line.id) => Some('+'),
            DiffLineKind::Added => None,
            _ if included(line.id) => Some('-'),
            _ => (!is_new).then_some(' '),
        },
        |hunk| (hunk.old_start, hunk.new_start),
    );
    if patch.is_empty() {
        return None;
    }
    let before = if is_new { "/dev/null".to_owned() } else { format!("a/{path}") };
    Some(format!("--- {before}\n+++ b/{path}\n{patch}"))
}

pub fn format_discard_patch(path: &str, diff: &ParsedDiff, selected: impl Fn(i64) -> bool) -> Option<String> {
    let patch = patch_body(
        diff,
        |line| match line.kind {
            DiffLineKind::Context => Some(' '),
            DiffLineKind::Added => Some(if selected(line.id) { '-' } else { ' ' }),
            _ => selected(line.id).then_some('+'),
        },
        |hunk| (hunk.new_start, hunk.old_start),
    );
    if patch.is_empty() {
        return None;
    }
    Some(format!("--- a/{path}\n+++ b/{path}\n{patch}"))
}
