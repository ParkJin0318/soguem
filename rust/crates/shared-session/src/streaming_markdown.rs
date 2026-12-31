use jskit::text::is_space;
use serde::{Deserialize, Serialize};
use shared_base::{trim_whitespaces, trim_whitespaces_and_newlines};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkdownChunks {
    pub done: Vec<String>,
    pub tail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FencedCode {
    pub language: String,
    pub code: String,
}

fn is_blank(text: &str) -> bool {
    trim_whitespaces_and_newlines(text).is_empty()
}

fn is_blank_line(line: &str) -> bool {
    trim_whitespaces(line).is_empty()
}

fn fence_marker(line: &str) -> Option<&str> {
    let line = line.trim_start_matches(' ');
    (line.starts_with("```") || line.starts_with("~~~")).then(|| &line[..3])
}

fn without_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('`') {
        let Some(close) = rest[open + 1..].find('`') else { break };
        out.push_str(&rest[..open]);
        rest = &rest[open + close + 2..];
    }
    out.push_str(rest);
    out
}

fn details_depth_change(line: &str) -> i64 {
    if !line.contains('<') {
        return 0;
    }
    let line = without_inline_code(line);
    line.split('<')
        .skip(1)
        .map(|tag| {
            let (name, change) = tag.strip_prefix('/').map_or((tag, 1), |name| (name, -1));
            let named = name.strip_prefix("details").is_some_and(|rest| rest.starts_with(|c| c == '>' || is_space(c)));
            if named { change } else { 0 }
        })
        .sum()
}

fn has_footnote_definition(text: &str) -> bool {
    text.match_indices("[^").any(|(at, _)| {
        let before = &text[..at];
        let line = before.trim_end_matches(' ');
        let name = &text[at + 2..];
        before.len() - line.len() <= 3
            && (line.is_empty() || line.ends_with(['\n', '\r', '\u{2028}', '\u{2029}']))
            && name.find(|c| c == ']' || is_space(c)).is_some_and(|end| end > 0 && name[end..].starts_with("]:"))
    })
}

pub struct StreamingMarkdown;

impl StreamingMarkdown {
    pub fn split(text: &str) -> MarkdownChunks {
        if has_footnote_definition(text) {
            return MarkdownChunks { done: Vec::new(), tail: if is_blank(text) { String::new() } else { text.to_owned() } };
        }
        let mut done: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut fence: Option<&str> = None;
        let mut details = 0;
        for line in text.split('\n') {
            let mut closed_fence = false;
            if let Some(open) = fence {
                if line.trim_start_matches(' ').starts_with(open) {
                    fence = None;
                    closed_fence = true;
                }
            } else if let Some(marker) = fence_marker(line) {
                if details == 0 && !is_blank(&current) {
                    done.push(std::mem::take(&mut current));
                }
                fence = Some(marker);
            } else {
                details = (details + details_depth_change(line)).max(0);
            }
            let ends_block = fence.is_none() && !closed_fence && is_blank_line(line);
            if ends_block && is_blank(&current) {
                current.clear();
                continue;
            }
            current.push_str(line);
            current.push('\n');
            if details == 0 && (closed_fence || ends_block) {
                done.push(std::mem::take(&mut current));
            }
        }
        if !text.ends_with('\n') && current.ends_with('\n') {
            current.pop();
        }
        if is_blank(&current) {
            current.clear();
        }
        MarkdownChunks { done, tail: current }
    }

    pub fn fenced_code(block: &str) -> Option<FencedCode> {
        let trimmed = trim_whitespaces_and_newlines(block);
        let marker = fence_marker(trimmed)?;
        let (opening, body) = trimmed.split_once('\n').map_or((trimmed, None), |(opening, body)| (opening, Some(body)));
        let language = trim_whitespaces(&opening[3..]).split(' ').find(|part| !part.is_empty()).unwrap_or_default();
        let code = body.map_or("", |body| {
            let (rest, last) = body.rsplit_once('\n').unwrap_or(("", body));
            if trim_whitespaces(last).starts_with(marker) { rest } else { body }
        });
        Some(FencedCode { language: language.to_owned(), code: code.to_owned() })
    }

    pub fn auto_close(tail: &str) -> String {
        let mut text = tail.to_owned();
        if tail.split('\n').filter(|line| fence_marker(line).is_some()).count() % 2 == 1 {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str("```");
            return text;
        }
        let last = tail.rsplit('\n').next().unwrap_or_default();
        if last.matches('`').count() % 2 == 1 {
            text.push('`');
        } else if last.matches("**").count() % 2 == 1 {
            text.push_str("**");
        }
        text
    }
}
