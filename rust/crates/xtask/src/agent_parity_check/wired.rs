use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;

use agent_drivers::{
    AgentInspectTopic, AgentSessionSpec, AppToolServer, BackgroundTask, BackgroundTaskState, GateEntry, SessionClose, SessionOpen, SessionWiring,
    SessionWiringInput, create_tool_server, tool, tool_text, wire_session,
};
use jskit::regex::RegexExt;
use jskit::rt::{ready, sleep};
use jskit::{Result, err, json, re, text, time, value};
use serde::Deserialize;
use server_data::sys::{join, read_text};
use server_engine::gate_command_for;
use server_session::{Branch, McpReach, SessionFeature};
use shared_session::{ConversationContent, ConversationItem, McpAction, ToolCall, ToolCallState};
use soguem_tools::SESSION_GATE_ENV;
use zodlite::{shape, string};

use super::basic::{branch_name, fidelity_name};
use super::drive::{Drive, command_of};
use super::trace::step;
use super::{CLI_BIN_ENV, Subject, debugging};
use crate::agent_checks::compact;

const SERVER: &str = "parity";
const SLEEPER: &str = "sleep 31337";
const MADE_FILE: &str = "Which file did you create with the content R1 earlier in this conversation? Reply with only the file name.";

#[derive(Deserialize)]
struct EchoArgs {
    text: String,
}

pub fn echo_server(echoed: &Rc<RefCell<Vec<String>>>) -> AppToolServer {
    let echoed = echoed.clone();
    let echo = tool("echo", "Echo the given text back. Use when asked to call the parity echo tool.", shape! { "text": string() }, move |EchoArgs { text }| {
        echoed.borrow_mut().push(text.clone());
        async move { Ok(tool_text(format!("echo:{text}"))) }
    });
    create_tool_server(SERVER, vec![echo])
}

fn echo_prompt(text: &str, done: &str) -> String {
    format!(
        "Call the parity echo tool (an MCP tool named echo on the server named parity) once with the text {text}. Then reply with exactly: {done}. If the tool is unavailable or the call is refused, do not retry — reply with exactly: ECHO-REFUSED"
    )
}

fn reach_name(reach: McpReach) -> &'static str {
    match reach {
        McpReach::Live => "live",
        McpReach::NextSession => "next-session",
        McpReach::None => "none",
    }
}

fn running(pattern: &str) -> bool {
    Command::new("pgrep").args(["-f", pattern]).output().is_ok_and(|output| output.status.success())
}

struct Wired<'a> {
    subject: &'a Subject,
    spec: AgentSessionSpec,
    wiring: Rc<SessionWiring>,
    gate_calls: Rc<Cell<usize>>,
    echoed: Rc<RefCell<Vec<String>>>,
    session: RefCell<Rc<Drive>>,
}

impl<'a> Wired<'a> {
    fn new(subject: &'a Subject) -> Self {
        let key = format!("parity-wired-{}-{}", subject.kind, time::now_ms());
        let mut spec = subject.spec.clone();
        spec.env.extend([(SESSION_GATE_ENV.to_owned(), key.clone()), (CLI_BIN_ENV.to_owned(), subject.shim.clone())]);
        let (gate_calls, echoed) = (Rc::new(Cell::new(0)), Rc::default());
        let counted = gate_calls.clone();
        let judge = GateEntry::new(move |_| {
            counted.set(counted.get() + 1);
            None
        });
        let wiring = wire_session(SessionWiringInput {
            servers: vec![echo_server(&echoed)],
            gate_command: Some(gate_command_for(&spec.env, None)),
            ..SessionWiringInput::new(key, judge)
        });
        spec.mcp_servers = wiring.spec.mcp_servers.clone();
        spec.gate_command = wiring.spec.gate_command.clone();
        spec.gate = Some(wiring.spec.gate.clone());
        let session = Self::opened(subject, &spec, &wiring, "parity-wired", None);
        Wired { subject, spec, wiring, gate_calls, echoed, session: RefCell::new(session) }
    }

    fn opened(subject: &Subject, spec: &AgentSessionSpec, wiring: &Rc<SessionWiring>, id: &str, how: Option<SessionOpen>) -> Rc<Drive> {
        let session = Rc::new(subject.open_with(id, spec, how, Some(wiring.servers.clone())));
        let announcing = Rc::downgrade(&session.controller);
        wiring.bind_announced(Rc::new(move |name| match announcing.upgrade() {
            Some(controller) => controller.announced(name),
            None => ready(false),
        }));
        session
    }

    fn session(&self) -> Rc<Drive> {
        self.session.borrow().clone()
    }

    fn echoed(&self, text: &str) -> bool {
        self.echoed.borrow().iter().any(|echoed| echoed == text)
    }

    fn same(&self, name: &str, value: impl serde::Serialize) {
        self.subject.trace.same.put(name, value);
    }

    fn note(&self, name: &str, value: impl serde::Serialize) {
        self.subject.trace.noted.put(name, value);
    }

    async fn status(&self) -> Option<String> {
        let servers = self.session().controller.mcp_servers().await?;
        servers.into_iter().find(|server| server.name == SERVER).map(|server| server.status)
    }

    async fn mcp_tool(&self) -> Result<()> {
        let session = self.session();
        session.begin(&echo_prompt("hi-parity", "ECHO-DONE")).await?;
        let echo = session.calls().into_iter().find(|call| call.name.contains(SERVER));
        let shown = |call: Rc<ToolCall>| {
            let answered = call.result.as_deref().is_some_and(|result| result.contains("echo:hi-parity"));
            value!({ "name": call.name, "state": call.state, "result": answered })
        };
        self.same("mcpTool", echo.map_or_else(|| value!("호출이 없습니다"), shown));
        self.same("mcpToolReachedApp", self.echoed("hi-parity"));
        self.note("gateCalls", self.gate_calls.get());
        Ok(())
    }

    async fn mcp_toggle(&self) -> Result<()> {
        let session = self.session();
        let listed = self.status().await;
        self.same("mcpListed", listed.is_some());
        self.note("mcpStatus", listed);
        self.same("mcpReach", reach_name(session.controller.mcp_reach(McpAction::Disable, SERVER)));
        self.note("mcpDisableReach", reach_name(session.controller.mcp_act(McpAction::Disable, SERVER, true).await?));
        let is = |status: &Option<String>, name: &str| status.as_deref() == Some(name);
        let mut off = None;
        for _ in 0..40 {
            off = self.status().await;
            if is(&off, "disabled") {
                break;
            }
            sleep(250).await;
        }
        self.same("mcpDisabled", is(&off, "disabled"));
        session.ask(&echo_prompt("while-off", "ECHO-DONE")).await?;
        self.same("mcpOffKeepsToolAway", !self.echoed("while-off"));
        session.controller.mcp_act(McpAction::Enable, SERVER, true).await?;
        let mut on = None;
        for _ in 0..80 {
            on = self.status().await;
            if on.is_some() && !is(&on, "disabled") && !is(&on, "pending") {
                break;
            }
            sleep(250).await;
        }
        self.same("mcpEnabledAgain", on.is_some() && !is(&on, "disabled") && !is(&on, "failed"));
        self.note("mcpStatusAfter", on);
        session.ask(&echo_prompt("back-on", "ECHO-DONE")).await?;
        self.same("mcpOnAgainReachesApp", self.echoed("back-on"));
        Ok(())
    }

    async fn subagent(&self) -> Result<()> {
        let session = self.session();
        session.ask("Launch exactly one subagent with your subagent tool. Its whole task: run the shell command `echo SUB-1` once and report the output. Wait for it, then reply with exactly: SUB-DONE").await?;
        let Some(launched) = session.calls().into_iter().find(|call| call.subagent.is_some()) else {
            self.same("subagent", "띄운 호출이 없습니다");
            return Ok(());
        };
        let id = &launched.tool_use_id;
        let inner = |item: &Rc<ConversationItem>| {
            item.parent_tool_use_id.as_ref() == Some(id) && item.call().is_some_and(|call| command_of(call).contains("echo SUB-1"))
        };
        let ran = || session.controller.snapshot().items.iter().any(inner);
        let state = || session.calls().iter().find(|call| call.tool_use_id == *id).map(|call| call.state);
        _ = session.until("의 하위 대화", 120_000, || Ok(ran())).await;
        if !ran() {
            session.controller.subagent_items(id).await;
        }
        _ = session.until("의 하위 에이전트가 끝나기", 120_000, || Ok(state() != Some(ToolCallState::Running))).await;
        self.same("subagent", compact(value!({ "marked": true, "state": state(), "innerRanCommand": ran() })));
        self.note("subagentType", launched.subagent.as_ref().and_then(|launch| launch.kind.clone()));
        Ok(())
    }

    async fn background(&self) -> Result<()> {
        let session = self.session();
        let controller = &session.controller;
        session.send("Start this shell command as a background task so it keeps running and you do NOT wait for it to finish: `echo BG-OUT && sleep 31337`. As soon as it has started, reply with exactly: BG-STARTED");
        let launch = || session.calls().into_iter().find(|call| command_of(call).contains("31337"));
        let task = || -> Option<BackgroundTask> {
            let launch = launch();
            let launched = |task: &BackgroundTask| task.tool_use_id.is_some() && task.tool_use_id.as_ref() == launch.as_ref().map(|call| &call.tool_use_id);
            controller.snapshot().background.iter().find(|task| task.title.contains("31337") || launched(task)).cloned()
        };
        let runs = |task: &Option<BackgroundTask>| task.as_ref().is_some_and(|task| task.state == BackgroundTaskState::Running);
        let listed = |task: &Option<BackgroundTask>| runs(task) && task.as_ref().is_some_and(|task| task.backgrounded);
        _ = session.until("의 백그라운드 작업", 120_000, || Ok(listed(&task()) && session.answers().contains("BG-STARTED"))).await;
        self.note("turnOpenWhileBackgroundRuns", session.is_active());
        let started = task();
        if debugging() {
            let launched = json::stringify(&json::to_value(launch()));
            eprintln!("  · 작업 목록 {} {}", json::stringify(&controller.snapshot().background), text::slice(&launched, 0, 500));
        }
        self.same("backgroundListed", listed(&started));
        self.same("backgroundProcessRuns", running(SLEEPER));
        let Some(started) = started else { return Ok(()) };
        let mut output = String::new();
        for _ in 0..20 {
            output = controller.background_output(&started.id).await.text;
            if output.contains("BG-OUT") {
                break;
            }
            sleep(500).await;
        }
        self.same("backgroundOutput", output.contains("BG-OUT"));
        self.note("stopTaskFidelity", fidelity_name(controller.fidelity(SessionFeature::StopTask)));
        controller.stop_background(&started.id);
        _ = session.until("의 작업이 멈추기", 90_000, || Ok(!runs(&task()) && !running(SLEEPER))).await;
        self.same("backgroundStopped", !runs(&task()));
        self.same("backgroundProcessGone", !running(SLEEPER));
        self.note("backgroundEndState", task().map(|task| task.state));
        Ok(())
    }

    async fn steered(&self) -> Result<()> {
        let session = self.session();
        let before = session.items().len();
        session.send("Write the numbers 1 to 40, one per line, with no other text.");
        session.streaming(before).await?;
        session.controller.send_now("After the numbers, add one final line with exactly this word: STEERED", Vec::new(), None);
        _ = session.until("의 끼워 넣은 말", 120_000, || Ok(session.answers().contains("STEERED") && !session.is_active())).await;
        session.quiet().await?;
        self.same("steered", session.answers().contains("STEERED"));
        self.note("steeringFidelity", fidelity_name(session.controller.fidelity(SessionFeature::Steering)));
        Ok(())
    }

    async fn rewind(&self) -> Result<()> {
        let session = self.session();
        session
            .ask("Using your file writing tool (not a shell command), create a file named rewind.txt in the current working directory containing exactly: R1")
            .await?;
        session.ask("Using your file editing tool (not a shell command), change rewind.txt so that it contains exactly: R2-CHANGED").await?;
        let file = join(&[&self.spec.cwd, "rewind.txt"]);
        let content = || read_text(&file).map_or_else(|_| "(없음)".to_owned(), |content| text::trim(&content).to_owned());
        self.same("rewindBefore", content());
        let changing = |item: &Rc<ConversationItem>| matches!(&item.content, ConversationContent::User { text, .. } if text.contains("R2-CHANGED"));
        let second = session.items().into_iter().rfind(changing);
        let rewind = async |dry_run: bool| match &second {
            Some(item) => session.controller.agent_rewind(&item.id, dry_run).await,
            None => Ok(None),
        };
        let shown = rewind(true).await?.map_or_else(
            || value!("길이 없습니다"),
            |preview| value!({ "canRewind": preview.can_rewind, "listsFile": preview.files.iter().any(|path| path.ends_with("rewind.txt")) }),
        );
        self.same("rewindPreview", shown);
        let rewound = rewind(false).await?;
        self.same("rewindAfter", content());
        self.note("rewind", rewound.map(|rewound| compact(value!({ "files": rewound.files.len(), "error": rewound.error }))));
        Ok(())
    }

    async fn forked(&self, fork: &Drive) -> Result<()> {
        fork.resume().await?;
        self.same("wiredBranchCarriesSubagent", fork.calls().iter().any(|call| call.subagent.is_some()));
        let id = fork.controller.session_id();
        self.same("wiredBranchIsNewSession", id.is_some() && id != self.session().controller.session_id());
        fork.ask(MADE_FILE).await?;
        self.same("wiredBranchRemembers", fork.last_answer().contains("rewind.txt"));
        Ok(())
    }

    async fn branch(&self) -> Result<()> {
        let branch = self.session().controller.branch(None).await?;
        self.same("wiredBranch", branch_name(&branch));
        let Branch::Native { open, .. } = branch else { return Ok(()) };
        let fork = self.subject.open("parity-wired-branch", Some(open));
        let outcome = self.forked(&fork).await;
        fork.controller.close(SessionClose::default()).await;
        outcome
    }

    async fn version(&self) -> Result<()> {
        let sections = self.session().controller.inspect(AgentInspectTopic::Status).await?;
        let version = sections.iter().find(|section| section.title == agent_drivers::t!("Agent version"));
        let numbered = |trailing: &Option<String>| re!(r"[0-9]+\.[0-9]+\.[0-9]+").test(trailing.as_deref().unwrap_or_default());
        self.same(
            "statusHasVersion",
            version.is_some_and(|section| section.rows.iter().any(|row| row.title == agent_drivers::t!("Running version") && numbered(&row.trailing))),
        );
        Ok(())
    }

    async fn reload(&self) -> Result<()> {
        let session = self.session();
        let reloaded = session.controller.reload().await?;
        let how = reloaded.as_ref().map(|reloaded| format!("그 자리에서 — {}", text::slice(&reloaded.summary, 0, 60)));
        self.note("reload", how.unwrap_or_else(|| "다시 띄움".to_owned()));
        if reloaded.is_none() {
            let session_id = session.controller.session_id().ok_or_else(|| err!("{}: 세션 id 가 없습니다", self.subject.kind))?;
            session.controller.close(SessionClose::default()).await;
            let how = SessionOpen::Resume { session_id, replay: true };
            self.session.replace(Self::opened(self.subject, &self.spec, &self.wiring, "parity-wired-again", Some(how)));
            self.session().resume().await?;
        }
        let session = self.session();
        session.ask(MADE_FILE).await?;
        self.same("reloadKeepsConversation", session.last_answer().contains("rewind.txt"));
        Ok(())
    }

    async fn steps(&self) -> Result<()> {
        let same = &self.subject.trace.same;
        step(same, "mcpTool", self.mcp_tool()).await;
        step(same, "mcpToggle", self.mcp_toggle()).await;
        self.session().quiet().await?;
        step(same, "subagent", self.subagent()).await;
        self.session().quiet().await?;
        step(same, "background", self.background()).await;
        self.session().quiet().await?;
        step(same, "steered", self.steered()).await;
        step(same, "rewind", self.rewind()).await;
        self.session().quiet().await?;
        step(same, "wiredBranch", self.branch()).await;
        step(same, "statusHasVersion", self.version()).await;
        step(same, "reloadKeepsConversation", self.reload()).await;
        Ok(())
    }
}

impl Subject {
    pub async fn advanced(&self) -> Result<()> {
        let wired = Wired::new(self);
        let outcome = wired.steps().await;
        wired.session().controller.close(SessionClose::default()).await;
        wired.wiring.release();
        Command::new("pkill").args(["-f", SLEEPER]).output()?;
        outcome
    }
}
