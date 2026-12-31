use std::cmp::Ordering;
use std::fmt::Display;

use jskit::{num, re, text};

pub use agent_protocol::strings::{format_fixed, last_path_component, prefix_characters, split_omitting_empty, trim_whitespaces_and_newlines};

const ZERO_WIDTH_SPACE: char = '\u{200b}';

fn is_space_separator(c: char) -> bool {
    matches!(c, ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}')
}

fn is_whitespace(c: char) -> bool {
    c == '\t' || is_space_separator(c)
}

fn is_newline(c: char) -> bool {
    matches!(c, '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

pub fn characters(value: &str) -> Vec<&str> {
    text::graphemes(value).collect()
}

pub fn character_count(value: &str) -> usize {
    text::graphemes(value).count()
}

pub fn trim_whitespaces(value: &str) -> &str {
    value.trim_matches(is_whitespace)
}

pub fn trim_whitespaces_zw(value: &str) -> &str {
    value.trim_matches(|c| is_whitespace(c) || c == ZERO_WIDTH_SPACE)
}

pub fn trim_whitespaces_and_newlines_zw(value: &str) -> &str {
    value.trim_matches(|c| is_whitespace(c) || is_newline(c) || c == ZERO_WIDTH_SPACE)
}

pub fn leading_spaces(value: &str) -> usize {
    value.bytes().take_while(|byte| *byte == b' ').count()
}

pub fn unquote(value: &str) -> &str {
    ['"', '\''].into_iter().find_map(|quote| value.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote))).unwrap_or(value)
}

pub fn split_lines(value: &str, omitting_empty: bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (at, _) in value.match_indices('\n') {
        if at > 0 && value.as_bytes()[at - 1] == b'\r' {
            continue;
        }
        parts.push(&value[start..at]);
        start = at + 1;
    }
    parts.push(&value[start..]);
    if omitting_empty {
        parts.retain(|part| !part.is_empty());
    }
    parts
}

pub fn split_on_whitespace(value: &str) -> Vec<&str> {
    value.split_whitespace().collect()
}

pub fn swift_split(value: &str, separator: char, max_splits: Option<usize>) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    for (at, _) in value.match_indices(separator) {
        let did_append = at > start;
        if did_append {
            result.push(&value[start..at]);
        }
        start = at + separator.len_utf8();
        if did_append && Some(result.len()) == max_splits {
            break;
        }
    }
    if start != value.len() {
        result.push(&value[start..]);
    }
    result
}

pub fn first_line_code_points(value: &str, limit: usize) -> &str {
    let line = value.split(is_newline).next().unwrap_or(value);
    line.char_indices().nth(limit).map_or(line, |(at, _)| &line[..at])
}

pub fn strict_int(value: &str) -> Option<i64> {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: f64 = value.parse().ok()?;
    Some((number as i64).max(-i64::MAX))
}

pub fn strict_double(value: &str) -> Option<f64> {
    let is_number = re!(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$").is_match(value).unwrap_or(false);
    if is_number { value.parse().ok() } else { None }
}

pub fn rounded(value: f64) -> f64 {
    value.round()
}

pub fn swift_double_description(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0" } else { "0.0" }.to_owned();
    }
    if !(1e-4..1e16).contains(&value.abs()) {
        let text = format!("{value:e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let (sign, digits) = exponent.strip_prefix('-').map_or(('+', exponent), |digits| ('-', digits));
        return format!("{mantissa}e{sign}{digits:0>2}");
    }
    let text = num::to_string(value);
    if text.contains('.') { text } else { format!("{text}.0") }
}

pub fn nfc(value: &str) -> String {
    jskit::text::nfc(value).into_owned()
}

pub fn swift_compare(left: &str, right: &str) -> Ordering {
    if left == right { Ordering::Equal } else { jskit::text::nfc(left).cmp(&jskit::text::nfc(right)) }
}

pub fn compare_scalars(left: &str, right: &str) -> Ordering {
    left.cmp(right)
}

pub fn compare_code_units(left: &str, right: &str) -> Ordering {
    text::compare(left, right)
}

pub fn path_extension(path: &str) -> &str {
    let name = last_path_component(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[dot + 1..],
        _ => "",
    }
}

pub fn deleting_path_extension(path: &str) -> &str {
    let extension = path_extension(path);
    if extension.is_empty() {
        return path;
    }
    let trimmed = path.trim_end_matches('/');
    &trimmed[..trimmed.len() - extension.len() - 1]
}

pub fn tilde_expanded(path: &str, home: &str) -> String {
    if path == "~" || path.starts_with("~/") { format!("{home}{}", &path[1..]) } else { path.to_owned() }
}

pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

pub fn describe_error(error: impl Display) -> String {
    let message = error.to_string();
    if message.is_empty() { "Error".to_owned() } else { message }
}

pub fn error_message(error: impl Display) -> String {
    error.to_string()
}

pub fn initial_of(author: &str) -> String {
    let mut buffer = [0; 4];
    author
        .chars()
        .find(|c| !c.is_whitespace() && !re!(r"[\p{P}\p{S}]").is_match(c.encode_utf8(&mut buffer)).unwrap_or(false))
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}
