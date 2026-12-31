use std::future::Future;

use jskit::{Result, Value, json, num, text, time, value};
use serde_json::Map;
use shared_session::AgentKind;

use super::debugging;
use crate::agent_checks::{Ledger, compact};
use crate::retrieval_eval::table::table;

const CELL: usize = 96;
const ERROR: &str = "오류";

#[derive(Default)]
pub struct Trace {
    pub same: Ledger,
    pub noted: Ledger,
}

pub async fn step(same: &Ledger, name: &str, body: impl Future<Output = Result<()>>) {
    let (started, before) = (time::now_ms(), same.entries());
    if let Err(error) = body.await {
        same.put(name, format!("{ERROR} — {}", error.message()));
    }
    if debugging() {
        let changed: Map<String, Value> = same.entries().into_iter().filter(|(key, value)| before.get(key) != Some(value)).collect();
        let changed = json::stringify(&Value::Object(changed));
        eprintln!("  · {name} {}초 {}", num::to_string(num::round((time::now_ms() - started) as f64 / 1000.0)), text::slice(&changed, 0, 600));
    }
}

pub fn cell(text: &str) -> String {
    if text::len(text) > CELL { format!("{}…", text::slice(text, 0, CELL as i64)) } else { text.to_owned() }
}

pub struct Comparison {
    pub text: String,
    pub different: Vec<String>,
    pub failed: Vec<String>,
    pub passed: bool,
}

pub fn compare(traces: &[(AgentKind, Trace)]) -> Comparison {
    let keys = traces.first().map(|(_, trace)| trace.same.keys()).unwrap_or_default();
    let (mut rows, mut different, mut failed) = (Map::new(), Vec::new(), Vec::new());
    for key in &keys {
        let texts: Vec<String> = traces.iter().map(|(_, trace)| trace.same.text(key)).collect();
        let equal = texts.iter().all(|text| *text == texts[0]);
        let mut row: Map<String, Value> = traces.iter().zip(&texts).map(|((kind, _), text)| (kind.to_string(), value!(cell(text)))).collect();
        row.insert("같은가".to_owned(), value!(if equal { "같음" } else { "다름" }));
        rows.insert(key.clone(), Value::Object(row));
        if !equal {
            different.push(key.clone());
        }
        let is_error = |value: Value| value.as_str().is_some_and(|text| text.starts_with(ERROR));
        if traces.iter().any(|(_, trace)| trace.same.get(key).is_some_and(is_error)) {
            failed.push(key.clone());
        }
    }
    let mut lines = vec![table(&Value::Object(rows))];
    for key in &different {
        lines.extend(traces.iter().map(|(kind, trace)| format!("다름 {key} {kind}: {}", trace.same.text(key))));
    }
    lines.push("\n견주지 않고 적는 것(에이전트마다의 판단·길):".to_owned());
    lines.extend(traces.iter().map(|(kind, trace)| format!("{kind} {}", json::stringify(&compact(Value::Object(trace.noted.entries()))))));
    lines.push(if traces.len() < 2 {
        format!("\n한 에이전트만 돌렸습니다 — 견주지 않았습니다({}가지, 오류 {})", keys.len(), failed.len())
    } else if different.is_empty() {
        format!("\n같음 — 견준 {}가지가 두 에이전트에서 같습니다", keys.len())
    } else {
        format!("\n다름 — {}", different.join(", "))
    });
    let passed = different.is_empty() && failed.is_empty();
    Comparison { text: lines.join("\n"), different, failed, passed }
}
