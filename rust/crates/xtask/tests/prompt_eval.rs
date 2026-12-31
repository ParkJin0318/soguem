use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, TEST_MCP_BASE, call_http_tool};
use agent_drivers::{AgentConnection, AgentSessionSpec, McpHttpEndpoints};
use jskit::rt::{run, sleep};
use jskit::{Result, Value, value};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_content::genui::a2ui::A2UISurface;
use shared_protocol::ONBOARDING_CATALOG_ID;
use shared_session::AgentKind;
use soguem_server::onboarding::chat::ONBOARDING_MCP_SERVER;
use xtask::prompt_eval::onboarding::{OnboardingRun, answer, flow, persona, present, pressable};
use xtask::prompt_eval::report::ONBOARDING_SCENARIOS;
use xtask::prompt_eval::summary::{prompt, sections, summary_metrics, transcript};

const SUMMARY: &str = "머리말은 절이 아니다\n## 핵심 요약\n- 목요일 제출 [00:14]\n- 0.3퍼센트 기준, 목표 1.7초 [09:99]\n\n## 결정\n\n## 후속 조치\n- 리버스 프록시 확인 [04:26] [04:26]\n";

#[test]
fn 요약을_절로_나누고_머리말은_버린다() {
    let parts = sections(SUMMARY);
    assert_eq!(parts.iter().map(|part| part.title.as_str()).collect::<Vec<_>>(), ["핵심 요약", "결정", "후속 조치"]);
    assert_eq!(parts[1].body, "\n");
    assert!(sections("절이 없다\n### 작은 제목").is_empty());
}

#[test]
fn 요약의_지표는_지어낸_시각과_빈_절을_센다() {
    let metrics = summary_metrics(SUMMARY);
    let expected = [
        ("chars", value!(jskit::text::len(SUMMARY))),
        ("sections", value!("핵심 요약 > 결정 > 후속 조치")),
        ("hasCore", value!(true)),
        ("hasFollowUps", value!(true)),
        ("emptySections", value!(1)),
        ("citedTimes", value!(4)),
        ("inventedTimes", value!(1)),
        ("keptFigures", value!(2)),
        ("usedDictionary", value!(true)),
    ];
    assert_eq!(metrics.into_iter().collect::<Vec<_>>(), expected.map(|(name, metric)| (name.to_owned(), metric)));
    let misheard = summary_metrics("리버스 프로 시청 설정");
    assert_eq!((&misheard["usedDictionary"], &misheard["hasCore"], &misheard["citedTimes"]), (&value!(false), &value!(false), &value!(0)));
}

#[test]
fn 요약_프롬프트는_전사와_빈_구간과_화자_이름을_싣는다() {
    let prompt = prompt();
    for part in [transcript().as_str(), "주간 제품 싱크", "베이스라인 프로파일", "영희", "철수"] {
        assert!(prompt.contains(part), "{part}");
    }
}

fn surface(components: Value, data_model: Value) -> A2UISurface {
    let named = components.as_array().unwrap().iter().map(|component| (component["id"].as_str().unwrap().to_owned(), component.clone())).collect();
    serde_json::from_value(value!({ "surfaceId": "s", "catalogId": ONBOARDING_CATALOG_ID, "components": Value::Object(named), "dataModel": data_model }))
        .unwrap()
}

fn picker(selection: &str, options: Value) -> A2UISurface {
    surface(value!([{ "id": "p", "component": "ChoicePicker", "selection": selection, "value": { "path": "/work" }, "options": options }]), value!({}))
}

#[test]
fn 페르소나는_자기_일을_고르고_없으면_첫_칸을_고른다() {
    let pm = persona("onboard-pm").unwrap();
    let options = value!([{ "value": "code", "label": "코드" }, { "value": "meet", "label": "회의" }, { "value": "docs", "label": "문서" }]);
    assert_eq!(answer(&picker("multiple", options.clone()), &pm), value!({ "work": ["meet", "docs"] }));
    assert_eq!(answer(&picker("single", options), &pm), value!({ "work": "meet" }));
    let others = value!([{ "value": "code", "label": "코드" }, { "value": "play" }]);
    assert_eq!(answer(&picker("multiple", others.clone()), &pm), value!({ "work": ["code"] }));
    assert_eq!(answer(&picker("single", others), &pm), value!({ "work": "code" }));
    assert_eq!(answer(&picker("multiple", value!([])), &pm), value!({ "work": [""] }));
    assert_eq!(answer(&picker("single", value!([])), &pm), value!({ "work": "" }));
    let fields = surface(
        value!([
            { "id": "a", "component": "PathField", "field": "vaultPath", "value": { "path": "/vault" } },
            { "id": "b", "component": "PathField", "field": "soguemRepoPath", "value": { "path": "/repo" } },
        ]),
        value!({ "repo": "/r" }),
    );
    assert_eq!(answer(&fields, &pm), value!({ "repo": "/r", "vault": "/Users/pm/Documents/notes" }));
}

#[test]
fn 페르소나는_다섯이고_없는_폴더를_안다() {
    assert!(ONBOARDING_SCENARIOS.iter().all(|name| persona(name).is_some()));
    assert_eq!(ONBOARDING_SCENARIOS.len(), 5);
    assert!(persona("onboard-nobody").is_none());
    let pm = persona("onboard-pm").unwrap();
    assert!(!present(&pm, "/Users/pm/notes"));
    assert!(present(&pm, "/Users/pm"));
}

#[test]
fn 단추는_으뜸을_먼저_누르고_흐름은_글과_칸을_적는다() {
    let buttons = value!([{ "id": "back", "component": "Button" }, { "id": "next", "component": "Button", "variant": "primary" }]);
    assert_eq!(pressable(&surface(buttons, value!({}))), Some("next"));
    assert_eq!(pressable(&surface(value!([{ "id": "only", "component": "Button" }]), value!({}))), Some("only"));
    let words = surface(value!([{ "id": "root", "component": "Column" }, { "id": "t", "component": "Text" }]), value!({}));
    assert_eq!((pressable(&words), flow(&words).as_str()), (None, "글"));
    let fields = value!([
        { "id": "f", "component": "PathField", "field": "vaultPath" },
        { "id": "m", "component": "ModulePicker" },
        { "id": "n", "component": "ModulePicker" },
        { "id": "k", "component": "SecretField", "field": "calendarICSURL" },
    ]);
    assert_eq!(flow(&surface(fields, value!({}))), "ModulePicker+PathField:vaultPath+SecretField:calendarICSURL");
}

fn screen(id: &str, data: Value, components: Value) -> Value {
    value!([
        { "createSurface": { "surfaceId": id, "catalogId": ONBOARDING_CATALOG_ID } },
        { "updateDataModel": { "surfaceId": id, "path": "/", "value": data } },
        { "updateComponents": { "surfaceId": id, "components": components } },
    ])
}

fn next(context: Value) -> Value {
    value!({ "id": "next", "component": "Button", "label": "다음", "action": { "event": { "name": "answer", "context": context } } })
}

fn work_screen() -> Value {
    let options = value!([{ "value": "code", "label": "코드 작업" }, { "value": "meet", "label": "회의 기록" }]);
    screen(
        "work",
        value!({}),
        value!([
            { "id": "root", "component": "Column", "children": ["pick", "next"] },
            { "id": "pick", "component": "ChoicePicker", "selection": "multiple", "value": { "path": "/work" }, "options": options },
            next(value!({ "work": { "path": "/work" } })),
        ]),
    )
}

fn module_screen() -> Value {
    screen(
        "modules",
        value!({ "modules": ["meetings", "wiki", "calendar"] }),
        value!([
            { "id": "root", "component": "Column", "children": ["picker", "vault", "next"] },
            { "id": "picker", "component": "ModulePicker", "value": { "path": "/modules" } },
            { "id": "vault", "component": "PathField", "field": "vaultPath", "value": { "path": "/vault" } },
            next(value!({ "modules": { "path": "/modules" }, "vault": { "path": "/vault" } })),
        ]),
    )
}

async fn render(agent: &Rc<FakeAgent>, session_id: &str, messages: Value) -> Result<()> {
    let id = format!("r{}", agent.prompts.borrow().len());
    let server = agent.spec().unwrap().mcp_servers.iter().find(|server| server.name == ONBOARDING_MCP_SERVER).cloned();
    let answer = call_http_tool(server.as_ref(), "render", value!({ "messages": messages }), None).await?;
    let status = if answer.is_error { "failed" } else { "completed" };
    let content = value!([{ "type": "content", "content": { "type": "text", "text": answer.text } }]);
    agent.update(session_id, value!({ "sessionUpdate": "tool_call", "toolCallId": id, "name": "mcp__onboarding__render", "status": "pending" }));
    agent.update(session_id, value!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": status, "content": content }));
    Ok(())
}

fn connect(spec: &AgentSessionSpec) -> Rc<dyn AgentConnection> {
    let agent = FakeAgent::new(FakeAgentInit { spec: Some(spec.clone()), ..Default::default() });
    agent.set_script(|agent, input| async move {
        let (turn, session_id) = (agent.prompts.borrow().len(), input.session_id);
        match turn {
            1 => {
                render(&agent, &session_id, screen("broken", value!({}), value!([{ "id": "root", "component": "Marquee" }]))).await?;
                render(&agent, &session_id, work_screen()).await?;
            }
            2 => render(&agent, &session_id, module_screen()).await?,
            3 => agent.say(&session_id, "거의 다 됐습니다."),
            _ => {
                assert!(input.text.contains("화면으로 보여 주십시오."), "{}", input.text);
                render(&agent, &session_id, screen("start", value!({}), value!([{ "id": "root", "component": "StartCard" }]))).await?;
            }
        }
        let cost = value!({ "amount": 0.0123 * turn as f64, "currency": "USD" });
        agent.emit(serde_json::from_value(value!({ "kind": "usage", "used": 10, "size": 100, "cost": cost }))?);
        sleep(25).await;
        Ok(None)
    });
    agent
}

#[test]
fn 온보딩_평가는_화면을_따라_시작_카드까지_가고_지표를_낸다() {
    load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
    load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
    set_locale(Locale::Ko);
    run(async {
        McpHttpEndpoints::shared().configure(|| Some(TEST_MCP_BASE.to_owned()));
        let check = OnboardingRun {
            persona: persona("onboard-pm").unwrap(),
            model: None,
            agent: AgentKind::Claude,
            executable: "/nonexistent/claude".to_owned(),
            shim: "/nonexistent/soguem".to_owned(),
            connection: Some(Rc::new(connect)),
        };
        let metrics = check.measure().await.unwrap();
        for (name, expected) in [
            ("persona", value!("회의·문서 위주")),
            ("endedAs", value!("waiting")),
            ("flow", value!("ChoicePicker > ModulePicker+PathField:vaultPath > StartCard")),
            ("surfaces", value!(3)),
            ("renderRejections", value!(1)),
            ("firstAskedWork", value!(true)),
            ("reachedStart", value!(true)),
            ("modules", value!("meetings wiki calendar")),
            ("values", value!("vault=/Users/pm/Documents/notes ics=- theme=system")),
            ("modulesRecall", value!(1.0)),
            ("extraModules", value!(1)),
            ("askedFilled", value!(0)),
            ("textOnlyTurns", value!(1)),
            ("firstSurfaceSeconds", value!(0.0)),
            ("turns", value!(4)),
            ("costUSD", value!(0.049)),
        ] {
            assert_eq!(metrics[name], expected, "{name}: {metrics:?}");
        }
        assert!(metrics["rejected"].as_str().unwrap().contains("Marquee"), "{metrics:?}");
        assert!(metrics["gapsAtStart"].as_i64().unwrap() > 0, "{metrics:?}");
    });
}
