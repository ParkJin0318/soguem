use indexmap::IndexMap;
use jskit::re;
use jskit::regex::RegexExt;

pub type Attribute = (String, Option<String>);

#[derive(Clone, Debug, PartialEq)]
pub struct StartTag {
    pub name: String,
    pub attrs: Vec<Attribute>,
    pub line: i64,
    pub self_closing: bool,
}

pub trait HtmlHandler {
    fn start(&mut self, _tag: &StartTag) {}
    fn end(&mut self, _name: &str, _line: i64) {}
    fn data(&mut self, _text: &str) {}
}

const RAW_TEXT: [&str; 2] = ["script", "style"];

fn is_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\r' | 0x0C | b' ')
}

struct LineCounter(Vec<usize>);

impl LineCounter {
    fn new(text: &str) -> Self {
        LineCounter(std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect())
    }

    fn at(&self, at: usize) -> i64 {
        self.0.partition_point(|start| *start <= at) as i64
    }
}

struct Attributes {
    attrs: Vec<Attribute>,
    end: usize,
    self_closing: bool,
}

fn after(bytes: &[u8], from: usize, stop: impl Fn(u8) -> bool) -> usize {
    bytes[from..].iter().position(|byte| stop(*byte)).map_or(bytes.len(), |found| from + found)
}

fn find(text: &str, needle: &str, from: usize) -> Option<usize> {
    text.get(from..)?.find(needle).map(|found| from + found)
}

fn attributes(text: &str, from: usize) -> Option<Attributes> {
    let bytes = text.as_bytes();
    let mut attrs = Vec::new();
    let mut at = from;
    let mut self_closing = false;
    while at < bytes.len() {
        match bytes[at] {
            b'>' => return Some(Attributes { attrs, end: at + 1, self_closing }),
            byte if is_space(byte) => {
                at += 1;
                continue;
            }
            b'/' => {
                self_closing = bytes.get(at + 1) == Some(&b'>');
                at += 1;
                continue;
            }
            _ => self_closing = false,
        }
        let name_end = after(bytes, at + 1, |byte| is_space(byte) || matches!(byte, b'/' | b'>' | b'='));
        let name = text[at..name_end].to_lowercase();
        at = after(bytes, name_end, |byte| !is_space(byte));
        if bytes.get(at) != Some(&b'=') {
            attrs.push((name, None));
            continue;
        }
        at = after(bytes, at + 1, |byte| !is_space(byte));
        let value = match bytes.get(at) {
            Some(quote @ (b'"' | b'\'')) => {
                let close = at + 1 + bytes[at + 1..].iter().position(|byte| byte == quote)?;
                let value = &text[at + 1..close];
                at = close + 1;
                value
            }
            _ => {
                let value_end = after(bytes, at, |byte| is_space(byte) || byte == b'>');
                let value = &text[at..value_end];
                at = value_end;
                value
            }
        };
        attrs.push((name, Some(unescape_html(value))));
    }
    None
}

fn raw_text_end(bytes: &[u8], from: usize, name: &str) -> usize {
    let length = name.len();
    (from..bytes.len())
        .find(|at| {
            bytes[*at] == b'<'
                && bytes.get(at + 1) == Some(&b'/')
                && bytes.get(at + 2..at + 2 + length).is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
                && bytes.get(at + 2 + length).is_some_and(|byte| is_space(*byte) || matches!(byte, b'/' | b'>'))
        })
        .unwrap_or(bytes.len())
}

fn tag_name(text: &str, from: usize) -> &str {
    let end = after(text.as_bytes(), from, |byte| is_space(byte) || matches!(byte, b'/' | b'>' | 0));
    &text[from..end]
}

pub fn scan_html(text: &str, handler: &mut dyn HtmlHandler) {
    let lines = LineCounter::new(text);
    let bytes = text.as_bytes();
    let mut at = 0;
    let mut raw_text: Option<String> = None;
    let data = |handler: &mut dyn HtmlHandler, from: usize, to: usize| {
        if to > from {
            handler.data(&unescape_html(&text[from..to]));
        }
    };
    while at < text.len() {
        if let Some(name) = raw_text.take() {
            let end = raw_text_end(bytes, at, &name);
            if end > at {
                handler.data(&text[at..end]);
            }
            at = end;
            continue;
        }
        let Some(open) = find(text, "<", at) else {
            data(handler, at, text.len());
            break;
        };
        data(handler, at, open);
        if text[open..].starts_with("<!--") {
            at = find(text, "-->", open + 4).map_or(text.len(), |close| close + 3);
            continue;
        }
        let letter = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_alphabetic);
        match bytes.get(open + 1) {
            Some(b'!' | b'?') => at = find(text, ">", open).map_or(text.len(), |close| close + 1),
            Some(b'/') if letter(open + 2) => {
                let Some(close) = find(text, ">", open) else {
                    data(handler, open, text.len());
                    break;
                };
                handler.end(&tag_name(text, open + 2).to_lowercase(), lines.at(open));
                at = close + 1;
            }
            _ if letter(open + 1) => {
                let written = tag_name(text, open + 1);
                let Some(rest) = attributes(text, open + 1 + written.len()) else {
                    data(handler, open, text.len());
                    break;
                };
                let name = written.to_lowercase();
                if !rest.self_closing && RAW_TEXT.contains(&name.as_str()) {
                    raw_text = Some(name.clone());
                }
                handler.start(&StartTag { name, attrs: rest.attrs, line: lines.at(open), self_closing: rest.self_closing });
                at = rest.end;
            }
            _ => {
                data(handler, open, open + 1);
                at = open + 1;
            }
        }
    }
}

pub fn attribute_map(attrs: &[Attribute]) -> IndexMap<String, Option<String>> {
    attrs.iter().cloned().collect()
}

fn named(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{A0}",
        "middot" => "·",
        "hellip" => "…",
        "mdash" => "—",
        "ndash" => "–",
        "rarr" => "→",
        "larr" => "←",
        "harr" => "↔",
        "times" => "×",
        "divide" => "÷",
        "plusmn" => "±",
        "deg" => "°",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "laquo" => "«",
        "raquo" => "»",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "bull" => "•",
        "minus" => "−",
        "le" => "≤",
        "ge" => "≥",
        "ne" => "≠",
        _ => return None,
    })
}

const LEGACY: [&str; 4] = ["amp", "lt", "gt", "quot"];

fn numeric(body: &str) -> String {
    let code = match body.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => body.parse(),
    };
    code.ok().filter(|code| *code > 0).and_then(char::from_u32).unwrap_or(char::REPLACEMENT_CHARACTER).to_string()
}

pub fn unescape_html(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    re!(r"&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[a-zA-Z][a-zA-Z0-9]*;?)").replace_with(text, |found| {
        let reference = &found[1];
        let name = reference.strip_suffix(';').unwrap_or(reference);
        if let Some(body) = name.strip_prefix('#') {
            return numeric(body);
        }
        let closed = reference.ends_with(';');
        named(name).filter(|_| closed || LEGACY.contains(&name)).unwrap_or(&found[0]).to_owned()
    })
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#x27;")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitUrl {
    pub scheme: String,
    pub netloc: String,
    pub path: String,
}

pub fn split_url(href: &str) -> SplitUrl {
    let mut rest = href.split(['#', '?']).next().unwrap_or_default();
    let mut scheme = String::new();
    if let Some(found) = re!(r"^([a-zA-Z][a-zA-Z0-9+.\-]*):").group(rest, 1) {
        rest = &rest[found.len() + 1..];
        scheme = found.to_lowercase();
    }
    let mut netloc = "";
    if let Some(place) = rest.strip_prefix("//") {
        (netloc, rest) = place.find('/').map_or((place, ""), |slash| place.split_at(slash));
    }
    SplitUrl { scheme, netloc: netloc.to_owned(), path: rest.to_owned() }
}

pub fn unquote(text: &str) -> String {
    re!(r"(?:%[0-9A-Fa-f]{2})+").replace_with(text, |run| {
        let bytes = run[0].split('%').skip(1).filter_map(|pair| u8::from_str_radix(pair, 16).ok()).collect();
        String::from_utf8(bytes).unwrap_or_else(|_| run[0].to_owned())
    })
}
