use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};

use indexmap::IndexMap;
use jskit::{Result, json, re, regex::RegexExt, text};
use serde_json::{Map, Value, json};
use server_data::sys::{dirname, exists, join, lossy, mkdir_all, read_text, system_error, write_file};
use sha2::{Digest, Sha256};

const RECENT_LIMIT: usize = 100;
const SEARCH_LIMIT: usize = 1_000;
const TAIL_BYTES: u64 = 2 * 1024 * 1024;
const INLINE_PASTE_LIMIT: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptHistoryEntry {
    pub display: String,
    pub project: String,
    pub session_id: Option<String>,
    pub timestamp: i64,
    pub pastes: Option<IndexMap<i64, String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptActivity {
    pub timestamp: i64,
    pub project: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecalledPrompt {
    pub display: String,
    pub pastes: Option<IndexMap<i64, String>>,
}

pub struct PromptHistory {
    path: String,
}

impl PromptHistory {
    pub fn new(path: &str) -> Self {
        Self { path: path.to_owned() }
    }

    pub fn at(home: &str) -> Self {
        Self::new(&join(&[home, ".claude", "history.jsonl"]))
    }

    fn paste_cache(&self) -> String {
        join(&[&dirname(&self.path), "paste-cache"])
    }

    pub fn recent(&self, project: &str) -> Vec<RecalledPrompt> {
        self.recent_up_to(project, RECENT_LIMIT)
    }

    pub fn recent_up_to(&self, project: &str, limit: usize) -> Vec<RecalledPrompt> {
        last(self.read(|recorded| recorded == Some(project)), limit)
    }

    pub fn everywhere(&self) -> Vec<RecalledPrompt> {
        last(self.read(|_| true), SEARCH_LIMIT)
    }

    pub fn activity(&self, since: i64) -> Vec<PromptActivity> {
        let Ok(text) = read_text(&self.path) else { return Vec::new() };
        let records = text.split('\n').filter(|line| !line.is_empty()).filter_map(json::parse);
        let activity = |record: Value| {
            let timestamp = record.get("timestamp")?.as_f64().filter(|at| at.is_finite() && *at >= since as f64)? as i64;
            Some(PromptActivity { timestamp, project: text_of(&record, "project"), session_id: text_of(&record, "sessionId") })
        };
        records.filter_map(activity).collect()
    }

    pub fn append(&self, entry: &PromptHistoryEntry) -> Result<()> {
        mkdir_all(&dirname(&self.path))?;
        let mut record = json!({
            "display": entry.display, "pastedContents": self.pasted_contents(entry), "timestamp": entry.timestamp, "project": entry.project,
        });
        if let Some(session_id) = &entry.session_id {
            record["sessionId"] = session_id.as_str().into();
        }
        let file = OpenOptions::new().create(true).append(true).open(&self.path);
        let mut file = file.map_err(|error| system_error(&error, "open", &format!("'{}'", self.path)))?;
        file.write_all(format!("{}\n", json::stringify(&record)).as_bytes())?;
        Ok(())
    }

    fn pasted_contents(&self, entry: &PromptHistoryEntry) -> Map<String, Value> {
        let mut pastes: Vec<(&i64, &String)> = entry.pastes.iter().flatten().collect();
        pastes.sort_by_key(|(id, _)| **id);
        let mut contents = Map::new();
        for (id, content) in pastes {
            if !entry.display.contains(&format!("[Pasted text #{id}")) {
                continue;
            }
            let kept = if text::len(content) > INLINE_PASTE_LIMIT { self.keep_paste(content).ok() } else { None };
            let paste = match kept {
                Some(hash) => json!({ "id": id, "type": "text", "contentHash": hash }),
                None => json!({ "id": id, "type": "text", "content": content }),
            };
            contents.insert(id.to_string(), paste);
        }
        contents
    }

    fn keep_paste(&self, content: &str) -> Result<String> {
        let digest = Sha256::digest(content.as_bytes());
        let hash: String = digest.iter().take(8).map(|byte| format!("{byte:02x}")).collect();
        let cache = self.paste_cache();
        mkdir_all(&cache)?;
        let file = join(&[&cache, &format!("{hash}.txt")]);
        if !exists(&file) {
            write_file(&file, content)?;
        }
        Ok(hash)
    }

    fn read(&self, include: impl Fn(Option<&str>) -> bool) -> Vec<RecalledPrompt> {
        let mut prompts: Vec<RecalledPrompt> = Vec::new();
        for record in self.tail_lines().iter().filter_map(|line| json::parse(line)) {
            if !include(record.get("project").and_then(Value::as_str)) {
                continue;
            }
            let Some(display) = text_of(&record, "display").filter(|display| !text::trim(display).is_empty()) else { continue };
            if prompts.last().is_some_and(|last| last.display == display) {
                continue;
            }
            prompts.push(RecalledPrompt { display, pastes: self.recall_pastes(&record) });
        }
        prompts
    }

    fn recall_pastes(&self, record: &Value) -> Option<IndexMap<i64, String>> {
        let mut pastes = IndexMap::new();
        for (key, paste) in record.get("pastedContents")?.as_object()? {
            let Ok(id) = key.parse() else { continue };
            if paste.get("type").and_then(Value::as_str) != Some("text") {
                continue;
            }
            if let Some(content) = text_of(paste, "content") {
                pastes.insert(id, content);
            } else if let Some(hash) = text_of(paste, "contentHash").filter(|hash| re!("^[0-9a-f]{16}$").test(hash))
                && let Ok(content) = read_text(&join(&[&self.paste_cache(), &format!("{hash}.txt")]))
            {
                pastes.insert(id, content);
            }
        }
        (!pastes.is_empty()).then_some(pastes)
    }

    fn tail_lines(&self) -> Vec<String> {
        let Ok((bytes, cut)) = self.tail() else { return Vec::new() };
        lossy(bytes).split('\n').skip(usize::from(cut)).filter(|line| !line.is_empty()).map(str::to_owned).collect()
    }

    fn tail(&self) -> Result<(Vec<u8>, bool)> {
        let mut file = File::open(&self.path)?;
        let size = file.metadata()?.len();
        file.seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES)))?;
        let mut bytes = Vec::new();
        file.take(TAIL_BYTES).read_to_end(&mut bytes)?;
        Ok((bytes, size > TAIL_BYTES))
    }
}

fn last(mut prompts: Vec<RecalledPrompt>, limit: usize) -> Vec<RecalledPrompt> {
    prompts.split_off(prompts.len().saturating_sub(limit))
}

fn text_of(record: &Value, key: &str) -> Option<String> {
    record.get(key)?.as_str().map(str::to_owned)
}
