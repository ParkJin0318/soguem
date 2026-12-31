use std::cell::Cell;
use std::rc::Rc;

use agent_drivers::{
    AgentKind, AppToolServer, McpHttpEndpoints, PermissionOptionKind, SessionClose, SessionPreferences, ToolExtras, create_tool_server, tool_text, tool_with,
};
use jskit::rt::sleep;
use jskit::{Result, Value, bail, json, num, text, time, value};
use server_data::sys::{env, join, resolve};
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_base::new_id;
use shared_session::{ConversationContent, ConversationItem, NoticeKind};
use soguem_server::server::DaemonServerOptions;
use zodlite::{number, shape};

use crate::agent_arguments::{McpWaitArguments, mcp_wait_arguments};
use crate::agent_checks::{agents, answer_permissions, claims, compact, open_daemon, person_spec, seconds_between, selected, temporary};

const WAIT_TOOL: &str = "mcp__probe__wait";

#[derive(Default)]
pub struct WaitTimes {
    called_at: Cell<Option<i64>>,
    answered_at: Cell<Option<i64>>,
}

pub fn wait_server(seconds: f64, long_running: bool, times: &Rc<WaitTimes>) -> AppToolServer {
    let times = times.clone();
    let wait = tool_with(
        "wait",
        "Wait for the given number of seconds, then return a marker. Call it exactly once.",
        shape! { "seconds": number().describe("How long to wait.") },
        ToolExtras { long_running, ..Default::default() },
        move |_: Value| {
            let times = times.clone();
            async move {
                times.called_at.set(Some(time::now_ms()));
                sleep((seconds * 1000.0) as u64).await;
                times.answered_at.set(Some(time::now_ms()));
                Ok(tool_text(format!("WAITED-{}", num::to_string(seconds))))
            }
        },
    );
    create_tool_server("probe", vec![wait])
}

pub struct WaitRun<'a> {
    pub agent: AgentKind,
    pub seconds: f64,
    pub stream: bool,
    pub times: &'a WaitTimes,
}

impl WaitRun<'_> {
    pub async fn report(&self, controller: &Rc<LiveSessionController>) -> Result<Value> {
        let seconds = num::to_string(self.seconds);
        let started = time::now_ms();
        controller.start(
            Some(&format!(
                "Call the wait tool of the probe MCP server exactly once with seconds {seconds}. Do not call anything else. When it returns, reply with the exact text it returned and nothing else. If it fails, reply with the error text."
            )),
            None,
            None,
        )?;
        let deadline = started + ((self.seconds + 240.0) * 1000.0) as i64;
        loop {
            sleep(500).await;
            let model = controller.snapshot();
            let status = &model.status;
            let answered = |item: &Rc<ConversationItem>| matches!(item.content, ConversationContent::Assistant { .. });
            let ended = !status.is_turn_active && status.is_starting != Some(true) && model.items.iter().any(answered);
            let late = time::now_ms() > deadline;
            if !ended && status.exit_code.is_none() && !late {
                continue;
            }
            let item = model.items.iter().rfind(|item| item.call().is_some_and(|call| call.name.contains("wait")));
            let call = item.and_then(|item| item.call());
            let took = item.and_then(|item| Some(seconds_between(item.started_at?, item.finished_at?)));
            let after = |at: &Cell<Option<i64>>| at.get().map(|at| seconds_between(started, at));
            let said = |item: &Rc<ConversationItem>| match &item.content {
                ConversationContent::Assistant { text, .. } => Some(text.to_string()),
                _ => None,
            };
            let complaint = |item: &Rc<ConversationItem>| match &item.content {
                ConversationContent::Notice { notice } if matches!(notice.kind, NoticeKind::Error | NoticeKind::Warning) => Some(notice.text.clone()),
                _ => None,
            };
            return Ok(compact(value!({
                "agent": self.agent,
                "seconds": self.seconds,
                "stream": self.stream,
                "timedOut": late,
                "exitCode": status.exit_code,
                "toolState": call.map(|call| call.state),
                "toolResult": text::slice(call.and_then(|call| call.result.as_deref()).unwrap_or(""), 0, 300),
                "toolSeconds": took,
                "serverCalledAfter": after(&self.times.called_at),
                "serverAnsweredAfter": after(&self.times.answered_at),
                "totalSeconds": seconds_between(started, time::now_ms()),
                "reply": text::slice(&model.items.iter().filter_map(said).collect::<Vec<_>>().join(" | "), 0, 300),
                "notices": model.items.iter().filter_map(complaint).collect::<Vec<_>>(),
            })));
        }
    }
}

pub fn fast_model(agent: AgentKind) -> String {
    if agent == AgentKind::Claude { "haiku" } else { "gemini-3.8-flash" }.to_owned()
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let Some(McpWaitArguments { agent, cwd, seconds }) = mcp_wait_arguments(&args) else { bail!("인자가 모자랍니다") };
    let (cwd, stream) = (resolve(&[&cwd]), env("WAIT_STREAM").as_deref() == Some("1"));
    let (_folder, home) = temporary("soguem-wait-check-")?;
    let daemon = open_daemon(DaemonServerOptions { cli_token: Some(new_id()), ..DaemonServerOptions::new(&new_id()) })?;
    let (key, times) = (format!("wait-{}", time::now_ms()), Rc::new(WaitTimes::default()));
    let mut spec = person_spec(agent, &cwd);
    spec.mcp_servers = McpHttpEndpoints::shared().register(&key, &[wait_server(seconds, stream, &times)], None);
    let mut start = AgentSessionStart::new(agents(&join(&[&home, "agy-workspace"]), None).get(agent)?, spec);
    start.preferences = Some(SessionPreferences { model: Some(fast_model(agent)), ..Default::default() });
    start.auto_allow = Some(Rc::new(|name, _| name == WAIT_TOOL));
    let mut init = LiveSessionControllerInit::new("wait-check", start);
    init.claims = Some(claims());
    let controller = LiveSessionController::new(init);
    answer_permissions(&controller, |request| request.options.iter().find(|option| option.kind == PermissionOptionKind::AllowOnce).map(selected));
    let report = WaitRun { agent, seconds, stream, times: &times }.report(&controller).await;
    controller.close(SessionClose::default()).await;
    McpHttpEndpoints::shared().unregister(&key);
    daemon.stop();
    println!("{}", json::pretty(&report?));
    Ok(0)
}
