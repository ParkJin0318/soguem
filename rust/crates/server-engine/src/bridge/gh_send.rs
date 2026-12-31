use std::sync::LazyLock;

use jskit::regex::{Regex, js};
use jskit::text;

use super::shell_words::{Segment, base_name, is_command_word, may_match, shell_segments};

type Sends = fn(&[String], &[bool]) -> bool;

const SUBCOMMANDS: &[(&[&str], Sends)] = &[
    (&["api"], |args, expanded| !reads_only(args, expanded)),
    (&["pr", "edit"], |args, _| edits_text(args)),
    (&["issue", "edit"], |args, _| edits_text(args)),
];

static NESTED: LazyLock<Regex> = LazyLock::new(|| js(r"gh\s+(api|pr\s+edit|issue\s+edit)\b", ""));
static MUTATION: LazyLock<Regex> = LazyLock::new(|| js(r"\bmutation\b", ""));

fn nested(text: &str) -> bool {
    may_match(&NESTED, &text.to_ascii_lowercase())
}

pub fn has_gh_send(command: &str) -> bool {
    match shell_segments(command) {
        Some(segments) => segments.iter().any(sends),
        None => nested(command),
    }
}

fn sends(segment: &Segment) -> bool {
    let Segment { words, expanded, .. } = segment;
    if words.iter().any(|word| nested(word)) {
        return true;
    }
    words.iter().enumerate().any(|(index, word)| {
        if base_name(word) != "gh" {
            return false;
        }
        let rest = &words[index + 1..];
        let named = |names: &[&str]| names.iter().enumerate().all(|(at, name)| rest.get(at).is_some_and(|word| word.to_lowercase() == *name));
        let Some((names, sends)) = SUBCOMMANDS.iter().find(|(names, _)| named(names)) else { return false };
        let wrapped = words[..index].iter().any(|word| is_command_word(word));
        let from = index + 1 + names.len();
        wrapped || segment.opens_subshell() || sends(&words[from..], &expanded[from..])
    })
}

fn has_flag(arg: &str, flag: &str) -> bool {
    arg.strip_prefix(flag).is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
}

fn short_flag(arg: &str) -> Option<(char, &str)> {
    let mut rest = arg.strip_prefix('-')?.trim_start_matches(['i', 'h']).chars();
    let flag = rest.next().filter(|flag| *flag != '-')?;
    Some((flag, rest.as_str()))
}

fn is_graphql(arg: &str) -> bool {
    let arg = arg.to_lowercase();
    arg == "graphql" || arg.ends_with("/graphql")
}

fn reads_only(args: &[String], expanded: &[bool]) -> bool {
    if args.iter().any(|arg| is_graphql(arg)) {
        return graphql_reads_only(args, expanded);
    }
    let mut fields = false;
    let mut explicit_get = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if arg.starts_with('$') || has_flag(arg, "--input") {
            return false;
        }
        if has_flag(arg, "--field") || has_flag(arg, "--raw-field") {
            fields = true;
            continue;
        }
        let method = if arg == "--method" {
            args.next().unwrap_or_default()
        } else if let Some(method) = arg.strip_prefix("--method=") {
            method
        } else {
            match short_flag(arg) {
                Some(('X', rest)) => match rest.strip_prefix('=').unwrap_or(rest) {
                    "" => args.next().unwrap_or_default(),
                    method => method,
                },
                Some(('f' | 'F', _)) => {
                    fields = true;
                    continue;
                }
                _ => continue,
            }
        };
        if method.to_uppercase() != "GET" {
            return false;
        }
        explicit_get = true;
    }
    !fields || explicit_get
}

fn graphql_reads_only(args: &[String], expanded: &[bool]) -> bool {
    let mut query = false;
    let mut args = args.iter().map(String::as_str).zip(expanded.iter().copied());
    while let Some((arg, arg_expanded)) = args.next() {
        if has_flag(arg, "--input") {
            return false;
        }
        let long = arg.strip_prefix("--raw-field").or_else(|| arg.strip_prefix("--field"));
        let attached = match (long, short_flag(arg)) {
            (Some(""), _) | (None, Some(('f' | 'F', ""))) => None,
            (Some(rest), _) if rest.starts_with('=') => Some(&rest[1..]),
            (None, Some(('f' | 'F', rest))) => Some(rest),
            _ => continue,
        };
        let Some((value, value_expanded)) = attached.map(|value| (value, arg_expanded)).or_else(|| args.next()) else { continue };
        if value_expanded {
            return false;
        }
        let (key, body) = value.split_once('=').unwrap_or_default();
        if body.starts_with('@') || may_match(&MUTATION, &body.to_ascii_lowercase()) {
            return false;
        }
        query |= key == "query" && !text::trim(body).is_empty();
    }
    query
}

fn edits_text(args: &[String]) -> bool {
    args.iter().any(|arg| {
        arg.starts_with('$')
            || arg.strip_prefix('-').is_some_and(|rest| rest.starts_with(['b', 'F', 't']))
            || ["--body", "--body-file", "--title"].iter().any(|flag| has_flag(arg, flag))
    })
}
