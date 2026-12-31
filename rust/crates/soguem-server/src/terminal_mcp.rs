use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use agent_drivers::{AgentKind, AgentTerminal, Agents, LEGACY_AGENT_KIND};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Result, json, text, time, value};
use server_data::sys::{exists, join, resolve, write_file};
use server_data::{
    ProcessRunOptions, ProcessRunning, ShellProcessRunner, expand_tilde, failure_reason, is_executable_file, live_support_directory, server_cli_path,
    succeeded, support_directory, user_tool_path,
};
use server_engine::{agent_executable_setting, server_agents, which_executable};
use server_host::{AppHost, AppModule};
use soguem_tools::KNOWLEDGE_MCP_NAME;

pub const TERMINAL_MCP_MODULE: &str = "terminalMcp";

pub const TERMINAL_MCP_MARK: &str = "terminal-mcp.json";

const REGISTER_TIMEOUT_SECONDS: f64 = 60.0;

pub fn terminal_mcp_mark(agent: AgentKind) -> String {
    if agent == LEGACY_AGENT_KIND { TERMINAL_MCP_MARK.to_owned() } else { format!("terminal-mcp-{agent}.json") }
}

jskit::string_enum! {
    pub enum TerminalMcpOutcome {
        Registered = "registered",
        Present = "present",
        Done = "done",
        Skipped = "skipped",
        Failed = "failed",
    }
}

pub struct TerminalMcpInput<'a> {
    pub data_directory: &'a str,
    pub home: &'a str,
    pub agent: AgentKind,
    pub terminal: &'a dyn AgentTerminal,
    pub executable: Option<&'a str>,
    pub runner: &'a dyn ProcessRunning,
    pub now: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalMcpResult {
    pub outcome: TerminalMcpOutcome,
    pub detail: Option<String>,
}

pub async fn ensure_terminal_mcp(input: TerminalMcpInput<'_>) -> Result<TerminalMcpResult> {
    let settled = |outcome| Ok(TerminalMcpResult { outcome, detail: None });
    let refused = |outcome, detail| Ok(TerminalMcpResult { outcome, detail: Some(detail) });
    let mark = join(&[input.data_directory, &terminal_mcp_mark(input.agent)]);
    if exists(&mark) {
        return settled(TerminalMcpOutcome::Done);
    }
    let cli = server_cli_path(Some(input.data_directory));
    if !exists(&cli) {
        return refused(TerminalMcpOutcome::Skipped, format!("서버가 깐 CLI 가 아직 없습니다({cli})"));
    }
    let Some(present) = input.terminal.has_mcp_server(input.home, KNOWLEDGE_MCP_NAME) else {
        return refused(TerminalMcpOutcome::Skipped, format!("{} 의 사용자 설정을 읽지 못했습니다", input.agent));
    };
    let at = time::iso(input.now);
    if present {
        write_file(&mark, format!("{}\n", json::stringify(&value!({ "found": at }))))?;
        return settled(TerminalMcpOutcome::Present);
    }
    let Some(executable) = input.executable else {
        return refused(TerminalMcpOutcome::Skipped, format!("{} 를 찾지 못했습니다", input.agent));
    };
    let command = [cli, "knowledge".to_owned(), "mcp".to_owned()];
    let args = input.terminal.add_mcp_server(KNOWLEDGE_MCP_NAME, &command);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let options = ProcessRunOptions {
        environment: Some(IndexMap::from([("PATH".to_owned(), user_tool_path(None))])),
        timeout: Some(REGISTER_TIMEOUT_SECONDS),
        ..ProcessRunOptions::default()
    };
    let result = input.runner.run(executable, &args, options).await?;
    if !succeeded(&result) {
        return refused(TerminalMcpOutcome::Failed, failure_reason(&result));
    }
    write_file(&mark, format!("{}\n", json::stringify(&value!({ "registered": at, "command": command }))))?;
    settled(TerminalMcpOutcome::Registered)
}

fn agent_executable(setting: &str, agent: AgentKind) -> Option<String> {
    let written = text::trim(setting);
    if written.contains('/') {
        return Some(resolve(&[&expand_tilde(written)])).filter(|path| is_executable_file(path));
    }
    which_executable(if written.is_empty() { agent.as_str() } else { written }, &user_tool_path(None))
}

#[derive(Clone, Default)]
pub struct TerminalMcpOptions {
    pub automatic: Option<bool>,
    pub data_directory: Option<String>,
    pub runner: Option<Rc<dyn ProcessRunning>>,
    pub agents: Option<Rc<Agents>>,
}

struct TerminalMcp {
    host: Weak<AppHost>,
    data: String,
    automatic: bool,
    runner: Rc<dyn ProcessRunning>,
    agents: Rc<Agents>,
    running: Cell<bool>,
    reported: RefCell<IndexMap<AgentKind, Option<String>>>,
}

impl TerminalMcp {
    async fn sync(&self, host: &Rc<AppHost>) -> Result<()> {
        for definition in self.agents.all() {
            let Some(terminal) = definition.terminal() else { continue };
            let kind = definition.kind();
            let executable = agent_executable(agent_executable_setting(&host.settings(), kind), kind);
            let result = ensure_terminal_mcp(TerminalMcpInput {
                data_directory: &self.data,
                home: &host.home,
                agent: kind,
                terminal,
                executable: executable.as_deref(),
                runner: &*self.runner,
                now: time::now_ms(),
            })
            .await?;
            if result.outcome == TerminalMcpOutcome::Registered {
                let cli = server_cli_path(Some(&self.data));
                jskit::console_log!("[mcp] 터미널 {kind} 의 사용자 범위에 {KNOWLEDGE_MCP_NAME} MCP 를 등록했습니다 — {cli} knowledge mcp");
            }
            let shown = match result.outcome {
                TerminalMcpOutcome::Skipped => executable.is_some(),
                outcome => outcome == TerminalMcpOutcome::Failed,
            };
            let line = shown.then(|| {
                let detail = result.detail.unwrap_or_else(|| result.outcome.to_string());
                format!("터미널 {kind} 에 {KNOWLEDGE_MCP_NAME} MCP 를 등록하지 못했습니다: {detail}")
            });
            let known = self.reported.borrow().get(&kind).cloned().flatten();
            if let Some(line) = line.as_ref().filter(|line| known.as_ref() != Some(*line)) {
                jskit::console_error!("[mcp] {line}");
            }
            self.reported.borrow_mut().insert(kind, line);
        }
        Ok(())
    }
}

impl AppModule for TerminalMcp {
    fn name(&self) -> &str {
        TERMINAL_MCP_MODULE
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(host) = self.host.upgrade().filter(|_| self.automatic && !self.running.get()) {
            self.running.set(true);
            rt::spawn(async move {
                if let Err(error) = rt::caught(self.sync(&host)).await.flatten() {
                    jskit::console_error!("[mcp] {KNOWLEDGE_MCP_NAME} MCP 를 맞추지 못했습니다: {error}");
                }
                self.running.set(false);
            });
        }
        ready(Ok(()))
    }
}

pub fn install(host: &Rc<AppHost>, options: TerminalMcpOptions) -> Rc<dyn AppModule> {
    let data = options.data_directory.unwrap_or_else(support_directory);
    Rc::new(TerminalMcp {
        host: Rc::downgrade(host),
        automatic: options.automatic.unwrap_or_else(|| data == live_support_directory()),
        data,
        runner: options.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner)),
        agents: options.agents.unwrap_or_else(|| server_agents(None)),
        running: Cell::new(false),
        reported: RefCell::default(),
    })
}
