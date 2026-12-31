use std::fmt::Write;

use indexmap::IndexMap;
use jskit::re;
use jskit::regex::Regex;
use serde::{Deserialize, Serialize};
use shared_base::{characters, nfc, path_extension, split_omitting_empty, trim_whitespaces};

pub const WIKI_HREF_PREFIX: &str = "#wiki:";

const PATH_ALLOWED: &str = "!$&'()*+,-./:=@_~";
const FRAGMENT_ALLOWED: &str = "!$&'()*+,-./:;=?@_~";
const ATTACHMENT_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "svg", "webp", "pdf", "canvas", "mp3", "mp4", "mov", "wav"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiTarget {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragment: Option<String>,
}

pub fn normalize(target: &str, page_path: &str) -> String {
    let mut stack = split_omitting_empty(page_path, "/");
    stack.pop();
    append_resolving(&mut stack, target);
    stack.join("/")
}

pub fn normalize_from_root(target: &str) -> String {
    let mut stack = Vec::new();
    append_resolving(&mut stack, target);
    stack.join("/")
}

pub fn ancestor_directories(page_id: &str) -> Vec<String> {
    let mut components = split_omitting_empty(page_id, "/");
    components.pop();
    (1..=components.len()).map(|count| components[..count].join("/")).collect()
}

fn append_resolving<'a>(stack: &mut Vec<&'a str>, target: &'a str) {
    for component in split_omitting_empty(target, "/") {
        match component {
            "." => {}
            ".." if stack.last().is_some_and(|last| *last != "..") => {
                stack.pop();
            }
            _ => stack.push(component),
        }
    }
}

pub fn slug(heading: &str) -> String {
    let lower = heading.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    for ch in characters(&lower) {
        let first = ch.chars().next().unwrap_or_default();
        if first.is_alphabetic() || first.is_numeric() || ch == "-" || ch == "_" {
            out.push_str(ch);
        } else if first.is_whitespace() {
            out.push('-');
        }
    }
    out
}

pub fn slugs_for_headings<S: AsRef<str>>(headings: &[S]) -> Vec<String> {
    let mut seen: IndexMap<String, usize> = IndexMap::new();
    headings
        .iter()
        .map(|heading| {
            let base = slug(heading.as_ref());
            let count = seen.entry(nfc(&base)).or_insert(0);
            let n = *count;
            *count += 1;
            if n == 0 { base } else { format!("{base}-{n}") }
        })
        .collect()
}

pub fn code_segments(line: &str) -> Vec<(&str, bool)> {
    let mut segments = Vec::new();
    let mut plain = 0;
    let mut index = 0;
    while let Some(tick) = line[index..].find('`') {
        let start = index + tick;
        let run_end = start + line[start..].bytes().take_while(|byte| *byte == b'`').count();
        let run = &line[start..run_end];
        let Some(close) = line[run_end..].find(run) else { break };
        if plain < start {
            segments.push((&line[plain..start], false));
        }
        index = run_end + close + run.len();
        plain = index;
        segments.push((&line[start..index], true));
    }
    if plain < line.len() {
        segments.push((&line[plain..], false));
    }
    segments
}

pub fn rewrite_destination(raw_dest: &str, page_path: &str) -> Option<String> {
    let parsed = parse_local_destination(raw_dest)?;
    let resolved = resolve_path(parsed.path, page_path);
    Some(rendered_url_string(&resolved, parsed.fragment) + &parsed.title_suffix)
}

fn link_pattern() -> &'static Regex {
    re!(r"(!?)\[[^\]]*\]\(([^)]*)\)")
}

pub fn destinations(segment: &str) -> Vec<String> {
    link_pattern().captures_iter(segment).map_while(Result::ok).filter(|link| &link[1] != "!").map(|link| link[2].to_owned()).collect()
}

pub fn wikilink_targets(segment: &str) -> Vec<String> {
    re!(r"!?\[\[([^\]\n]+)\]\]").captures_iter(segment).map_while(Result::ok).map(|link| link[1].to_owned()).collect()
}

pub fn wikilink_target(raw: &str) -> Option<String> {
    let mut text = trim_whitespaces(raw);
    for separator in ['|', '#', '^'] {
        text = text.split(separator).next().unwrap_or_default();
    }
    let text = trim_whitespaces(text).trim_start_matches("./");
    let name = split_omitting_empty(text, "/").pop()?;
    let extension = path_extension(name).to_lowercase();
    if ATTACHMENT_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let target = if extension == "md" { jskit::text::slice(text, 0, -3) } else { text };
    (!target.is_empty()).then(|| target.to_owned())
}

pub fn stem_key(target: &str) -> String {
    nfc(split_omitting_empty(target, "/").pop().unwrap_or(target)).to_lowercase()
}

pub fn local_target(raw_dest: &str, page_path: &str) -> Option<String> {
    let parsed = parse_local_destination(raw_dest)?;
    Some(resolve_path(parsed.path, page_path))
}

pub fn href_target(href: &str, page_path: &str) -> Option<WikiTarget> {
    let trimmed = trim_whitespaces(href);
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") || has_scheme(trimmed) {
        return None;
    }
    let (before_hash, fragment) = split_fragment(trimmed);
    let path = before_hash.split('?').next().unwrap_or_default();
    if path.is_empty() {
        return None;
    }
    let fragment = fragment.filter(|fragment| !fragment.is_empty());
    Some(WikiTarget { path: resolve_path(path, page_path), fragment: fragment.map(percent_decoded_or_same) })
}

struct ParsedDestination<'a> {
    path: &'a str,
    fragment: Option<&'a str>,
    title_suffix: String,
}

fn split_fragment(text: &str) -> (&str, Option<&str>) {
    match text.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (text, None),
    }
}

fn parse_local_destination(raw_dest: &str) -> Option<ParsedDestination<'_>> {
    let mut dest = trim_whitespaces(raw_dest);
    if let Some(inner) = dest.strip_prefix('<').and_then(|rest| rest.strip_suffix('>')) {
        dest = inner;
    }
    let mut title_suffix = String::new();
    if let Some((before, title)) = dest.split_once([' ', '\t']) {
        title_suffix = format!(" {}", trim_whitespaces(title));
        dest = before;
    }
    if dest.is_empty() || has_scheme(dest) || dest.starts_with("//") {
        return None;
    }
    let (path, fragment) = split_fragment(dest);
    Some(ParsedDestination { path, fragment, title_suffix })
}

fn resolve_path(path: &str, page_path: &str) -> String {
    if path.is_empty() {
        return page_path.to_owned();
    }
    let decoded = percent_decoded_or_same(path);
    if decoded.starts_with('/') { normalize_from_root(&decoded) } else { normalize(&decoded, page_path) }
}

fn has_scheme(dest: &str) -> bool {
    let chars = characters(dest);
    let Some((first, rest)) = chars.split_first() else { return false };
    let single = |ch: &str| if let [byte] = ch.as_bytes() { *byte } else { 0 };
    if !single(first).is_ascii_alphabetic() {
        return false;
    }
    for ch in rest {
        match single(ch) {
            b':' => return true,
            byte if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-') => {}
            _ => return false,
        }
    }
    false
}

fn adding_percent_encoding(text: &str, allowed: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || allowed.contains(ch) {
            out.push(ch);
            continue;
        }
        for byte in ch.encode_utf8(&mut [0; 4]).bytes() {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn removing_percent_encoding(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut digit = || char::from(bytes.next()?).to_digit(16);
            let (high, low) = (digit()?, digit()?);
            out.push((high * 16 + low) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

fn percent_decoded_or_same(text: &str) -> String {
    removing_percent_encoding(text).unwrap_or_else(|| text.to_owned())
}

pub fn rendered_url_string(path: &str, fragment: Option<&str>) -> String {
    let mut result = format!("wiki:/{}", adding_percent_encoding(path, PATH_ALLOWED));
    if let Some(fragment) = fragment {
        result.push('#');
        result.push_str(&adding_percent_encoding(&percent_decoded_or_same(fragment), FRAGMENT_ALLOWED));
    }
    result
}

pub fn target_from_rendered(url: &str) -> Option<WikiTarget> {
    let (path, fragment) = split_fragment(url.strip_prefix("wiki:")?.trim_start_matches('/'));
    let path = percent_decoded_or_same(path);
    (!path.is_empty()).then(|| WikiTarget { path, fragment: fragment.map(percent_decoded_or_same) })
}
