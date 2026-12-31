use std::cell::RefCell;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::re;
use jskit::regex::RegexExt;
use lol_html::html_content::{Element, TextChunk};
use lol_html::{HtmlRewriter, Settings, doc_text, element};
use serde::{Deserialize, Serialize};
use shared_base::{nfc, trim_whitespaces_and_newlines};
use shared_content::wiki::{href_target, wiki_document_format};

use crate::js_space::{collapse as collapse_space, js_space};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiHtmlParseResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub headings: Vec<String>,
    pub links: Vec<String>,
    pub wikilinks: Vec<String>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HtmlMetadataField {
    pub key: String,
    pub values: Vec<String>,
}

fn is_skipped(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "template" | "noscript" | "title")
}

fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "br"
            | "caption"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "figcaption"
            | "figure"
            | "footer"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "td"
            | "th"
            | "tr"
            | "ul"
    )
}

fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

type Buffer = Rc<RefCell<String>>;

#[derive(Default)]
struct Reading {
    body: String,
    headings: Vec<String>,
    links: Vec<String>,
    seen: IndexSet<String>,
    title: Option<String>,
    in_title: bool,
    first_h1: Option<String>,
    heading: Option<Buffer>,
    skipped: usize,
}

fn at_end(element: &mut Element<'_, '_>, work: impl FnOnce() + 'static) -> bool {
    let Some(handlers) = element.end_tag_handlers() else { return false };
    handlers.push(Box::new(move |_| {
        work();
        Ok(())
    }));
    true
}

fn read_element(reading: &Rc<RefCell<Reading>>, element: &mut Element<'_, '_>, page_path: &str) {
    let tag = element.tag_name();
    if is_block(&tag) {
        reading.borrow_mut().body.push('\n');
    }
    if is_skipped(&tag) {
        let first_title = tag == "title" && reading.borrow().title.is_none();
        let ending = reading.clone();
        let entered = at_end(element, move || {
            let mut reading = ending.borrow_mut();
            reading.skipped = reading.skipped.saturating_sub(1);
            if first_title {
                reading.in_title = false;
            }
        });
        if entered {
            let mut reading = reading.borrow_mut();
            reading.skipped += 1;
            if first_title {
                reading.title = Some(String::new());
                reading.in_title = true;
            }
        }
    } else if is_heading(&tag) {
        let buffer = Buffer::default();
        let (ending, own) = (reading.clone(), buffer.clone());
        let entered = at_end(element, move || {
            let text = collapse(&decode_html_entities(&own.borrow()));
            let mut reading = ending.borrow_mut();
            if reading.heading.as_ref().is_some_and(|heading| Rc::ptr_eq(heading, &own)) {
                reading.heading = None;
            }
            if text.is_empty() {
                return;
            }
            if tag == "h1" && reading.first_h1.is_none() {
                reading.first_h1 = Some(text.clone());
            }
            reading.headings.push(text);
        });
        if entered {
            reading.borrow_mut().heading = Some(buffer);
        }
    } else if tag == "a" {
        let Some(href) = element.get_attribute("href") else { return };
        let Some(target) = href_target(&decode_html_entities(&href), page_path) else { return };
        if target.path.starts_with("..") || wiki_document_format(&target.path).is_none() {
            return;
        }
        let mut reading = reading.borrow_mut();
        if reading.seen.insert(nfc(&target.path)) {
            reading.links.push(target.path);
        }
    }
}

fn read_text(reading: &Rc<RefCell<Reading>>, chunk: &TextChunk<'_>) {
    let mut reading = reading.borrow_mut();
    let text = chunk.as_str();
    if reading.in_title
        && let Some(title) = &mut reading.title
    {
        title.push_str(text);
    }
    if reading.skipped > 0 {
        return;
    }
    reading.body.push_str(text);
    if let Some(heading) = &reading.heading {
        heading.borrow_mut().push_str(text);
    }
}

fn walk(html: &str, settings: Settings<'_, '_>) {
    let mut rewriter = HtmlRewriter::new(settings.with_strict(false), |_: &[u8]| {});
    if rewriter.write(html.as_bytes()).is_ok() {
        let _ = rewriter.end();
    }
}

pub fn parse_html_page(text: &str, page_path: &str) -> WikiHtmlParseResult {
    let reading = Rc::new(RefCell::new(Reading::default()));
    let elements = element!("*", |element| {
        read_element(&reading, element, page_path);
        Ok(())
    });
    let texts = doc_text!(|chunk| {
        read_text(&reading, chunk);
        Ok(())
    });
    walk(text, Settings::new().append_element_content_handler(elements).append_document_content_handler(texts));
    let reading = reading.take();
    let title = reading.title.map(|title| collapse(&decode_html_entities(&title))).filter(|title| !title.is_empty());
    let plain = decode_html_entities(&reading.body);
    let spaced = re!("[ \\t\\x0c\\x0b\\u{a0}]+").replace_all(&plain, " ").into_owned();
    let lines = re!(concat!(" *\\n[", js_space!(), "]*")).replace_all(&spaced, "\n").into_owned();
    WikiHtmlParseResult {
        title: title.or(reading.first_h1),
        headings: reading.headings,
        links: reading.links,
        wikilinks: Vec::new(),
        body: trim_whitespaces_and_newlines(&lines).to_owned(),
    }
}

pub fn html_metadata(text: &str) -> Vec<HtmlMetadataField> {
    let mut fields: IndexMap<String, Vec<String>> = IndexMap::new();
    let metas = element!("meta[name][content]", |element| {
        let read = |name: &str| trim_whitespaces_and_newlines(&decode_html_entities(&element.get_attribute(name).unwrap_or_default())).to_owned();
        let key = read("name");
        if key.is_empty() || matches!(key.to_lowercase().as_str(), "viewport" | "color-scheme") {
            return Ok(());
        }
        let value = read("content");
        let values = fields.entry(key).or_default();
        if !value.is_empty() {
            values.push(value);
        }
        Ok(())
    });
    walk(text, Settings::new().append_element_content_handler(metas));
    fields.into_iter().map(|(key, values)| HtmlMetadataField { key, values }).collect()
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "middot" => "·",
        "hellip" => "…",
        "ndash" => "–",
        "mdash" => "—",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "larr" => "←",
        "rarr" => "→",
        "uarr" => "↑",
        "darr" => "↓",
        "times" => "×",
        "copy" => "©",
        "reg" => "®",
        "bull" => "•",
        _ => return None,
    })
}

fn numeric_entity(name: &str) -> Option<String> {
    let digits = name.strip_prefix('#')?;
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => digits.parse(),
    };
    code.ok().filter(|code| *code > 0).and_then(char::from_u32).map(String::from)
}

pub fn decode_html_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    re!("&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});").replace_with(text, |found| {
        let name = found.get(1).map_or("", |name| name.as_str());
        named_entity(name).map(str::to_owned).or_else(|| numeric_entity(name)).unwrap_or_else(|| found.get(0).map_or("", |whole| whole.as_str()).to_owned())
    })
}

fn collapse(text: &str) -> String {
    trim_whitespaces_and_newlines(&collapse_space(text)).to_owned()
}
