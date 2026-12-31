mod workspace;

use std::fs;
use std::path::{Path, PathBuf};

use agent_drivers::{ToolKind, prompt_asset};
use serde_json::json;
use shared_session::{
    AttachedFile, ConversationContent, ConversationItem, QUIT_CONTINUATION, ReviewComment, ReviewSide, SLEEP_CONTINUATION, SessionSender, ToolCall,
    ToolCallState, code_rewind_context, conversation_handoff, denial_feedback_prompt, new_conversation_item, new_tool_call, peer_message_prompt,
    review_message, side_question_prompt,
};
use std::rc::Rc;
use workspace::korean;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

fn walk(directory: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if matches!(name, "tests" | "dist") {
            continue;
        }
        if path.is_dir() { walk(&path, out) } else { out.push(path) }
    }
}

#[test]
fn 프롬프트_자산은_모두_읽히고_실린다() {
    let mut crates = Vec::new();
    walk(&Path::new(ROOT).join("rust/crates"), &mut crates);
    let prompts = |path: &PathBuf| matches!(path.parent().and_then(Path::file_name).and_then(|name| name.to_str()), Some("prompts" | "prompt"));
    let assets: Vec<&PathBuf> = crates.iter().filter(|path| path.extension().is_some_and(|extension| extension == "md") && prompts(path)).collect();
    assert!(assets.len() > 5, "{assets:?}");
    let sources: Vec<String> = crates
        .iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .map(|path| fs::read_to_string(path).unwrap())
        .filter(|text| text.contains("include_str!"))
        .collect();
    for path in assets {
        let name = path.file_stem().unwrap().to_str().unwrap();
        prompt_asset(name, &fs::read_to_string(path).unwrap()).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let directory = "/prompts/";
        let carried = sources.iter().any(|text| {
            text.contains(&format!("{directory}{name}.md\""))
                || (text.contains(&format!("{directory}\", $name, \".md\"")) && text.contains(&format!("(\"{name}\",")))
        });
        assert!(carried, "{} 를 싣는 크레이트가 없습니다", path.display());
    }
}

fn said(id: &str, text: &str) -> ConversationItem {
    new_conversation_item(id, ConversationContent::User { text: text.to_owned() })
}

fn answered(id: &str, text: &str) -> ConversationItem {
    new_conversation_item(id, ConversationContent::Assistant { text: text.to_owned(), is_streaming: false })
}

fn earlier() -> Vec<Rc<ConversationItem>> {
    let spec = AttachedFile { path: "/repo/docs/spec.md".to_owned(), directory: false };
    let read = ToolCall {
        kind: Some(ToolKind::Read),
        input: json!({ "file_path": "/repo/docs/spec.md" }),
        state: ToolCallState::Succeeded,
        ..new_tool_call("t1", "Read")
    };
    let items = [
        ConversationItem { files: Some(vec![spec]), ..said("u1", "로그인 기기 목록 화면을 만들어 줘") },
        new_conversation_item("t0", ConversationContent::Thinking { text: "스펙부터 읽는다".to_owned(), is_streaming: false }),
        new_conversation_item("t1", ConversationContent::Tool { call: Rc::new(read) }),
        ConversationItem { parent_tool_use_id: Some("t9".to_owned()), ..answered("s1", "하위 에이전트의 답") },
        answered("a1", "스펙을 읽었습니다. 목록 화면부터 만들겠습니다."),
        said("u2", "기기 이름은 두 줄까지 보여 줘"),
        answered("a2", "두 줄로 바꿨습니다."),
    ];
    items.into_iter().map(Rc::new).collect()
}

fn review(path: &str, line: Option<i64>, side: Option<ReviewSide>, line_text: &str, text: &str) -> ReviewComment {
    ReviewComment { id: String::new(), path: path.to_owned(), line, side, line_text: line_text.to_owned(), text: text.to_owned() }
}

#[track_caller]
fn golden(name: &str, turn: &str) {
    let path = Path::new(ROOT).join("rust/crates/soguem-server/tests/golden/prompts").join(format!("{name}.txt"));
    let actual = format!("===== turn =====\n{turn}\n");
    if std::env::var("UPDATE_GOLDEN").is_ok_and(|value| value == "1") {
        fs::write(&path, &actual).unwrap();
    }
    assert_eq!(actual, fs::read_to_string(&path).unwrap(), "{name}");
}

#[test]
fn app_quit_continuation() {
    golden("app.quit-continuation", QUIT_CONTINUATION.prompt);
}

#[test]
fn app_sleep_continuation() {
    golden("app.sleep-continuation", SLEEP_CONTINUATION.prompt);
}

#[test]
fn app_review_comments() {
    korean();
    let comments = [
        review(
            "app/src/main/java/DeviceListViewModel.kt",
            Some(42),
            None,
            "    val devices = repo.devices()",
            "정렬을 여기서 하지 말고\n저장소에서 해 주세요.",
        ),
        review("README.md", None, None, "", "설명 한 줄 추가"),
        review("app/src/main/java/DeviceRepository.kt", Some(18), Some(ReviewSide::Old), "    cache.clear()", "캐시를 비우는 줄은 남겨 주세요."),
    ];
    golden("app.review-comments", &review_message(&comments));
}

#[test]
fn app_handoff() {
    korean();
    golden("app.handoff", &conversation_handoff(&earlier(), None).unwrap().prompt);
}

#[test]
fn app_side_question() {
    korean();
    golden("app.side-question", &side_question_prompt(&earlier(), "기기 이름은 몇 줄까지 보이지?"));
}

#[test]
fn app_code_rewind() {
    korean();
    golden("app.code-rewind", &code_rewind_context(3));
}

#[test]
fn app_deny_feedback() {
    korean();
    golden("app.deny-feedback", &denial_feedback_prompt("테스트는 돌리지 말고 빌드만 확인해 주세요."));
}

#[test]
fn app_peer_message() {
    korean();
    let from = SessionSender { id: "session-2".to_owned(), title: "로그인 기기 목록 구현".to_owned() };
    golden("app.peer-message", &peer_message_prompt(&from, "PR-1 머지됐어요. PR-2 시작해도 됩니다."));
}
