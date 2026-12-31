use std::collections::HashSet;

use agent_drivers::JsonObject;
use indexmap::IndexMap;
use jskit::json::{display, parse, pretty, stringify};
use jskit::num::{round, to_string};
use jskit::regex::RegexExt;
use jskit::{Result, Value, bail, err, re, text, time};
use serde::Serialize;
use serde_json::json;
use server_data::sys::{basename, homedir, is_directory, join, mkdir_all, read_dir, read_text, stat, write_file};
use server_knowledge::{KNOWLEDGE_SEARCH_TOOL, KnowledgeGateContext, knowledge_denial};

use super::flags::Flags;
use super::results_folder;

const DAY_MS: f64 = 86_400_000.0;
const EXAMPLES: usize = 30;

jskit::string_enum! {
    pub enum Topic { Meeting = "meeting", Wiki = "wiki" }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TopicCounts {
    pub meeting: i64,
    pub wiki: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub sessions: i64,
    pub turns: i64,
    pub topical_before_search: TopicCounts,
    pub topical_after_search: i64,
    pub denied: i64,
    pub spool_ranges: IndexMap<String, i64>,
    pub spool_partial_reads: IndexMap<String, i64>,
    pub searches: IndexMap<String, i64>,
    pub protocol_notice_filters: i64,
    pub sessions_with_topical: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Example {
    pub session: String,
    pub kind: Topic,
    pub command: String,
}

pub struct Survey {
    context: KnowledgeGateContext,
    pub tally: Tally,
    pub examples: Vec<Example>,
}

#[derive(Default)]
struct Reading {
    session: String,
    searched: bool,
    topical: bool,
    refused: HashSet<String>,
}

fn bump(counts: &mut IndexMap<String, i64>, key: &str) {
    *counts.entry(key.to_owned()).or_default() += 1;
}

fn topic_of(reason: &str) -> Topic {
    if reason.starts_with("미팅") { Topic::Meeting } else { Topic::Wiki }
}

fn field<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

fn parts(content: &Value) -> &[Value] {
    content.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The sources one search asked for, and whether it looked inside one document.
fn search_label(input: &JsonObject, command: &str) -> String {
    let sources = match input.get("sources").and_then(Value::as_array) {
        Some(sources) => sources.iter().map(display).collect::<Vec<_>>().join(","),
        None => re!(r"--source[\s=]([a-z,]+)").group(command, 1).unwrap_or_else(|| "all".to_owned()),
    };
    let within = input.get("within").is_some_and(Value::is_string) || re!(r"--within\s").test(command);
    format!("{sources}{}", if within { " within" } else { "" })
}

impl Survey {
    pub fn new(wiki_root: Option<&str>) -> Self {
        let context = KnowledgeGateContext {
            roots: wiki_root.map(str::to_owned).into_iter().collect(),
            has_wiki: wiki_root.is_some(),
            has_meeting: Some(true),
            via: None,
        };
        Survey { context, tally: Tally::default(), examples: Vec::new() }
    }

    pub fn read(&mut self, root: &str, since: f64) -> Result<()> {
        for folder in read_dir(root)? {
            let directory = join(&[root, &folder]);
            if folder.contains("prompt-eval") || !is_directory(&directory) {
                continue;
            }
            for name in read_dir(&directory)? {
                let path = join(&[&directory, &name]);
                if name.ends_with(".jsonl") && modified_ms(&path)? >= since {
                    self.scan(&basename(&path), &read_text(&path)?);
                }
            }
        }
        Ok(())
    }

    fn scan(&mut self, name: &str, transcript: &str) {
        let mut reading = Reading { session: text::slice(name, 0, 8).to_owned(), ..Reading::default() };
        for row in transcript.split('\n').filter(|line| !line.is_empty()).filter_map(parse) {
            let content = &row["message"]["content"];
            match row["type"].as_str() {
                Some("user") => self.heard(content, &mut reading),
                Some("assistant") => {
                    for part in parts(content).iter().filter(|part| part["type"] == "tool_use") {
                        self.used(part, row["cwd"].as_str(), &mut reading);
                    }
                }
                _ => {}
            }
        }
        self.tally.sessions += 1;
        self.tally.sessions_with_topical += i64::from(reading.topical);
    }

    fn heard(&mut self, content: &Value, reading: &mut Reading) {
        if content.is_string() || parts(content).iter().any(|part| part["type"] == "text") {
            reading.searched = false;
            self.tally.turns += 1;
        }
        let refused = |part: &&Value| part["type"] == "tool_result" && reading.refused.contains(field(part, "tool_use_id"));
        for part in parts(content).iter().filter(refused) {
            let reply = match &part["content"] {
                Value::String(reply) => reply.clone(),
                Value::Null => String::new(),
                other => stringify(other),
            };
            self.tally.denied += i64::from(re!("grep 대신|로 먼저 찾는다").test(&reply));
        }
    }

    fn used(&mut self, part: &Value, cwd: Option<&str>, reading: &mut Reading) {
        let empty = JsonObject::new();
        let input = part["input"].as_object().unwrap_or(&empty);
        let (name, command) = (field(part, "name"), field(&part["input"], "command"));
        let shell = name == "Bash";
        if name == KNOWLEDGE_SEARCH_TOOL || (shell && re!(r"(?-u:\b)soguem\s+knowledge\s+search(?-u:\b)").test(command)) {
            reading.searched = true;
            bump(&mut self.tally.searches, &search_label(input, command));
            return;
        }
        if matches!(name, "mcp__knowledge__get" | "mcp__knowledge__links") {
            reading.searched = true;
            return;
        }
        self.tally.protocol_notice_filters += i64::from(shell && re!(r#"grep -v ['"]\^참고"#).test(command));
        if let Some(reason) = knowledge_denial(name, input, cwd, false, &self.context) {
            reading.refused.insert(field(part, "id").to_owned());
            self.refused(topic_of(&reason), input, command, reading);
        }
        self.reopened(name, input, command);
    }

    fn refused(&mut self, kind: Topic, input: &JsonObject, command: &str, reading: &mut Reading) {
        if reading.searched {
            self.tally.topical_after_search += 1;
            return;
        }
        reading.topical = true;
        match kind {
            Topic::Meeting => self.tally.topical_before_search.meeting += 1,
            Topic::Wiki => self.tally.topical_before_search.wiki += 1,
        }
        if self.examples.len() < EXAMPLES {
            let shown = if command.is_empty() { stringify(input) } else { command.to_owned() };
            self.examples.push(Example { session: reading.session.clone(), kind, command: text::slice(&shown, 0, 200).to_owned() });
        }
    }

    /// Reading a saved CLI output piece by piece shows that its summary was not enough.
    fn reopened(&mut self, name: &str, input: &JsonObject, command: &str) {
        let place = if command.is_empty() { input.get("file_path").map(display).unwrap_or_default() } else { command.to_owned() };
        let Some(spool) = re!(r"/soguem-cli/out/([a-z][a-z-]*?)-[0-9]{4}-").group(&place, 1) else { return };
        if name == "Bash" && re!(r#"(?-u:\b)sed\s+-n(?-u:\b)|(?-u:\b)awk\s+['"]/"#).test(command) {
            bump(&mut self.tally.spool_ranges, &spool);
        }
        if name == "Read" && (input.contains_key("offset") || input.contains_key("limit")) {
            bump(&mut self.tally.spool_partial_reads, &spool);
        }
    }

    pub fn printed(&self, since: &str) -> String {
        let Tally { sessions, sessions_with_topical, denied, ref topical_before_search, .. } = self.tally;
        let mut shown = json!({ "since": since });
        jskit::json::assign(shown.as_object_mut().expect("an object was written above"), json!(self.tally).as_object().expect("the tally is a struct"));
        let per100 = |count: i64| to_string(round(count as f64 / sessions.max(1) as f64 * 1000.0) / 10.0);
        let TopicCounts { meeting, wiki } = *topical_before_search;
        format!(
            "{}\n세션 100개당 검색 전 주제 grep {}번(미팅 {}), 그런 세션 {sessions_with_topical}/{sessions}, 관문 거절 {denied}\n",
            pretty(&shown),
            per100(meeting + wiki),
            per100(meeting),
        )
    }

    pub fn saved(&self, since: &str) -> String {
        pretty(&json!({ "since": since, "tally": self.tally, "examples": self.examples }))
    }
}

fn modified_ms(path: &str) -> Result<f64> {
    let since = stat(path)?.modified()?.duration_since(std::time::UNIX_EPOCH);
    Ok(since.map_or(0.0, |since| since.as_secs_f64() * 1000.0))
}

fn since_ms(flags: &Flags) -> Result<f64> {
    if let Some(day) = flags.value("--since") {
        return time::parse(day).map(|ms| ms as f64).ok_or_else(|| err!("--since 의 날짜를 읽지 못했습니다: {day}"));
    }
    let days = flags.number("--days", 30.0);
    if !days.is_finite() {
        bail!("--days 는 수여야 합니다");
    }
    Ok(time::now_ms() as f64 - days * DAY_MS)
}

pub fn command(args: Vec<String>) -> Result<()> {
    let flags = Flags::new(args);
    let root = flags.value("--projects").map_or_else(|| join(&[&homedir(), ".claude", "projects"]), str::to_owned);
    let since = since_ms(&flags)?;
    let label = flags.value("--label").map_or_else(|| time::now_iso()[..10].to_owned(), str::to_owned);
    let mut survey = Survey::new(flags.value("--wiki"));
    survey.read(&root, since)?;
    let since = time::iso(since as i64);
    print!("{}", survey.printed(&since));
    let results = results_folder().to_string_lossy().into_owned();
    mkdir_all(&results)?;
    write_file(&join(&[&results, &format!("session-greps-{label}.json")]), survey.saved(&since))
}
