#[path = "support/place.rs"]
mod place;
mod support;

use std::rc::Rc;

use agent_drivers::AgentKind;
use jskit::{json, rt, value};
use place::{Place, exists, read, write, write_executable};
use server_data::sys::join;
use server_data::{EntityKind, LocalStore, server_cli_path};
use server_engine::server_agents;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::{INTEGRATION_SETTINGS_ID, IntegrationSettings};
use soguem_server::terminal_mcp::{
    TERMINAL_MCP_MARK, TerminalMcpInput, TerminalMcpOptions, TerminalMcpOutcome, TerminalMcpResult, ensure_terminal_mcp, install, terminal_mcp_mark,
};
use support::{Answering, exited, run};

fn added() -> Rc<Answering> {
    Answering::new(exited(0, "Added stdio MCP server knowledge to user config\n", ""))
}

struct At {
    data: String,
    home: String,
    _place: Place,
}

fn place(cli: bool, config: Option<&str>) -> At {
    let at = Place::new("terminal-mcp-");
    let (data, home) = (at.at("data"), at.at("home"));
    std::fs::create_dir_all(&data).unwrap();
    if cli {
        write_executable(&server_cli_path(Some(&data)), "#!/bin/sh\n");
    }
    if let Some(config) = config {
        write(&join(&[&home, ".claude.json"]), config);
    }
    At { data, home, _place: at }
}

impl At {
    fn mark(&self, name: &str) -> String {
        join(&[&self.data, name])
    }

    async fn ensure(&self, runner: &Answering, executable: Option<&str>, agent: AgentKind) -> TerminalMcpResult {
        let agents = server_agents(Some(&join(&[&self.data, "agy-workspace"])));
        let definition = agents.get(agent).unwrap();
        let input = TerminalMcpInput {
            data_directory: &self.data,
            home: &self.home,
            agent,
            terminal: definition.terminal().unwrap(),
            executable,
            runner,
            now: jskit::time::parse("2026-11-24T01:02:03Z").unwrap(),
        };
        ensure_terminal_mcp(input).await.unwrap()
    }

    async fn claude(&self, runner: &Answering) -> TerminalMcpResult {
        self.ensure(runner, Some("/bin/claude"), AgentKind::Claude).await
    }

    async fn agy(&self, runner: &Answering) -> TerminalMcpResult {
        self.ensure(runner, Some("/bin/agy"), AgentKind::Agy).await
    }
}

fn only(outcome: TerminalMcpOutcome) -> TerminalMcpResult {
    TerminalMcpResult { outcome, detail: None }
}

mod 지식_검색_mcp_등록 {
    use super::*;

    #[test]
    fn 없으면_서버가_깐_cli_로_사용자_범위에_등록하고_표식을_남긴다_그_뒤로는_claude_를_부르지_않는다() {
        run(async {
            let at = place(true, Some(r#"{"mcpServers":{"other":{"command":"x"}}}"#));
            let cli = server_cli_path(Some(&at.data));
            let claude = added();
            assert_eq!(at.claude(&claude).await, only(TerminalMcpOutcome::Registered));
            assert_eq!(*claude.calls.borrow(), [["/bin/claude", "mcp", "add", "--scope", "user", "knowledge", "--", &cli, "knowledge", "mcp"]]);
            assert_eq!(
                json::parse(&read(&at.mark(TERMINAL_MCP_MARK))).unwrap(),
                value!({ "registered": "2026-11-24T01:02:03.000Z", "command": [cli, "knowledge", "mcp"] })
            );
            assert_eq!(at.claude(&claude).await, only(TerminalMcpOutcome::Done));
            assert_eq!(claude.calls.borrow().len(), 1);
        });
    }

    #[test]
    fn 설정_파일이_없어도_claude_를_처음_쓴다_등록한다() {
        run(async {
            let at = place(true, None);
            let claude = added();
            assert_eq!(at.claude(&claude).await.outcome, TerminalMcpOutcome::Registered);
            assert_eq!(claude.calls.borrow().len(), 1);
        });
    }

    #[test]
    fn 같은_이름이_이미_있으면_무엇을_가리키든_건드리지_않고_표식만_남긴다() {
        run(async {
            let at = place(true, Some(r#"{"mcpServers":{"knowledge":{"command":"/Users/me/.local/bin/soguem","args":["knowledge","mcp"]}}}"#));
            let claude = added();
            assert_eq!(at.claude(&claude).await, only(TerminalMcpOutcome::Present));
            assert!(claude.calls.borrow().is_empty());
            assert_eq!(json::parse(&read(&at.mark(TERMINAL_MCP_MARK))).unwrap(), value!({ "found": "2026-11-24T01:02:03.000Z" }));
        });
    }

    #[test]
    fn 할_수_없을_때는_표식_없이_넘긴다_cli_claude_가_아직_없거나_설정_파일을_읽지_못했거나_명령이_실패했다() {
        run(async {
            let no_cli = place(false, None);
            assert_eq!(no_cli.claude(&added()).await.outcome, TerminalMcpOutcome::Skipped);

            let no_claude = place(true, None);
            let skipped = TerminalMcpResult { outcome: TerminalMcpOutcome::Skipped, detail: Some("claude 를 찾지 못했습니다".to_owned()) };
            assert_eq!(no_claude.ensure(&added(), None, AgentKind::Claude).await, skipped);

            let torn = place(true, Some("{\"mcpServers\": {"));
            let untouched = added();
            assert_eq!(torn.claude(&untouched).await.outcome, TerminalMcpOutcome::Skipped);
            assert!(untouched.calls.borrow().is_empty());

            let failing = place(true, None);
            let result = failing.claude(&Answering::new(exited(1, "", "MCP server knowledge already exists in user config\n"))).await;
            assert_eq!(result.outcome, TerminalMcpOutcome::Failed);
            assert!(result.detail.unwrap().contains("already exists"));

            for at in [no_cli, no_claude, torn, failing] {
                assert!(!exists(&at.mark(TERMINAL_MCP_MARK)));
            }
        });
    }
}

mod 다른_에이전트 {
    use super::*;

    #[test]
    fn agy_는_제_명령과_제_설정_파일로_맞추고_표식을_따로_둔다_claude_의_표식과_섞이지_않는다() {
        run(async {
            let at = place(true, None);
            let agy = added();
            assert_eq!(at.agy(&agy).await, only(TerminalMcpOutcome::Registered));
            assert_eq!(*agy.calls.borrow(), [["/bin/agy", "mcp", "add", "knowledge", "--", &server_cli_path(Some(&at.data)), "knowledge", "mcp"]]);
            assert!(exists(&at.mark(&terminal_mcp_mark(AgentKind::Agy))));
            assert!(!exists(&at.mark(TERMINAL_MCP_MARK)));
            assert_eq!(at.claude(&added()).await.outcome, TerminalMcpOutcome::Registered);
        });
    }

    #[test]
    fn agy_의_사용자_범위에_이미_있으면_표식만_남긴다() {
        run(async {
            let at = place(true, None);
            write(
                &join(&[&at.home, ".gemini", "config", "mcp_config.json"]),
                r#"{"mcpServers":{"knowledge":{"command":"soguem","args":["knowledge","mcp"]}}}"#,
            );
            let agy = added();
            assert_eq!(at.agy(&agy).await, only(TerminalMcpOutcome::Present));
            assert!(agy.calls.borrow().is_empty());
        });
    }
}

mod 모듈 {
    use super::*;

    #[test]
    fn 실데이터_폴더의_서버가_아니면_맞추지_않고_맞출_때는_설정의_claude_로_한_번만_한다_겹친_reload_는_하나로_묶는다() {
        run(async {
            let at = place(true, None);
            let executable = join(&[&at.data, "claude"]);
            write_executable(&executable, "#!/bin/sh\n");
            let settings = IntegrationSettings {
                id: INTEGRATION_SETTINGS_ID.to_owned(),
                claude_executable: executable.clone(),
                agy_executable: join(&[&at.data, "no-agy"]),
                ..IntegrationSettings::default()
            };
            let store = LocalStore::temporary().unwrap();
            store.upsert(EntityKind::Setting, &settings).unwrap();
            let init = AppHostInit { home: Some(at.home.clone()), ..AppHostInit::new(FakeServer::new(), store, |_| Ok(BaseServices::default())) };
            let host = AppHost::new(init).unwrap();
            host.bootstrap().wait().await;
            let module = |automatic: bool, runner: &Rc<Answering>| {
                let options =
                    TerminalMcpOptions { automatic: Some(automatic), data_directory: Some(at.data.clone()), runner: Some(runner.clone()), agents: None };
                install(&host, options)
            };

            let idle = added();
            module(false, &idle).reload().await.unwrap();
            rt::sleep(20).await;
            assert!(idle.calls.borrow().is_empty());

            let claude = added();
            let watching = module(true, &claude);
            watching.clone().reload().await.unwrap();
            watching.clone().reload().await.unwrap();
            let mark = at.mark(TERMINAL_MCP_MARK);
            for _ in 0..100 {
                if exists(&mark) {
                    break;
                }
                rt::sleep(10).await;
            }
            assert_eq!(claude.calls.borrow().iter().map(|call| call[0].clone()).collect::<Vec<_>>(), [executable]);
            watching.reload().await.unwrap();
            rt::sleep(20).await;
            assert_eq!(claude.calls.borrow().len(), 1);
        });
    }
}
