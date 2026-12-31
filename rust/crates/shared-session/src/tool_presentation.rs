use jskit::text;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shared_base::{last_path_component, prefix_characters, t};

use crate::ansi::{Ansi, AnsiSpan};
use crate::json_value::{jget, jobj, jstr, jstring};
use crate::{ToolDiff, ToolInputFacts};

jskit::string_enum! {
    pub enum DiffLineKind { Context = "context", Removed = "removed", Added = "added", Gap = "gap" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub id: i64,
    pub kind: DiffLineKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_number: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_number: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOutput {
    pub lines: Vec<Vec<AnsiSpan>>,
    pub omitted: usize,
}

type RawLine<'a> = (DiffLineKind, &'a str);

const SUMMARY_KEYS: [&str; 9] = ["description", "command", "file_path", "path", "pattern", "query", "url", "skill", "title"];
const GAP: RawLine<'static> = (DiffLineKind::Gap, "");

pub struct ToolPresentation;

impl ToolPresentation {
    pub const DIFF_LINES: usize = 400;
    pub const OUTPUT_LINES: usize = 200;

    pub fn title(name: &str) -> String {
        name.strip_prefix("mcp__").map_or_else(|| name.to_owned(), |rest| rest.replace("__", " · "))
    }

    pub fn summary(_name: &str, input: &Value, facts: Option<&ToolInputFacts>) -> Option<String> {
        if let Some(summary) = facts.and_then(|facts| facts.summary.as_ref()).filter(|summary| !summary.is_empty()) {
            return Some(summary.clone());
        }
        let object = jobj(input)?;
        let filled = |key: &str| object.get(key).and_then(Value::as_str).filter(|value| !value.is_empty());
        for key in SUMMARY_KEYS {
            if let Some(value) = filled(key) {
                return Some(if key == "file_path" { last_path_component(value) } else { value }.to_owned());
            }
        }
        let mut keys: Vec<&String> = object.keys().collect();
        keys.sort_by(|left, right| text::compare(left, right));
        keys.into_iter().find_map(|key| filled(key)).map(str::to_owned)
    }

    pub fn one_line(name: &str, input: &Value, facts: Option<&ToolInputFacts>) -> String {
        Self::summary(name, input, facts).map_or_else(|| name.to_owned(), |summary| format!("{name} — {}", prefix_characters(&summary, 80)))
    }

    pub fn command(input: &Value, facts: Option<&ToolInputFacts>) -> Option<String> {
        facts.and_then(|facts| facts.command.clone()).or_else(|| jstring(jget(input, &["command"])))
    }

    pub fn file_path(input: &Value, facts: Option<&ToolInputFacts>) -> Option<String> {
        let path = facts.and_then(|facts| facts.path.as_deref());
        path.or_else(|| jstr(jget(input, &["file_path"]))).or_else(|| jstr(jget(input, &["path"]))).map(str::to_owned)
    }

    pub fn url(input: &Value, facts: Option<&ToolInputFacts>) -> Option<String> {
        facts.and_then(|facts| facts.url.clone()).or_else(|| jstring(jget(input, &["url"])))
    }

    pub fn diff(diffs: Option<&[ToolDiff]>, max_lines: usize) -> Option<Vec<DiffLine>> {
        let diffs = diffs.filter(|diffs| !diffs.is_empty())?;
        let mut lines = Vec::new();
        for (offset, change) in diffs.iter().enumerate() {
            if offset > 0 {
                lines.push(GAP);
            }
            match &change.old_text {
                None => lines.extend(Self::split_lines(&change.new_text).into_iter().map(|line| (DiffLineKind::Added, line))),
                Some(old) => line_diff(old, &change.new_text, &mut lines),
            }
        }
        Some(number(&lines, max_lines))
    }

    pub fn split_lines(text: &str) -> Vec<&str> {
        let mut lines: Vec<&str> = text.split('\n').collect();
        if lines.last() == Some(&"") {
            lines.pop();
        }
        lines
    }

    pub fn output(text: &str, max_lines: usize) -> ToolOutput {
        let mut lines = Ansi::lines(text);
        let omitted = lines.len().saturating_sub(max_lines);
        lines.truncate(max_lines);
        ToolOutput { lines, omitted }
    }

    pub fn output_tail(text: &str, tail_lines: usize) -> ToolOutput {
        let mut lines = Ansi::lines(text);
        let omitted = lines.len().saturating_sub(tail_lines);
        lines.drain(..omitted);
        ToolOutput { lines, omitted }
    }
}

fn number(lines: &[RawLine<'_>], max_lines: usize) -> Vec<DiffLine> {
    let line = |id: usize, kind, text: String| DiffLine { id: id as i64, kind, text, old_number: None, new_number: None };
    let mut result: Vec<DiffLine> = lines.iter().take(max_lines).enumerate().map(|(id, (kind, text))| line(id, *kind, (*text).to_owned())).collect();
    if lines.len() > max_lines {
        let more = t!("… {linesCount, plural, one {# more line} other {# more lines}}", linesCount = lines.len() - max_lines);
        result.push(line(max_lines, DiffLineKind::Gap, more));
    }
    result
}

fn line_diff<'a>(old: &'a str, replacement: &'a str, out: &mut Vec<RawLine<'a>>) {
    const CONTEXT: usize = 3;
    let a = ToolPresentation::split_lines(old);
    let b = ToolPresentation::split_lines(replacement);
    let head = a.iter().zip(&b).take_while(|(left, right)| left == right).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(left, right)| left == right).count();
    if head > CONTEXT {
        out.push(GAP);
    }
    out.extend(a[head.saturating_sub(CONTEXT)..head].iter().map(|line| (DiffLineKind::Context, *line)));
    lcs(&a[head..a.len() - tail], &b[head..b.len() - tail], out);
    out.extend(a[a.len() - tail..].iter().take(CONTEXT).map(|line| (DiffLineKind::Context, *line)));
    if tail > CONTEXT {
        out.push(GAP);
    }
}

fn lcs<'a>(a: &[&'a str], b: &[&'a str], out: &mut Vec<RawLine<'a>>) {
    let (mut i, mut j) = (0, 0);
    if a.len() * b.len() <= 250_000 {
        let width = b.len() + 1;
        let mut table = vec![0u32; (a.len() + 1) * width];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                table[i * width + j] = if a[i] == b[j] { table[(i + 1) * width + j + 1] + 1 } else { table[(i + 1) * width + j].max(table[i * width + j + 1]) };
            }
        }
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                out.push((DiffLineKind::Context, a[i]));
                i += 1;
                j += 1;
            } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
                out.push((DiffLineKind::Removed, a[i]));
                i += 1;
            } else {
                out.push((DiffLineKind::Added, b[j]));
                j += 1;
            }
        }
    }
    out.extend(a[i..].iter().map(|line| (DiffLineKind::Removed, *line)));
    out.extend(b[j..].iter().map(|line| (DiffLineKind::Added, *line)));
}
