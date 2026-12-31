use std::fs;

use agent_drivers::JsonObject;
use jskit::{Num, Value, json, time};
use serde::Deserialize;
use xtask::retrieval_eval::meetings::read_meetings;
use xtask::retrieval_eval::session_greps::Survey;
use xtask::retrieval_eval::sessions::{Call, Run, Scenario, Setup, report_table, says_yes};
use xtask::retrieval_eval::table::table;

const WIKI: &str = "/vault/wiki";

#[derive(Deserialize)]
struct Printed {
    table: Value,
    printed: String,
}

#[derive(Deserialize)]
struct Greps {
    lines: Vec<Value>,
    printed: String,
    saved: String,
}

#[test]
fn 표를_골든과_같게_그린다() {
    let tables: Vec<Printed> = serde_json::from_str(include_str!("golden/tables.json")).unwrap();
    for Printed { table: rows, printed } in tables {
        assert_eq!(table(&rows), printed);
    }
}

#[test]
fn 지난_세션에서_검색_없이_훑은_횟수를_골든과_같게_센다() {
    let Greps { lines, printed, saved } = serde_json::from_str(include_str!("golden/session-greps.json")).unwrap();
    let root = tempfile::tempdir().unwrap();
    let write = |path: &str, content: &str| {
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    };
    let lines: Vec<String> = lines.iter().map(json::stringify).collect();
    let hello = r#"{"type":"user","message":{"content":"안녕"},"cwd":"/repo"}"#;
    write("-repo/0123456789abcdef.jsonl", &format!("{}\n{{깨진 줄\n", lines.join("\n")));
    write("-repo/fedcba9876543210.jsonl", hello);
    write("-repo/note.txt", hello);
    write("-prompt-eval-x/aaaa.jsonl", hello);

    let since = time::parse("2020-01-01").unwrap();
    let mut survey = Survey::new(Some(WIKI));
    survey.read(root.path().to_str().unwrap(), since as f64).unwrap();
    assert_eq!(survey.printed(&time::iso(since)), printed);
    assert_eq!(survey.saved(&time::iso(since)), saved);

    let mut later = Survey::new(Some(WIKI));
    later.read(root.path().to_str().unwrap(), time::now_ms() as f64 + 60_000.0).unwrap();
    assert_eq!(later.tally.sessions, 0);
}

fn call(name: &str, input: Value) -> Call {
    let input: JsonObject = input.as_object().unwrap().clone();
    Call { id: "t".to_owned(), name: name.to_owned(), input, parent: None }
}

fn done(run: usize, calls: Vec<Call>, correct: bool, cost: f64) -> Run {
    Run {
        scenario: "wiki".to_owned(),
        cell: Setup::McpGate,
        run,
        turns: calls.len() + 1,
        calls,
        denials: 1,
        cost_usd: Num(cost),
        answer: "답".to_owned(),
        error: None,
        correct,
    }
}

#[test]
fn 세션_평가는_칸마다_첫_맥락과_부른_횟수를_줄인다() {
    let search = || call("mcp__knowledge__search", serde_json::json!({ "query": "재순위" }));
    let grep = || call("Bash", serde_json::json!({ "command": "grep -rn 재순위 /vault/wiki" }));
    let read = call("Read", serde_json::json!({ "file_path": "/vault/wiki/a.html" }));
    let code = call("Read", serde_json::json!({ "file_path": "/repo/a.rs" }));
    let runs = [done(0, vec![code, search(), read], true, 0.123), done(1, vec![grep(), search(), search()], false, 0.2)];
    let scenario = Scenario { id: "wiki".to_owned(), prompt: String::new(), expected: String::new() };
    let table = report_table(&[scenario], &[Setup::McpGate, Setup::Cli], &runs, WIKI);
    let wanted = serde_json::json!({
        "wiki/mcp-gate": {
            "n": 2, "첫 맥락=search": "1/2", "search 호출": 1.5, "위키 grep": 0.5, "위키 Read": 0.5, "거절": 1, "맞음": "1/2", "턴": 4, "비용": 0.16,
        },
        "wiki/cli": {
            "n": 0, "첫 맥락=search": "0/0", "search 호출": 0, "위키 grep": 0, "위키 Read": 0, "거절": 0, "맞음": "0/0", "턴": 0, "비용": 0,
        },
    });
    assert_eq!(json::stringify(&table), json::stringify(&wanted));
    assert_eq!(
        json::stringify(&done(0, Vec::new(), true, 0.5)),
        r#"{"scenario":"wiki","cell":"mcp-gate","run":0,"calls":[],"denials":1,"costUSD":0.5,"turns":1,"answer":"답","correct":true}"#
    );
}

#[test]
fn 판정은_첫_낱말이_yes_일_때만_맞음이다() {
    for verdict in ["YES", " **yes** — 맞다", "\"Yes.\""] {
        assert!(says_yes(verdict), "{verdict}");
    }
    for verdict in ["NO", "No, YES 가 아니다", "YESTERDAY", ""] {
        assert!(!says_yes(verdict), "{verdict}");
    }
}

#[test]
fn 미팅은_새것부터_놓고_스키마에_맞지_않는_줄은_뺀다() {
    let row = |id: &str, scheduled: &str, started: Option<&str>| {
        let mut row = serde_json::json!({ "id": id, "title": id, "scheduledAt": scheduled, "status": "done" });
        if let Some(started) = started {
            row["startedAt"] = started.into();
        }
        row.to_string()
    };
    let rows = [
        row("a", "2026-01-01T00:00:00Z", None),
        row("b", "2025-12-01T00:00:00Z", Some("2026-02-01T00:00:00Z")),
        r#"{"id":"broken"}"#.to_owned(),
        row("c", "2026-01-15T00:00:00Z", None),
    ];
    let ids: Vec<String> = read_meetings(&rows).unwrap().into_iter().map(|meeting| meeting.id).collect();
    assert_eq!(ids, ["b", "c", "a"]);
    assert!(read_meetings(&["{".to_owned()]).is_err());
}
