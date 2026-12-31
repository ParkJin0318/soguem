use indexmap::IndexMap;
use jskit::re;
use jskit::regex::RegexExt;
use jskit::text;
use serde::{Deserialize, Serialize};

use crate::js_space::{collapse, js_space};
use crate::wiki::html_page::decode_html_entities;

pub const MAX_CHARS: usize = 1500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chunk {
    pub ord: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub heading: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HtmlDocument {
    pub title: String,
    pub meta: IndexMap<String, String>,
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarkdownDocument {
    pub title: String,
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TextSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    pub text: String,
}

const BLOCK: [&str; 21] = [
    "p",
    "li",
    "tr",
    "pre",
    "blockquote",
    "dt",
    "dd",
    "figcaption",
    "caption",
    "h1",
    "h2",
    "h3",
    "h4",
    "br",
    "table",
    "ul",
    "ol",
    "section",
    "details",
    "summary",
    "aside",
];
const CELL: [&str; 2] = ["td", "th"];
const SKIP: [&str; 4] = ["script", "style", "svg", "nav"];
const RAW_TEXT: [&str; 2] = ["script", "style"];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum HtmlToken {
    Start { tag: String, attrs: IndexMap<String, String> },
    End { tag: String },
    Text { text: String },
}

fn raw_text_end(html: &str, tag: &str, at: usize) -> usize {
    let lower = html.to_lowercase();
    let from = text::byte_at(&lower, text::units_at(html, at));
    let close = lower[from..].find(&format!("</{tag}"));
    close.map_or(html.len(), |close| text::byte_at(html, text::units_at(&lower, from + close)))
}

pub fn html_tokens(html: &str) -> Vec<HtmlToken> {
    let markup = re!(concat!(
        r"(?s:<!--.*?-->)|(?s:<!\[CDATA\[.*?\]\]>)|<![^>]*>|<\?[^>]*>|</[",
        js_space!(),
        r"]*([A-Za-z][A-Za-z0-9-]*)[",
        js_space!(),
        r"]*>|<([A-Za-z][A-Za-z0-9-]*)((?:[",
        js_space!(),
        r"]+[^",
        js_space!(),
        r#""'>/=]+(?:["#,
        js_space!(),
        r"]*=[",
        js_space!(),
        r#"]*(?:"[^"]*"|'[^']*'|[^"#,
        js_space!(),
        r#""'=<>`]+))?)*)["#,
        js_space!(),
        r"]*(/?)>"
    ));
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Ok(Some(found)) = markup.captures_from_pos(html, at) {
        let Some(whole) = found.get(0) else { break };
        if whole.start() > at {
            tokens.push(HtmlToken::Text { text: decode_html_entities(&html[at..whole.start()]) });
        }
        at = whole.end();
        if let Some(tag) = found.get(1) {
            tokens.push(HtmlToken::End { tag: tag.as_str().to_ascii_lowercase() });
        } else if let Some(tag) = found.get(2) {
            let tag = tag.as_str().to_ascii_lowercase();
            tokens.push(HtmlToken::Start { tag: tag.clone(), attrs: attributes(found.get(3).map_or("", |raw| raw.as_str())) });
            if found.get(4).is_some_and(|slash| slash.as_str() == "/") {
                tokens.push(HtmlToken::End { tag });
            } else if RAW_TEXT.contains(&tag.as_str()) {
                let stop = raw_text_end(html, &tag, at);
                if stop > at {
                    tokens.push(HtmlToken::Text { text: html[at..stop].to_string() });
                }
                at = stop;
            }
        }
    }
    if at < html.len() {
        tokens.push(HtmlToken::Text { text: decode_html_entities(&html[at..]) });
    }
    tokens
}

fn attributes(raw: &str) -> IndexMap<String, String> {
    let attribute = re!(concat!(
        r"([^",
        js_space!(),
        r#""'>/=]+)(?:["#,
        js_space!(),
        r"]*=[",
        js_space!(),
        r#"]*(?:"([^"]*)"|'([^']*)'|([^"#,
        js_space!(),
        r#""'=<>`]+)))?"#
    ));
    let mut out = IndexMap::new();
    for found in attribute.captures_iter(raw).map_while(Result::ok) {
        let Some(name) = found.get(1) else { continue };
        let name = name.as_str().to_lowercase();
        if out.contains_key(&name) {
            continue;
        }
        let value = found.get(2).or_else(|| found.get(3)).or_else(|| found.get(4)).map_or("", |value| value.as_str());
        out.insert(name, decode_html_entities(value));
    }
    out
}

#[derive(Default)]
struct Section {
    anchor: Option<String>,
    heading: Option<String>,
    text: String,
}

pub fn html_chunks(html: &str, limit: Option<usize>) -> HtmlDocument {
    let limit = limit.unwrap_or(MAX_CHARS);
    let container = if re!(concat!("(?i)<article[", js_space!(), ">]")).test(html) { "article" } else { "body" };
    let mut inside = false;
    let mut skip = 0;
    let mut heading: Option<String> = None;
    let mut heading_text = String::new();
    let mut title = String::new();
    let mut in_title = false;
    let mut h1 = String::new();
    let mut meta: IndexMap<String, String> = IndexMap::new();
    let mut sections = Vec::new();
    let mut last = Section::default();

    for token in html_tokens(html) {
        match token {
            HtmlToken::Start { tag, mut attrs } => {
                let tag = tag.as_str();
                if tag == "title" {
                    in_title = true;
                }
                if tag == "meta"
                    && let Some(name) = attrs.get("name")
                {
                    meta.insert(name.clone(), text::trim(attrs.get("content").map_or("", String::as_str)).to_string());
                }
                if tag == container {
                    inside = true;
                }
                if !inside {
                    continue;
                }
                if SKIP.contains(&tag) {
                    skip += 1;
                }
                if tag == "h1" || tag == "h2" {
                    heading = Some(tag.to_string());
                    heading_text.clear();
                    if tag == "h2" {
                        sections.push(std::mem::take(&mut last));
                        last.anchor = attrs.shift_remove("id");
                    }
                } else if BLOCK.contains(&tag) {
                    last.text.push('\n');
                } else if CELL.contains(&tag) {
                    last.text.push_str(" | ");
                }
            }
            HtmlToken::End { tag } => {
                let tag = tag.as_str();
                if tag == "title" {
                    in_title = false;
                }
                if tag == container {
                    inside = false;
                }
                if SKIP.contains(&tag) {
                    skip = i64::max(0, skip - 1);
                }
                if heading.as_deref() == Some(tag) {
                    let text = collapse(&heading_text);
                    if tag == "h1" {
                        h1 = text;
                    } else {
                        last.heading = Some(text);
                    }
                    heading = None;
                } else if BLOCK.contains(&tag) {
                    last.text.push('\n');
                }
            }
            HtmlToken::Text { text } => {
                if in_title {
                    title.push_str(&text);
                }
                if !inside || skip > 0 {
                    continue;
                }
                if heading.is_some() { &mut heading_text } else { &mut last.text }.push_str(&text);
            }
        }
    }
    sections.push(last);

    let page_title = if title.is_empty() { h1 } else { title };
    let mut chunks = Vec::new();
    for section in sections {
        let text = clean(&section.text);
        if text.is_empty() && section.heading.is_none() {
            continue;
        }
        let label = section.heading.map_or_else(|| page_title.clone(), |heading| format!("{page_title} > {heading}"));
        let mut pieces = split_text(&text, limit);
        if pieces.is_empty() {
            pieces.push(String::new());
        }
        for piece in pieces {
            chunks.push(Chunk { ord: chunks.len() as i64, anchor: section.anchor.clone(), heading: label.clone(), text: piece });
        }
    }
    HtmlDocument { title: page_title, meta, chunks }
}

pub fn markdown_chunks(markdown: &str, fallback_title: &str, limit: Option<usize>) -> MarkdownDocument {
    let md_heading = re!(concat!("^(#{1,6})[", js_space!(), r"]+([^\n\r\x{2028}\x{2029}]*?)[", js_space!(), "]*#*[", js_space!(), "]*$"));
    let fence = re!(concat!("^[", js_space!(), "]*(```|~~~)"));
    let front = re!(r"^---\n(?s:.*?)\n---\n?");
    let body = match front.find(markdown) {
        Ok(Some(found)) => &markdown[found.end()..],
        _ => markdown,
    };
    let mut title: Option<String> = None;
    let mut sections: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut last: (Option<String>, Vec<String>) = (None, Vec::new());
    let mut fenced = false;
    for line in body.split('\n') {
        if fence.test(line) {
            fenced = !fenced;
        }
        let found = if fenced { None } else { md_heading.captures(line).ok().flatten() };
        let Some(found) = found else {
            last.1.push(line.to_string());
            continue;
        };
        let text = found.get(2).map_or("", |text| text.as_str()).to_string();
        match found.get(1).map_or("", |marks| marks.as_str()) {
            "#" if title.is_none() => title = Some(text),
            "##" => sections.push(std::mem::replace(&mut last, (Some(text), Vec::new()))),
            _ => last.1.push(text),
        }
    }
    sections.push(last);
    let title = title.unwrap_or_else(|| fallback_title.to_string());
    let sections: Vec<TextSection> = sections.into_iter().map(|(heading, lines)| TextSection { heading, text: lines.join("\n") }).collect();
    let chunks = text_chunks(&title, &sections, limit);
    MarkdownDocument { title, chunks }
}

pub fn text_chunks(title: &str, sections: &[TextSection], limit: Option<usize>) -> Vec<Chunk> {
    let limit = limit.unwrap_or(MAX_CHARS);
    let mut chunks = Vec::new();
    for section in sections {
        let text = clean(&section.text);
        if text.is_empty() {
            continue;
        }
        let label = match section.heading.as_deref() {
            Some(heading) if !heading.is_empty() => format!("{title} > {heading}"),
            _ => title.to_string(),
        };
        for piece in split_text(&text, limit) {
            chunks.push(Chunk { ord: chunks.len() as i64, anchor: None, heading: label.clone(), text: piece });
        }
    }
    chunks
}

fn clean(text: &str) -> String {
    text.split('\n').map(collapse).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

pub fn split_text(text: &str, limit: usize) -> Vec<String> {
    if text.chars().count() <= limit {
        return if text.is_empty() { Vec::new() } else { vec![text.to_string()] };
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut length = 0;
    for paragraph in text.split('\n') {
        let mut letters = paragraph;
        let mut count = letters.chars().count();
        while count > limit {
            if length > 0 {
                out.push(std::mem::take(&mut current));
                length = 0;
            }
            let end = letters.char_indices().nth(limit).map_or(letters.len(), |(at, _)| at);
            out.push(letters[..end].to_string());
            letters = &letters[end..];
            count -= limit;
        }
        if length > 0 && length + 1 + count > limit {
            out.push(std::mem::take(&mut current));
            length = 0;
        }
        if length > 0 {
            current.push('\n');
            length += 1;
        }
        current.push_str(letters);
        length += count;
    }
    if length > 0 {
        out.push(current);
    }
    out
}
