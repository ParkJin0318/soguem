use super::html::{Attribute, HtmlHandler, StartTag, attribute_map, scan_html};
use crate::js_space::collapse;

pub const MAX_CHARS: usize = 1500;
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

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub ord: i64,
    pub anchor: Option<String>,
    pub heading: String,
    pub text: String,
}

fn clean(text: &str) -> String {
    text.split('\n').map(collapse).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

fn split(text: &str, limit: usize) -> Vec<String> {
    let length = |text: &str| text.chars().count();
    if length(text) <= limit {
        return vec![text.to_owned()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for mut paragraph in text.split('\n') {
        while let Some((at, _)) = paragraph.char_indices().nth(limit) {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            out.push(paragraph[..at].to_owned());
            paragraph = &paragraph[at..];
        }
        if current.is_empty() {
            current = paragraph.to_owned();
        } else if length(&current) + 1 + length(paragraph) > limit {
            out.push(std::mem::replace(&mut current, paragraph.to_owned()));
        } else {
            current = format!("{current}\n{paragraph}");
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

#[derive(Default)]
struct Section {
    anchor: Option<String>,
    heading: Option<String>,
    text: String,
}

struct ChunkHandler {
    in_article: bool,
    page_title: String,
    sections: Vec<Section>,
    heading: Option<String>,
    heading_text: String,
    skip: usize,
}

impl ChunkHandler {
    fn section(&mut self) -> &mut Section {
        if self.sections.is_empty() {
            self.sections.push(Section::default());
        }
        let last = self.sections.len() - 1;
        &mut self.sections[last]
    }

    fn open(&mut self, tag: &str, attrs: &[Attribute]) {
        if tag == "article" {
            self.in_article = true;
        }
        if !self.in_article {
            return;
        }
        if SKIP.contains(&tag) {
            self.skip += 1;
        }
        if tag == "h1" || tag == "h2" {
            self.heading = Some(tag.to_owned());
            self.heading_text.clear();
            if tag == "h2" {
                let anchor = attribute_map(attrs).shift_remove("id").flatten();
                self.sections.push(Section { anchor, ..Section::default() });
            }
        } else if BLOCK.contains(&tag) {
            self.section().text.push('\n');
        } else if CELL.contains(&tag) {
            self.section().text.push_str(" | ");
        }
    }

    fn close(&mut self, tag: &str) {
        if tag == "article" {
            self.in_article = false;
        }
        if SKIP.contains(&tag) {
            self.skip = self.skip.saturating_sub(1);
        }
        if self.heading.as_deref() == Some(tag) {
            let value = collapse(&self.heading_text);
            if tag == "h1" {
                self.page_title = value;
            } else {
                self.section().heading = Some(value);
            }
            self.heading = None;
        } else if BLOCK.contains(&tag) {
            self.section().text.push('\n');
        }
    }
}

impl HtmlHandler for ChunkHandler {
    fn start(&mut self, tag: &StartTag) {
        self.open(&tag.name, &tag.attrs);
        if tag.self_closing {
            self.close(&tag.name);
        }
    }

    fn end(&mut self, name: &str, _line: i64) {
        self.close(name);
    }

    fn data(&mut self, text: &str) {
        if !self.in_article || self.skip > 0 {
            return;
        }
        if self.heading.is_some() {
            self.heading_text.push_str(text);
        } else {
            self.section().text.push_str(text);
        }
    }
}

pub fn chunks_of(text: &str, title: Option<&str>, limit: Option<usize>) -> Vec<Chunk> {
    let mut handler =
        ChunkHandler { in_article: false, page_title: String::new(), sections: vec![Section::default()], heading: None, heading_text: String::new(), skip: 0 };
    scan_html(text, &mut handler);
    let name = title.filter(|title| !title.is_empty()).unwrap_or(&handler.page_title);
    let mut out = Vec::new();
    for section in &handler.sections {
        let body = clean(&section.text);
        let heading = section.heading.as_deref().filter(|heading| !heading.is_empty());
        if body.is_empty() && heading.is_none() {
            continue;
        }
        let head = heading.map_or_else(|| name.to_owned(), |heading| format!("{name} > {heading}"));
        for text in split(&body, limit.unwrap_or(MAX_CHARS)) {
            out.push(Chunk { ord: out.len() as i64, anchor: section.anchor.clone(), heading: head.clone(), text });
        }
    }
    out
}
