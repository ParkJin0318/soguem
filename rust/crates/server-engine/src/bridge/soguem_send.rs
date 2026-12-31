use std::sync::LazyLock;

use jskit::regex::{Regex, js};
use jskit::text;

use super::shell_words::{Segment, base_name, is_command_word, may_match, shell_segments};

pub const LOCAL_NAMESPACES: &[&str] = &["calendar", "meeting", "knowledge", "wiki", "server", "packs"];

jskit::string_enum! {
    pub enum ConfirmedCall { External = "external", Local = "local" }
}

const CONFIRM: &str = "--confirm";
const PROGRAM: &str = "soguem";
const RUNNERS: &[&str] =
    &["xargs", "sudo", "doas", "exec", "eval", "nice", "timeout", "gtimeout", "caffeinate", "watch", "parallel", "unbuffer", "stdbuf", "script", "find"];
const HEREDOC_RUNNERS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "source",
    ".",
    "eval",
    "xargs",
    "python",
    "python3",
    "node",
    "bun",
    "deno",
    "ruby",
    "perl",
    "php",
    "osascript",
    "swift",
    "uv",
    "npx",
    "bunx",
    "tsx",
];

static NESTED_EXTERNAL: LazyLock<Regex> = LazyLock::new(|| js(&format!(r#"(?:^|[\s;&|(`'"/])soguem\s+(?!(?:{})(?:\s|$))\S"#, LOCAL_NAMESPACES.join("|")), ""));
static NESTED_ANY: LazyLock<Regex> = LazyLock::new(|| js(r#"(?:^|[\s;&|(`'"/])soguem\s"#, ""));
static LITERAL_HEREDOC: LazyLock<Regex> = LazyLock::new(|| js(r#"<<-?\s*(['"])([A-Za-z_][A-Za-z0-9_]*)\1"#, "g"));

struct Heredoc<'a> {
    name: &'a str,
    tabs: bool,
    runs: bool,
}

impl Heredoc<'_> {
    fn closes(&self, line: &str) -> bool {
        self.name == if self.tabs { line.trim_start_matches('\t') } else { line }
    }
}

fn runs_input(before: &str) -> bool {
    let piece = before.rsplit([';', '&', '|', '(']).next().unwrap_or_default();
    piece.split(text::is_space).find(|word| !word.is_empty() && is_command_word(word)).is_some_and(|head| HEREDOC_RUNNERS.contains(&base_name(head).as_str()))
}

fn literal_heredocs(line: &str) -> Vec<Heredoc<'_>> {
    LITERAL_HEREDOC
        .captures_iter(line)
        .map_while(Result::ok)
        .filter_map(|captures| {
            let whole = captures.get(0)?;
            Some(Heredoc { name: captures.get(2)?.as_str(), tabs: whole.as_str().starts_with("<<-"), runs: runs_input(&line[..whole.start()]) })
        })
        .collect()
}

pub fn without_literal_heredocs(command: &str) -> String {
    let lines: Vec<&str> = command.split('\n').collect();
    let mut kept = Vec::new();
    let mut index = 0;
    while let Some(line) = lines.get(index) {
        kept.push(*line);
        index += 1;
        let heredocs = literal_heredocs(line);
        if heredocs.iter().any(|heredoc| heredoc.runs) {
            continue;
        }
        let end = heredocs.iter().try_fold(index, |at, heredoc| Some(at + lines[at..].iter().position(|line| heredoc.closes(line))? + 1));
        index = end.unwrap_or(index);
    }
    kept.join("\n")
}

fn is_confirm(word: &str) -> bool {
    word.to_lowercase().starts_with(CONFIRM)
}

fn names_external(text: &str) -> bool {
    may_match(&NESTED_EXTERNAL, &text.to_ascii_lowercase())
}

pub fn confirmed_soguem_call(command: &str) -> Option<ConfirmedCall> {
    let visible = without_literal_heredocs(command);
    let segments = shell_segments(&visible);
    let confirms = |segments: &[Segment]| segments.iter().any(|segment| segment.words.iter().any(|word| is_confirm(word)));
    let confirmed = command.to_lowercase().contains(CONFIRM)
        || shell_segments(command).is_some_and(|segments| confirms(&segments))
        || segments.as_deref().is_some_and(confirms);
    if !confirmed {
        return None;
    }
    let Some(segments) = segments else {
        return if names_external(&visible) {
            Some(ConfirmedCall::External)
        } else {
            may_match(&NESTED_ANY, &visible.to_ascii_lowercase()).then_some(ConfirmedCall::Local)
        };
    };
    let mut call = None;
    for segment in &segments {
        match segment_call(segment) {
            Some(ConfirmedCall::External) => return Some(ConfirmedCall::External),
            Some(ConfirmedCall::Local) => call = Some(ConfirmedCall::Local),
            None => {}
        }
    }
    call
}

fn segment_call(segment: &Segment) -> Option<ConfirmedCall> {
    let Segment { words, expanded, .. } = segment;
    if words.iter().any(|word| word.contains(text::is_space) && names_external(word)) {
        return Some(ConfirmedCall::External);
    }
    let head = segment.head()?;
    let mut call = None;
    for index in (head..words.len()).filter(|index| base_name(&words[*index]) == PROGRAM) {
        let wrapped = index > head;
        if wrapped && !RUNNERS.contains(&base_name(&words[head]).as_str()) {
            continue;
        }
        let (rest, rest_expanded) = (&words[index + 1..], &expanded[index + 1..]);
        let hidden = wrapped || segment.opens_subshell() || rest_expanded.contains(&true);
        if !hidden && !rest.iter().any(|word| is_confirm(word)) {
            continue;
        }
        let namespace = rest.iter().position(|word| !word.starts_with('-'));
        let local = namespace.is_some_and(|at| !rest_expanded[at] && LOCAL_NAMESPACES.contains(&rest[at].to_lowercase().as_str()));
        if !local {
            return Some(ConfirmedCall::External);
        }
        call = Some(ConfirmedCall::Local);
    }
    call
}
