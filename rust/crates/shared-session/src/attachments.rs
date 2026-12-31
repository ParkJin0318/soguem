use std::borrow::Cow;

use jskit::{re, text};
use serde::{Deserialize, Serialize};
use shared_base::t;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedFile {
    pub path: String,
    pub directory: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedSnippet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitAttachments {
    pub text: String,
    pub files: Vec<AttachedFile>,
    pub snippets: Vec<AttachedSnippet>,
}

fn with_line_breaks<'a>(value: &'a str, replacement: &str) -> Cow<'a, str> {
    re!(r"\r\n?|[\n\x{2028}\x{2029}]").replace_all(value, replacement)
}

pub fn file_mention(file: &AttachedFile) -> String {
    let path = file.path.replace('"', "");
    format!("@\"{}{}\"", path.trim_end_matches(['/', '\\']), if file.directory { "/" } else { "" })
}

pub fn snippet_block(snippet: &AttachedSnippet) -> String {
    let mut label = with_line_breaks(snippet.label.as_deref().unwrap_or_default(), " ").into_owned();
    while label.contains("-->") || label.contains('|') {
        label = label.replace("-->", "").replace('|', "");
    }
    let head = match text::trim(&label) {
        "" => "<!-- attach -->".to_owned(),
        label => format!("<!-- attach: {label} -->"),
    };
    let quoted: Vec<String> = with_line_breaks(&snippet.text, "\n").split('\n').map(|line| format!("> {line}")).collect();
    format!("{head}\n{}", quoted.join("\n"))
}

pub fn compose_attachments(text: &str, files: &[AttachedFile], snippets: &[AttachedSnippet]) -> String {
    let mentions = files.iter().map(file_mention).collect::<Vec<_>>().join(" ");
    let head = if mentions.is_empty() { mentions } else { mentions + "\n" };
    let quotes = snippets.iter().map(snippet_block).collect::<Vec<_>>().join("\n\n");
    let gap = if quotes.is_empty() || text.is_empty() { "" } else { "\n\n" };
    format!("{head}{quotes}{gap}{text}")
}

pub fn split_attachments(text: &str) -> SplitAttachments {
    let mention = re!(r#"^@"([^"\n]+)"(?:[ \n]|$)"#);
    let snippet = re!(
        r"^<!-- attach(?:: ([^\n\r\x{2028}\x{2029}]*?))?(?: \| tab:[^\t-\r \x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}\x{feff}]+)? -->\r?\n((?:>[^\n]*(?:\n|$))+)"
    );
    let mut rest = text;
    let mut files = Vec::new();
    while let Some((whole, path)) = mention.captures(rest).ok().flatten().and_then(|found| Some((found.get(0)?.end(), found.get(1)?.as_str()))) {
        let trimmed = path.trim_end_matches('/');
        let directory = trimmed.len() < path.len();
        files.push(AttachedFile { path: if directory && trimmed.is_empty() { "/" } else { trimmed }.to_owned(), directory });
        rest = &rest[whole..];
    }
    let mut snippets = Vec::new();
    while let Some(found) = snippet.captures(rest).ok().flatten() {
        let (Some(whole), Some(quoted)) = (found.get(0), found.get(2)) else { break };
        let label = found.get(1).map(|label| text::trim(label.as_str())).filter(|label| !label.is_empty()).map(str::to_owned);
        let quoted = quoted.as_str();
        let lines: Vec<&str> =
            quoted.strip_suffix('\n').unwrap_or(quoted).split('\n').map(|line| line.strip_prefix("> ").unwrap_or_else(|| &line[1..])).collect();
        snippets.push(AttachedSnippet { label, text: lines.join("\n") });
        rest = rest[whole.end()..].trim_start_matches('\n');
    }
    SplitAttachments { text: rest.to_owned(), files, snippets }
}

pub fn attached_summary(split: &SplitAttachments) -> String {
    if !text::trim(&split.text).is_empty() {
        return split.text.clone();
    }
    let files = split.files.iter().map(attached_file_name);
    let snippets = split.snippets.iter().map(|snippet| snippet.label.clone().unwrap_or_else(|| t!("Quote")));
    files.chain(snippets).collect::<Vec<_>>().join(", ")
}

pub fn attached_file_name(file: &AttachedFile) -> String {
    let trimmed = file.path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
}

pub fn attached_file_label(file: &AttachedFile) -> String {
    if file.directory {
        return t!("Folder");
    }
    match attached_file_name(file).rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => extension.to_uppercase(),
        _ => String::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AttachedFileTarget {
    Panel { path: String },
    Reveal,
}

pub fn attached_file_target(file: &AttachedFile, cwd: Option<&str>) -> AttachedFileTarget {
    cwd.filter(|cwd| !file.directory && !cwd.is_empty())
        .and_then(|cwd| file.path.strip_prefix(cwd.trim_end_matches('/'))?.strip_prefix('/'))
        .map_or(AttachedFileTarget::Reveal, |path| AttachedFileTarget::Panel { path: path.to_owned() })
}
