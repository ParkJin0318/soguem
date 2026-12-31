mod support;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, call_http_tool, until};
use agent_drivers::{AgentSessionSpec, McpHttpEndpoints};
use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use serde_json::{Value, json};
use shared_protocol::{
    IntegrationSettings, ONBOARDING_CATALOG_ID, OnboardingChatActionArgs, OnboardingChatStatus, SettingsCheckItem, SettingsSuggestArgs, SettingsSuggestValue,
};
use soguem_server::onboarding::chat::{OnboardingChat, OnboardingChatInit, OnboardingLaunch, OnboardingLaunchOutcome};
use soguem_server::onboarding::draft::{DraftSuggestions, OnboardingDraft};
use soguem_server::onboarding::prompts::onboarding_prompt_assets;
use soguem_server::onboarding::scan::{OnboardingScan, ScannedPart};
use support::run;

const CLAUDE: &str = "/Users/dev/.local/bin/claude";
const REPO: &str = "/Users/dev/code/soguem";

struct NoSuggestions;

impl DraftSuggestions for NoSuggestions {
    fn suggest(&self, _args: SettingsSuggestArgs) -> LocalFuture<Result<SettingsSuggestValue>> {
        ready(Ok(SettingsSuggestValue::default()))
    }
}

fn part(label: &str, ok: bool, detail: &str) -> ScannedPart {
    ScannedPart { label: label.into(), ok, detail: detail.into() }
}

fn scan() -> OnboardingScan {
    OnboardingScan {
        claude: Some(CLAUDE.into()),
        agy: None,
        soguem_repo: REPO.into(),
        machine: vec![
            part("claude 실행 파일", true, CLAUDE),
            part("baguette", true, "/opt/homebrew/bin/baguette"),
            part("전사 환경", false, "없습니다. 없으면 녹음만 남습니다."),
        ],
    }
}

fn render() -> Value {
    json!({ "messages": [
        { "createSurface": { "surfaceId": "modules", "catalogId": ONBOARDING_CATALOG_ID } },
        { "updateDataModel": { "surfaceId": "modules", "path": "/modules", "value": ["sessions", "calendar", "meetings"] } },
        { "updateComponents": { "surfaceId": "modules", "components": [
            { "id": "root", "component": "Column", "children": ["picker", "ics", "next"] },
            { "id": "picker", "component": "ModulePicker", "value": { "path": "/modules" },
              "reasons": { "calendar": "일정 알림을 받습니다", "meetings": "녹음 도구가 있습니다" } },
            { "id": "ics", "component": "SecretField", "field": "calendarICSURL", "value": { "path": "/ics" } },
            { "id": "next", "component": "Button", "label": "이대로 갑니다", "variant": "primary",
              "action": { "event": { "name": "modules_done", "context": { "modules": { "path": "/modules" }, "ics": { "path": "/ics" } } } } },
        ] } },
    ] })
}

struct Parts {
    append: Option<String>,
    turn: String,
}

type Sessions = Rc<RefCell<Vec<(AgentSessionSpec, Rc<FakeAgent>)>>>;

async fn parts(press: bool) -> Parts {
    McpHttpEndpoints::shared().configure(|| Some("http://golden.invalid".to_owned()));
    let sessions: Sessions = Rc::default();
    let settings = IntegrationSettings { soguem_repo_path: REPO.into(), claude_executable: CLAUDE.into(), ..Default::default() };
    let draft = OnboardingDraft::new(settings, Rc::new(NoSuggestions), |_| {}, Some(Rc::new(|_| true)));
    let opened = sessions.clone();
    let chat = OnboardingChat::new(OnboardingChatInit {
        draft,
        connection: Some(Rc::new(move |spec| {
            let agent = FakeAgent::new(FakeAgentInit::default());
            opened.borrow_mut().push((spec.clone(), agent.clone()));
            if press {
                let server = spec.mcp_servers.iter().find(|server| server.name == "onboarding").cloned();
                agent.set_script(move |_, input| {
                    let server = server.clone();
                    async move {
                        if !input.text.contains("이대로 갑니다") {
                            call_http_tool(server.as_ref(), "render", render(), None).await?;
                        }
                        Ok(None)
                    }
                });
            }
            agent
        })),
        scan: Rc::new(|| ready(Ok(scan()))),
        readiness: Rc::new(|| {
            vec![SettingsCheckItem {
                modules: vec!["meetings".into()],
                label: "전사 환경".into(),
                ok: false,
                detail: "없습니다. 없으면 녹음만 남습니다.".into(),
                ..Default::default()
            }]
        }),
        launch: Rc::new(|_| ready(Ok(OnboardingLaunchOutcome::Launch(OnboardingLaunch { executable: CLAUDE.into(), environment: Default::default() })))),
        publish: Rc::new(|_| {}),
        emit: Rc::new(|_| {}),
        agent: None,
        observe: None,
        model: None,
        now: Some(Rc::new(|| 1_794_279_600_000)),
    });
    chat.check_availability().await.unwrap();
    chat.start().wait().await.unwrap();
    let (spec, agent) = sessions.borrow().last().unwrap().clone();
    until(|| !agent.prompts.borrow().is_empty()).await.unwrap();
    if !press {
        chat.shutdown();
        return Parts { append: spec.system_prompt_append, turn: agent.prompts.borrow()[0].text.clone() };
    }
    until(|| chat.value().status == OnboardingChatStatus::Waiting).await.unwrap();
    let ics = "https://calendar.google.com/calendar/ical/dev/private-0123456789/basic.ics";
    chat.action(&OnboardingChatActionArgs {
        surface_id: "modules".into(),
        component_id: "next".into(),
        data_model: json!({ "modules": ["sessions", "calendar"], "ics": ics }),
    })
    .unwrap();
    until(|| agent.prompts.borrow().len() > 1).await.unwrap();
    chat.shutdown();
    let turn = agent.prompts.borrow().last().unwrap().text.clone();
    Parts { append: None, turn }
}

fn crate_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[track_caller]
fn golden(name: &str, actual: &str) {
    let path = crate_folder().join(format!("tests/golden/prompts/{name}.txt"));
    if std::env::var("UPDATE_GOLDEN").is_ok_and(|value| value == "1") {
        std::fs::write(&path, actual).unwrap();
    }
    assert_eq!(actual, std::fs::read_to_string(&path).unwrap(), "{name}");
}

fn rendered(parts: Parts) -> String {
    let append = parts.append.map(|append| format!("===== append =====\n{append}\n"));
    let turn = format!("===== turn =====\n{}\n", parts.turn);
    append.into_iter().chain([turn]).collect::<Vec<_>>().join("\n")
}

#[test]
fn 온보딩_대화의_첫_프롬프트가_골든과_같다() {
    golden("onboarding.chat", &run(async { rendered(parts(false).await) }));
}

#[test]
fn 온보딩_단추_턴의_프롬프트가_골든과_같다() {
    golden("onboarding.action", &run(async { rendered(parts(true).await) }));
}

#[test]
fn 온보딩_프롬프트_자산은_모두_읽히고_실린다() {
    let mut files: Vec<String> = std::fs::read_dir(crate_folder().join("prompts"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    files.sort();
    let mut embedded: Vec<String> = onboarding_prompt_assets().iter().map(|asset| format!("{}.md", asset.name)).collect();
    embedded.sort();
    assert!(!files.is_empty());
    assert_eq!(embedded, files);
}
