use std::cell::Cell;
use std::rc::Rc;

use agent_drivers::{GateCall, GateDecision, JsonObject};
use jskit::regex::{Regex, RegexExt, js};
use jskit::{Result, Value};
use server_data::expand_tilde;
use server_data::sys::{is_absolute, join, real_path, resolve};
use server_session::SessionGate;

use crate::tools::{KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL, KNOWLEDGE_SEARCH_TOOL};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KnowledgeVia {
    #[default]
    Mcp,
    Cli,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeGateContext {
    pub roots: Vec<String>,
    pub has_wiki: bool,
    pub has_meeting: Option<bool>,
    pub via: Option<KnowledgeVia>,
}

pub fn knowledge_denial(tool_name: &str, input: &JsonObject, cwd: Option<&str>, searched: bool, context: &KnowledgeGateContext) -> Option<String> {
    if searched {
        return None;
    }
    let via = context.via.unwrap_or_default();
    if context.has_wiki
        && let Some(root) = wiki_scan(tool_name, input, cwd, &context.roots)
    {
        return Some(grep_reason(root, if via == KnowledgeVia::Cli { "`soguem knowledge search <주제>`" } else { KNOWLEDGE_SEARCH_TOOL }));
    }
    let content = content_scan(tool_name, input)?;
    (context.has_meeting == Some(true)).then(|| content_reason(&content, via))
}

struct KnowledgeGate<Context> {
    context: Context,
    searched: Cell<bool>,
}

pub fn knowledge_gate(context: impl Fn() -> KnowledgeGateContext + 'static) -> Rc<dyn SessionGate> {
    Rc::new(KnowledgeGate { context, searched: Cell::new(false) })
}

impl<Context: Fn() -> KnowledgeGateContext> SessionGate for KnowledgeGate<Context> {
    fn turn_started(&self) {
        self.searched.set(false);
    }

    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>> {
        let tool = call.tool_name.as_str();
        let searches = [KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL].contains(&tool);
        if searches || (tool == "Bash" && word(&call.input, "command").is_some_and(is_cli_search)) {
            self.searched.set(true);
            return Ok(None);
        }
        let reason = knowledge_denial(tool, &call.input, call.cwd.as_deref(), self.searched.get(), &(self.context)());
        Ok(reason.map(GateDecision::deny))
    }
}

const SEARCH_COMMAND: &str = r"(?:^|[\s|;&(`])(?:grep|egrep|fgrep|rg|ag|ack|find|fd)(?=\s)";
const LONGEST_PATH: usize = 4096;
const CLI_SEARCH: &str = r"(?:^|[\s|;&(`])soguem\s+knowledge\s+(?:search|get)\b";

fn word<'a>(input: &'a JsonObject, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn is_cli_search(command: &str) -> bool {
    js(CLI_SEARCH, "").test(command)
}

fn grep_reason(root: &str, search_tool: &str) -> String {
    format!(
        "위키({root})는 {search_tool} 로 먼저 찾는다 — 낱말이 달라도 뜻으로 찾고 문서와 절을 돌려준다. 질의에는 찾는 주제만 넣는다. 찾은 뒤 어떤 낱말이 실제로 적혔는지 확인하려면 이 호출을 다시 부른다."
    )
}

struct ContentScan {
    key: Option<String>,
}

const CONTENT_READ: &str = r"\bsoguem\s+meeting\s+show\b";
const CONTENT_SPOOL: &str = r#"\/soguem-cli\/out\/meeting-show[^\s'"`;|&)]*"#;
const GREP: &str = r"(?:^|[\s|;&(`])(?<!git\s)(?:grep|egrep|fgrep|rg|ag|ack)\s+";
const SEGMENT: &str = r"&&|\|\||;|\n";

fn split<'a>(regex: &Regex, text: &'a str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut at = 0;
    for found in regex.find_iter(text).map_while(|found| found.ok()) {
        parts.push(&text[at..found.start()]);
        at = found.end();
    }
    parts.push(&text[at..]);
    parts
}

fn content_scan(tool_name: &str, input: &JsonObject) -> Option<ContentScan> {
    if tool_name == "Grep" {
        let spooled = word(input, "path").is_some_and(|path| js(CONTENT_SPOOL, "").test(path));
        return (spooled && topical(word(input, "pattern").unwrap_or_default())).then_some(ContentScan { key: None });
    }
    if tool_name != "Bash" {
        return None;
    }
    let command = without_heredocs(word(input, "command")?);
    for segment in split(&js(SEGMENT, ""), &command) {
        let Ok(Some(read)) = js(CONTENT_READ, "").find(segment) else { continue };
        let piped = &segment[read.end()..];
        if let Ok(Some(pipe)) = js(r"\|(?!\|)", "").find(piped)
            && topical_grep(&piped[pipe.start()..])
        {
            return Some(scan_of(segment));
        }
    }
    (js(CONTENT_SPOOL, "").test(&command) && topical_grep(&command)).then(|| scan_of(&command))
}

fn without_heredocs(command: &str) -> String {
    js(r#"<<-?\s*(["']?)(\w+)\1[^\n]*\n[\s\S]*?\n\s*\2(?=\s|$)"#, "g").replace_with(command, |_| String::new())
}

fn scan_of(text: &str) -> ContentScan {
    let key = js(r#"\bmeeting\s+show\s+["']?([0-9A-Fa-f-]{4,})"#, "").group(text, 1);
    ContentScan { key: key.map(|key| key.chars().take(8).collect()) }
}

fn topical_grep(text: &str) -> bool {
    js(GREP, "g").find_iter(text).map_while(|found| found.ok()).any(|found| {
        let (patterns, skip) = grep_patterns(until_pipe(&text[found.end()..]));
        !skip && patterns.iter().any(|pattern| topical(pattern))
    })
}

fn until_pipe(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut quote = None;
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        match quote {
            Some(b'"') if byte == b'\\' => at += 1,
            Some(open) if byte == open => quote = None,
            Some(_) => {}
            None => match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'|' | b';' | b'\n' => return &text[..at],
                b'&' if bytes.get(at + 1) == Some(&b'&') => return &text[..at],
                _ => {}
            },
        }
        at += 1;
    }
    text
}

fn grep_patterns(rest: &str) -> (Vec<String>, bool) {
    let tokens = js(r#""((?:[^"\\]|\\.)*)"|'([^']*)'|(\S+)"#, "g");
    let mut tokens = tokens.captures_iter(rest).map_while(|found| found.ok()).map(|found| {
        let text = found.get(1).or(found.get(2)).or(found.get(3)).map_or("", |group| group.as_str());
        (text.to_owned(), found.get(3).is_some_and(|bare| bare.as_str().starts_with('-')))
    });
    let mut patterns = Vec::new();
    let mut skip = false;
    while let Some((text, flag)) = tokens.next() {
        if !flag {
            if patterns.is_empty() {
                patterns.push(text);
            }
            break;
        }
        if text == "-e" || text == "--regexp" {
            patterns.extend(tokens.next().map(|(next, _)| next));
            continue;
        }
        if js(r"^-[A-Za-z]*[vcl][A-Za-z]*$", "").test(&text) || js(r"^--(?:invert-match|count|files-with-matches)$", "").test(&text) {
            skip = true;
        }
        if js(r"^-[ABCm]$", "").test(&text) {
            tokens.next();
        }
    }
    (patterns, skip)
}

fn topical(pattern: &str) -> bool {
    split(&js(r"\\?\|", ""), pattern).into_iter().any(|branch| {
        let trimmed = js(r"^[\s(]+|\\b", "g").replace_with(branch, |_| String::new());
        let words = js(r"\[[^\]]*\]", "g").replace_with(&trimmed, |_| String::new());
        let words = js(r"\b[A-Z]{1,5}-\d*", "g").replace_with(&words, |_| String::new());
        if !js(r"[가-힣]|[A-Za-z]{2,}|\d{3,}", "").test(&words) {
            return false;
        }
        let literal = [r"https?|:\/\/", r#"^"[\w.-]+"\s*:"#, r"^\d{4}-\d{1,2}(?:-|\b|$)|^\d{1,2}[/.-]\d{1,2}(?:\b|$)", r"^(?:\^|#|[A-Z]{1,5}-[\d[(])"];
        !literal.iter().any(|source| js(source, "").test(&trimmed))
    })
}

fn content_reason(scan: &ContentScan, via: KnowledgeVia) -> String {
    let within = format!("meeting:{}", scan.key.as_deref().unwrap_or("<id 앞 8자>"));
    let search = match via {
        KnowledgeVia::Cli => format!("`soguem knowledge search <주제> --within {within}`"),
        KnowledgeVia::Mcp => format!("{KNOWLEDGE_SEARCH_TOOL} 에 within: {within}"),
    };
    format!(
        "미팅 안은 grep 대신 {search} 를 주고 먼저 찾는다 — 낱말이 달라도 뜻으로 찾고 그 안의 절·전사를 순위대로 돌려준다. 스펙의 원천으로 읽을 때는 `--spool-threshold 1` 로 받아 끝까지 Read 한다. 찾은 뒤 낱말이 실제로 적혔는지 확인하려면 이 호출을 다시 부른다."
    )
}

fn expand(path: &str, cwd: Option<&str>) -> String {
    let tilde = expand_tilde(path);
    real(&if is_absolute(&tilde) { resolve(&[&tilde]) } else { resolve(&[cwd.unwrap_or("/"), &tilde]) })
}

fn real(path: &str) -> String {
    let mut known = path;
    while let Some(at) = known.rfind('/') {
        if known.len() <= LONGEST_PATH
            && let Ok(found) = real_path(known)
        {
            return join(&[&found, &path[known.len()..]]);
        }
        known = &known[..at];
    }
    path.to_owned()
}

fn inside(path: &str, root: &str) -> bool {
    path.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn holding<'a>(path: &str, roots: &'a [String]) -> Option<&'a str> {
    roots.iter().map(String::as_str).find(|root| inside(path, root))
}

fn command_touches<'a>(command: &str, roots: &'a [String], cwd: Option<&str>) -> Option<&'a str> {
    if !js(SEARCH_COMMAND, "").test(command) {
        return None;
    }
    split(&js(r"[\s=;|&()`]+", ""), command).into_iter().find_map(|raw| {
        let word = js(r#"^["']|["']$"#, "g").replace_with(raw, |_| String::new());
        if word.is_empty() || word.starts_with('-') {
            return None;
        }
        let pathlike = word.contains('/') || word.starts_with('~') || word == "." || word == "..";
        if !pathlike && cwd.is_none() {
            return None;
        }
        holding(&expand(&word, cwd), roots)
    })
}

fn wiki_scan<'a>(tool_name: &str, input: &JsonObject, cwd: Option<&str>, roots: &'a [String]) -> Option<&'a str> {
    if roots.is_empty() {
        return None;
    }
    match tool_name {
        "Grep" | "Glob" => {
            let path = word(input, "path").filter(|path| !path.is_empty())?;
            holding(&expand(path, cwd), roots)
        }
        "Bash" => command_touches(word(input, "command").unwrap_or_default(), roots, cwd),
        _ => None,
    }
}
