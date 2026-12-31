mod support;

use std::fs;
use std::os::unix::fs::symlink;

use agent_drivers::{GateCall, GateDecision, GateKind};
use jskit::{Value, value};
use server_knowledge::{KNOWLEDGE_SEARCH_TOOL, KnowledgeGateContext, KnowledgeVia, knowledge_denial, knowledge_gate};
use soguem_tools::{AppKnowledgeSearch, search_text};
use tempfile::TempDir;

struct Vault {
    _folders: [TempDir; 2],
    vault: String,
    wiki: String,
    alias: String,
}

fn vault() -> Vault {
    support::korean();
    let (first, vault) = support::temp();
    let (second, other) = support::temp();
    let wiki = format!("{vault}/wiki");
    fs::create_dir_all(format!("{wiki}/concepts")).unwrap();
    let alias = format!("{other}/wiki-link");
    symlink(&vault, &alias).unwrap();
    Vault { _folders: [first, second], vault, wiki, alias }
}

impl Vault {
    fn context(&self) -> KnowledgeGateContext {
        KnowledgeGateContext { roots: vec![self.wiki.clone()], has_wiki: true, ..KnowledgeGateContext::default() }
    }
}

fn denial(tool: &str, input: Value, cwd: &str, searched: bool, context: &KnowledgeGateContext) -> Option<String> {
    knowledge_denial(tool, input.as_object().unwrap(), Some(cwd), searched, context)
}

fn shell(command: &str, cwd: &str, searched: bool, context: &KnowledgeGateContext) -> Option<String> {
    denial("Bash", value!({ "command": command }), cwd, searched, context)
}

fn app() -> KnowledgeGateContext {
    KnowledgeGateContext { has_meeting: Some(true), ..KnowledgeGateContext::default() }
}

#[test]
fn 위키_경로를_가리키는_grep_glob_은_검색_전이면_거절하고_대신_할_일을_알린다() {
    let made = vault();
    let context = made.context();
    let reason = denial("Grep", value!({ "pattern": "회의", "path": format!("{}/concepts", made.wiki) }), &made.vault, false, &context);
    assert!(reason.unwrap().contains(KNOWLEDGE_SEARCH_TOOL));
    assert!(denial("Glob", value!({ "pattern": "**/*.html", "path": "wiki" }), &made.vault, false, &context).is_some());
}

#[test]
fn 셸의_grep_rg_find_도_위키_경로_절대_상대_별칭_면_거절한다() {
    let made = vault();
    let context = made.context();
    assert!(shell(&format!("rg -n \"회의\" {}", made.wiki), "/", false, &context).is_some());
    assert!(shell("grep -rn 결정 wiki/", &made.vault, false, &context).is_some());
    assert!(shell(&format!("find {}/wiki -name '*.html'", made.alias), "/", false, &context).is_some());
}

#[test]
fn 코드_다른_폴더_grep_위키를_읽기만_하는_명령_검색_뒤의_확인은_지나간다() {
    let made = vault();
    let (context, vault, wiki) = (made.context(), &made.vault, &made.wiki);
    assert_eq!(denial("Grep", value!({ "pattern": "x", "path": format!("{vault}/engine") }), vault, false, &context), None);
    assert_eq!(denial("Grep", value!({ "pattern": "x" }), vault, false, &context), None);
    assert_eq!(shell(&format!("cat {wiki}/concepts/a.html"), "/", false, &context), None);
    assert_eq!(shell("grep -rn x src/", vault, false, &context), None);
    assert_eq!(denial("Read", value!({ "file_path": format!("{wiki}/a.html") }), "/", false, &context), None);
    assert_eq!(denial("Grep", value!({ "pattern": "회의", "path": wiki }), vault, true, &context), None);
}

#[test]
fn 없는_경로는_있는_데까지만_풀고_끝없이_긴_경로에도_서버가_넘어지지_않는다() {
    let made = vault();
    let context = made.context();
    let long = "/x".repeat(400_000);
    assert!(shell(&format!("grep -rn x {}/wiki/없는/쪽.html", made.alias), "/", false, &context).is_some());
    assert!(shell(&format!("grep -rn x {}/wiki{long}", made.alias), "/", false, &context).is_some());
    assert_eq!(shell(&format!("grep -rn x {long}"), "/", false, &context), None);
}

#[test]
fn 미팅_안을_주제_낱말로_거르면_검색_전에_거절하고_within_과_끝까지_읽는_길을_알린다() {
    support::korean();
    let spool = "/Users/x/.cache/soguem-cli/out";
    let meeting = shell("soguem meeting show A1B2C3D4 < /dev/null 2>&1 | grep -nE '결제|환불|쿠폰|로그인' | head -20", "/", false, &app()).unwrap();
    assert!(meeting.contains("within: meeting:A1B2C3D4"));
    assert!(meeting.contains("끝까지 Read"));
    let cli = KnowledgeGateContext { via: Some(KnowledgeVia::Cli), ..app() };
    let reason = shell("soguem meeting show 0F0E0D0C 2>&1 | grep -n 환불", "/", false, &cli).unwrap();
    assert!(reason.contains("`soguem knowledge search <주제> --within meeting:0F0E0D0C`"));
    let grep = value!({ "pattern": "배포 일정", "path": format!("{spool}/meeting-show-1.md") });
    assert!(denial("Grep", grep, "/", false, &app()).unwrap().contains("within: meeting:<id 앞 8자>"));
    let command = format!("grep -n '쿠폰' {spool}/meeting-show-2026-11-09T06-34-36.md | cut -c1-220");
    assert!(shell(&command, "/", false, &app()).unwrap().contains("within: meeting:"));
}

#[test]
fn 머리로_고르는_grep_빼기_세기_주소_뽑기_코드_grep_검색_뒤_미팅_소스가_없으면_지나간다() {
    support::korean();
    for command in [
        "soguem meeting show A1B2C3D4 2>&1 | grep -n '^#'",
        "soguem meeting show A1B2C3D4 2>&1 | grep -c 환불",
        "soguem meeting show A1B2C3D4 2>&1 | grep -v 환불",
        "soguem meeting show A1B2C3D4 2>&1 | grep -o 'https\\?://[^ ]*'",
        "grep -rn 배포 app/src",
    ] {
        assert_eq!((command, shell(command, "/", false, &app())), (command, None));
    }
    assert_eq!(shell("soguem meeting show A1B2C3D4 | grep 배포", "/", true, &app()), None);
    let off = KnowledgeGateContext { has_meeting: Some(false), ..app() };
    assert_eq!(shell("soguem meeting show A1B2C3D4 | grep 배포", "/", false, &off), None);
}

#[test]
fn 위키_소스가_없으면_아무것도_막지_않는다() {
    let made = vault();
    let off = KnowledgeGateContext { has_wiki: false, ..made.context() };
    assert_eq!(denial("Grep", value!({ "pattern": "x", "path": made.wiki.clone() }), &made.vault, false, &off), None);
}

fn call(tool: &str, input: Value, cwd: Option<&str>) -> GateCall {
    GateCall { tool_name: tool.to_owned(), input: input.as_object().unwrap().clone(), cwd: cwd.map(str::to_owned), mode: None }
}

fn denied(decision: Option<GateDecision>) -> String {
    let decision = decision.expect("the gate should decide");
    assert_eq!(decision.kind, GateKind::Deny);
    decision.reason
}

#[test]
fn 검색을_부르면_그_턴_동안_grep_이_지나가고_다음_턴에_다시_닫힌다() {
    let made = vault();
    let context = made.context();
    let gate = knowledge_gate(move || context.clone());
    let grep = call("Grep", value!({ "pattern": "회의", "path": made.wiki.clone() }), Some(&made.vault));
    denied(gate.decide(&grep).unwrap());
    assert_eq!(gate.decide(&call(KNOWLEDGE_SEARCH_TOOL, value!({ "query": "회의" }), None)).unwrap(), None);
    assert_eq!(gate.decide(&grep).unwrap(), None);
    gate.turn_started();
    assert!(denied(gate.decide(&grep).unwrap()).contains(KNOWLEDGE_SEARCH_TOOL));
    assert_eq!(gate.decide(&call("Bash", value!({ "command": "soguem knowledge search 회의 -n 5" }), None)).unwrap(), None);
    assert_eq!(gate.decide(&grep).unwrap(), None);
}

#[test]
fn 관문은_세션마다_따로_턴을_센다() {
    let made = vault();
    let (first, second) = (made.context(), made.context());
    let one = knowledge_gate(move || first.clone());
    let two = knowledge_gate(move || second.clone());
    let grep = call("Bash", value!({ "command": format!("rg 결정 {}", made.wiki) }), Some("/"));
    one.decide(&call(KNOWLEDGE_SEARCH_TOOL, value!({ "query": "결정" }), None)).unwrap();
    assert_eq!(one.decide(&grep).unwrap(), None);
    denied(two.decide(&grep).unwrap());
}

#[test]
fn 머리에_방식과_건수_줄마다_소스_절_id_읽을_곳_둘레_글() {
    support::korean();
    let found: AppKnowledgeSearch = serde_json::from_value(value!({
        "mode": "hybrid", "reranked": true,
        "hits": [{
            "rank": 1, "id": "wiki:wiki/a.html", "source": "wiki", "sourceLabel": "위키", "title": "에이", "heading": "에이 > 결정",
            "snippet": "짧은", "excerpt": "회의에서 정한 것", "text": "본문", "location": "/v/wiki/a.html",
        }],
    }))
    .unwrap();
    assert_eq!(
        search_text("회의", &found),
        "하이브리드 검색 · 재순위함 · 1건\n\n1. [위키] 에이 > 결정\n   id: wiki:wiki/a.html · 파일: /v/wiki/a.html\n   회의에서 정한 것"
    );
    let none: AppKnowledgeSearch = serde_json::from_value(value!({
        "mode": "lexical", "reranked": false, "hits": [], "note": "임베딩 모델이 없어 낱말로만 찾았습니다.",
    }))
    .unwrap();
    assert_eq!(search_text("x", &none), "「x」에 맞는 문서가 없습니다. 임베딩 모델이 없어 낱말로만 찾았습니다.");
}
