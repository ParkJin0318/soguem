mod live;
mod workspace;

use std::rc::Rc;

use agent_drivers::testing::{
    FakeCall, FakeSummary, FakeToolStep, checkpoint, planner, ran_command, tool_step, user_input, write_agy_conversation, write_agy_subagent,
    write_agy_summaries,
};
use agent_drivers::{AgentKind, AgentSessionSpec, AgyAgentOptions, agy_agent};
use live::{kind, resume};
use serde_json::{Value, json};
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_session::{ConversationContent, ConversationItem};
use workspace::{Folder, run};

fn conversation(home: &Folder) {
    let root = home.at(".gemini/antigravity-cli");
    let call = |id: &str, name: &str, args: Value| FakeCall::new(id, name, args);
    let gave = |result: &str| FakeToolStep { result: Some(result.into()), ..Default::default() };
    let ran = |result: &str, code: u64| FakeToolStep { payload: Some(ran_command(code)), ..gave(result) };
    let child = FakeSummary { parent: Some("main-1".into()), ..FakeSummary::new("child-1", "", "/repo") };
    write_agy_summaries(&root, &[FakeSummary::new("main-1", "정렬 고치기", "/repo"), child]);
    let main = [
        user_input("정렬을 고쳐 줘"),
        planner(Some("먼저 읽는다"), Some("읽어 보겠습니다")),
        tool_step(&call("c1", "read_file", json!({ "Path": "/repo/src/sort.ts" })), gave("본문")),
        tool_step(&call("c2", "run_command", json!({ "CommandLine": "bun test", "toolSummary": "테스트" })), ran("3 pass", 0)),
        tool_step(&call("c3", "mcp_turn_update_plan", json!({ "items": [] })), gave("ok")),
        checkpoint(),
        tool_step(&call("c4", "invoke_subagent", json!({ "Role": "Explorer", "TypeName": "research", "Prompt": "찾아라" })), gave("ok")),
        planner(None, Some("고쳤습니다")),
    ];
    write_agy_conversation(&root, "main-1", &main);
    let nested = [
        user_input("찾아라"),
        planner(Some("찾는 중"), Some("찾았습니다")),
        tool_step(&call("k1", "run_command", json!({ "CommandLine": "rg sort" })), ran("x", 1)),
    ];
    write_agy_conversation(&root, "child-1", &nested);
    write_agy_subagent(&root, "main-1", "child-1", 6);
}

fn line(item: &ConversationItem) -> String {
    match &item.content {
        ConversationContent::Tool { call } => format!("tool:{}:{}", call.name, call.state),
        ConversationContent::User { text } | ConversationContent::Assistant { text, .. } | ConversationContent::Thinking { text, .. } => {
            format!("{}:{text}", kind(item))
        }
        _ => format!("{}:", kind(item)),
    }
}

#[test]
fn 읽은_것을_세션에_넣으면_프로세스를_띄우지_않고_대화가_선다() {
    run(async {
        let home = Folder::new();
        conversation(&home);
        let definition = agy_agent(AgyAgentOptions { workspace: home.at("workspace"), ..Default::default() });
        let mut spec = AgentSessionSpec::new(AgentKind::Agy, "/repo", "/nonexistent/agy");
        spec.env.insert("HOME".into(), home.path().into());
        spec.bare = true;
        let mut start = AgentSessionStart::new(definition.clone(), spec);
        start.open = Some(resume("main-1"));
        let controller = LiveSessionController::new(LiveSessionControllerInit::new("read-only", start));
        controller.replay_recorded(&definition.sessions(home.path()).read("main-1", "/repo").unwrap().unwrap());
        let model = controller.snapshot();
        assert_eq!(model.status.exit_code, None);
        let own = |item: &&Rc<ConversationItem>| item.parent_tool_use_id.is_none() && kind(item) != "notice";
        let main: Vec<String> = model.items.iter().filter(own).map(|item| line(item)).collect();
        let expected = [
            "user:정렬을 고쳐 줘",
            "thinking:먼저 읽는다",
            "assistant:읽어 보겠습니다",
            "tool:read_file:succeeded",
            "tool:run_command:succeeded",
            "tool:mcp__turn__update_plan:succeeded",
            "tool:invoke_subagent:succeeded",
            "assistant:\n\n고쳤습니다",
        ];
        assert_eq!(main, expected);
        let nested: Vec<_> = model.items.iter().filter(|item| item.parent_tool_use_id.as_deref() == Some("c4")).map(|item| kind(item)).collect();
        assert_eq!(nested, ["thinking", "assistant", "tool"]);
        assert!(!model.items.iter().any(|item| matches!(
            item.content,
            ConversationContent::Assistant { is_streaming: true, .. } | ConversationContent::Thinking { is_streaming: true, .. }
        )));
    });
}
