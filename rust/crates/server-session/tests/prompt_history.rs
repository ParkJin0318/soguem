mod workspace;

use std::fs::OpenOptions;
use std::io::Write;

use indexmap::IndexMap;
use serde_json::{Value, json};
use server_session::{PromptHistory, PromptHistoryEntry, RecalledPrompt};
use workspace::Folder;

const FILE: &str = ".claude/history.jsonl";

fn fixture() -> (Folder, PromptHistory) {
    let home = Folder::new();
    let history = PromptHistory::at(home.path());
    (home, history)
}

fn entry(display: &str, project: &str, timestamp: i64) -> PromptHistoryEntry {
    PromptHistoryEntry { display: display.to_owned(), project: project.to_owned(), timestamp, ..Default::default() }
}

fn recalled(display: &str) -> RecalledPrompt {
    RecalledPrompt { display: display.to_owned(), pastes: None }
}

#[test]
fn 더한_줄은_터미널의_줄과_같은_키_순서다_폴더가_없으면_만든다() {
    let (home, history) = fixture();
    history.append(&PromptHistoryEntry { session_id: Some("sid".to_owned()), ..entry("/compact", "/repo", 1_792_000_000_000) }).unwrap();
    history.append(&entry("! git status", "/repo", 1_792_000_000_001)).unwrap();
    let lines = [
        r#"{"display":"/compact","pastedContents":{},"timestamp":1792000000000,"project":"/repo","sessionId":"sid"}"#,
        r#"{"display":"! git status","pastedContents":{},"timestamp":1792000000001,"project":"/repo"}"#,
        "",
    ];
    assert_eq!(home.read(FILE), lines.join("\n"));
}

#[test]
fn 그_폴더의_글만_오래된_것부터_깨진_줄은_건너뛰고_바로_앞과_같은_글은_하나로_친다() {
    let (home, history) = fixture();
    history.append(&entry("첫 글", "/repo", 1)).unwrap();
    OpenOptions::new().append(true).open(home.join(FILE)).unwrap().write_all("{\"display\":\"끊긴 줄\n".as_bytes()).unwrap();
    history.append(&entry("다른 폴더", "/other", 2)).unwrap();
    history.append(&entry("둘째 글", "/repo", 3)).unwrap();
    history.append(&entry("둘째 글", "/repo", 4)).unwrap();
    history.append(&entry("   ", "/repo", 5)).unwrap();
    assert_eq!(history.recent("/repo"), [recalled("첫 글"), recalled("둘째 글")]);
    assert_eq!(history.recent_up_to("/repo", 1), [recalled("둘째 글")]);
    assert_eq!(PromptHistory::new(&home.at("없는 파일")).recent("/repo"), []);
}

#[test]
fn 큰_파일은_끝만_읽고_잘린_첫_줄은_버린다() {
    let (home, history) = fixture();
    history.append(&entry("앞", "/repo", 0)).unwrap();
    let filler = format!("{{\"display\":\"{}\",\"pastedContents\":{{}},\"timestamp\":1,\"project\":\"/elsewhere\"}}\n", "x".repeat(1_000));
    home.write(FILE, &(home.read(FILE) + &filler.repeat(2_200)));
    history.append(&entry("끝", "/repo", 2)).unwrap();
    assert_eq!(history.recent("/repo"), [recalled("끝")]);
}

#[test]
fn 접은_붙여넣기_짧은_본문은_줄에_긴_본문은_paste_cache_해시로_남기고_다시_부를_때_되살린다() {
    let (home, history) = fixture();
    let long = "줄\n".repeat(600);
    let display = "이것 좀 [Pasted text #1 +2 lines] 그리고 [Pasted text #3 +600 lines]";
    let pastes = IndexMap::from([(1, "a\nb\nc".to_owned()), (2, "표시 글에 없는 붙여넣기".to_owned()), (3, long.clone())]);
    history.append(&PromptHistoryEntry { pastes: Some(pastes), ..entry(display, "/repo", 1) }).unwrap();
    let line: Value = serde_json::from_str(home.read(FILE).trim()).unwrap();
    let contents = &line["pastedContents"];
    assert_eq!(contents["1"], json!({ "id": 1, "type": "text", "content": "a\nb\nc" }));
    assert_eq!(contents.get("2"), None);
    let hash = contents["3"]["contentHash"].as_str().unwrap();
    assert!(hash.len() == 16 && hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')), "{hash}");
    assert_eq!(home.read(&format!(".claude/paste-cache/{hash}.txt")), long);
    let kept = IndexMap::from([(1, "a\nb\nc".to_owned()), (3, long)]);
    assert_eq!(history.recent("/repo"), [RecalledPrompt { display: display.to_owned(), pastes: Some(kept) }]);
    history.append(&entry("다른 폴더 글", "/other", 2)).unwrap();
    assert_eq!(history.everywhere().iter().map(|entry| entry.display.as_str()).collect::<Vec<_>>(), [display, "다른 폴더 글"]);
}
