use std::fmt::Write;

use jskit::regex::RegexExt;
use jskit::text::{is_space, trim};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileReference {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_end: Option<i64>,
}

const KNOWN_EXTENSIONS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "md", "mdx", "css", "scss", "html", "yml", "yaml", "toml", "kt", "kts", "java", "swift", "m", "mm", "h",
    "c", "cc", "cpp", "hpp", "rs", "go", "py", "rb", "sh", "zsh", "gradle", "xml", "plist", "sql", "txt", "lock", "env",
];

pub fn file_reference(text: &str) -> Option<FileReference> {
    let found = jskit::re!(
        r"^((?:~|\.{1,2})?/?(?:[A-Za-z0-9_@.+-]+/)*[A-Za-z0-9_@+-][A-Za-z0-9_@.+-]*\.([A-Za-z0-9]{1,8}))(?::([0-9]+)(?:-([0-9]+)|:[0-9]+)?|#L([0-9]+)(?:-L([0-9]+))?)?$"
    )
    .captures(trim(text))
    .ok()??;
    let number = |first: usize, second: usize| found.get(first).or_else(|| found.get(second)).map(|digits| digits.as_str().parse::<i64>().unwrap_or(i64::MAX));
    let path = found.get(1)?.as_str();
    let extension = found.get(2)?.as_str().to_lowercase();
    let line = number(3, 5);
    let line_end = number(4, 6);
    let is_number = extension.bytes().all(|byte| byte.is_ascii_digit());
    if is_number || (!path.contains('/') && line.is_none() && !KNOWN_EXTENSIONS.contains(&extension.as_str())) {
        return None;
    }
    Some(FileReference { path: path.to_owned(), line: line.filter(|line| *line > 0), line_end: line_end.filter(|end| line.is_some_and(|line| *end > line)) })
}

const FILE_LINK_PREFIX: &str = "#file:";

pub fn file_link_target(href: &str) -> Option<FileReference> {
    file_reference(&percent_decoded(href.strip_prefix(FILE_LINK_PREFIX)?)?)
}

fn percent_decoded(text: &str) -> Option<String> {
    let mut parts = text.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let digits = part.get(..2).filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend_from_slice(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).ok()
}

fn percent_encode(text: &str, out: &mut String) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

pub fn link_file_references(markdown: &str) -> String {
    if !markdown.contains('/') || !jskit::re!(r":[0-9]|#L[0-9]").test(markdown) {
        return markdown.to_owned();
    }
    let mut out = String::with_capacity(markdown.len() + markdown.len() / 8);
    let mut cursor = 0;
    let mut at = 0;
    while let Some(found) = markdown[at..].find(['`', '[', '!', '<', 'h']) {
        let start = at + found;
        match protected_length(&markdown[start..]) {
            None => at = start + 1,
            Some(length) => {
                at = start + length;
                link_prose(&markdown[cursor..start], &mut out);
                out.push_str(&markdown[start..at]);
                cursor = at;
            }
        }
    }
    link_prose(&markdown[cursor..], &mut out);
    out
}

fn protected_length(text: &str) -> Option<usize> {
    match text.as_bytes().first()? {
        b'`' => {
            let run = text.bytes().take_while(|byte| *byte == b'`').count();
            (1..=run).rev().find_map(|ticks| Some(text[ticks..].find(&text[..ticks])? + 2 * ticks))
        }
        b'[' | b'!' => {
            let open = usize::from(text.starts_with('!'));
            let label = text[open..].strip_prefix('[')?.find(']')? + open + 2;
            Some(label + text[label..].strip_prefix('(')?.find(')')? + 2)
        }
        b'<' => {
            let end = text.char_indices().skip(1).find(|(_, c)| *c == '>' || is_space(*c))?;
            (end.0 > 1 && end.1 == '>').then_some(end.0 + 1)
        }
        _ => {
            let address = text.strip_prefix("http").map(|rest| rest.strip_prefix('s').unwrap_or(rest))?.strip_prefix("://")?;
            let length = address.find(is_space).unwrap_or(address.len());
            (length > 0).then(|| text.len() - address.len() + length)
        }
    }
}

fn leads_reference(c: char) -> bool {
    is_space(c) || matches!(c, '(' | '（' | '「' | '“' | '"' | '\'')
}

fn follows_reference(c: char) -> bool {
    is_space(c) || matches!(c, ')' | ',' | '.' | ';' | ':' | '!' | '?' | '）' | '」' | '”' | '"' | '\'')
}

fn link_prose(text: &str, out: &mut String) {
    let mut copied = 0;
    let mut start = Some(0);
    while let Some(at) = start {
        let from = match prose_reference_length(&text[at..]) {
            None => at,
            Some(length) => {
                let reference = &text[at..at + length];
                if file_reference(reference).is_some() {
                    out.push_str(&text[copied..at]);
                    let _ = write!(out, "[{reference}]({FILE_LINK_PREFIX}");
                    percent_encode(reference, out);
                    out.push(')');
                    copied = at + length;
                }
                at + length
            }
        };
        start = text[from..].char_indices().find(|(_, c)| leads_reference(*c)).map(|(index, c)| from + index + c.len_utf8());
    }
    out.push_str(&text[copied..]);
}

fn prose_reference_length(text: &str) -> Option<usize> {
    let home = usize::from(text.starts_with('~'));
    let run = text.bytes().skip(home).take_while(|byte| byte.is_ascii_alphanumeric() || b"_@.+-/".contains(byte)).count();
    let path = home + run;
    let suffix =
        text[path..].strip_prefix(':').map(|_| (":", &['-', ':'][..], "")).or_else(|| text[path..].strip_prefix("#L").map(|_| ("#L", &['-'][..], "L")))?;
    let (mark, separators, second_mark) = suffix;
    let digits = |at: usize| Some(text.get(at..)?.bytes().take_while(u8::is_ascii_digit).count()).filter(|count| *count > 0);
    let ends = |at: usize| text[at..].chars().next().is_none_or(follows_reference);
    let first = path + mark.len() + digits(path + mark.len())?;
    let second = text[first..].strip_prefix(separators).and_then(|rest| rest.strip_prefix(second_mark)).and_then(|_| {
        let at = first + 1 + second_mark.len();
        Some(at + digits(at)?)
    });
    let length = second.filter(|end| ends(*end)).or_else(|| ends(first).then_some(first))?;
    let is_path = jskit::re!(r"^(?:~|\.{1,2})?/?(?:[A-Za-z0-9_@.+-]+/)+[A-Za-z0-9_@+-][A-Za-z0-9_@.+-]*\.[A-Za-z0-9]{1,8}$");
    is_path.test(&text[..path]).then_some(length)
}
