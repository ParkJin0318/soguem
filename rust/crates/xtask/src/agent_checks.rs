use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{
    AgentSessionSpec, Agents, AgentsOptions, AgyAgentOptions, ClaudeAgentOptions, Env, GateHooks, LocalAgentOptions, MCP_PATH, McpHttpEndpoints,
    PermissionDecision, PermissionOption, PermissionRequest, SessionClaims, create_agents,
};
use httpkit::{Address, Request, Response, Server, bind, handler};
use jskit::rt::{boxed, sleep};
use jskit::{Result, Value, bail, json, time};
use serde::Serialize;
use serde_json::Map;
use server_data::sys::{self, join};
use server_engine::{claim_app_name, which_executable};
use server_host::HostServer;
use server_session::LiveSessionController;
use shared_session::{AgentKind, ConversationItem, PendingInteraction, ToolCall};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use soguem_tools::SESSION_GATE_ENV;
use tempfile::TempDir;

use crate::workspace::Build;

pub fn person_env() -> Env {
    let foreign = |name: &str| name.starts_with("CLAUDE") || name.starts_with("SOGUEM_");
    std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).filter(|(name, _)| !foreign(name)).collect()
}

pub fn which(name: &str) -> Option<String> {
    which_executable(name, &sys::env("PATH").unwrap_or_default())
}

pub fn executable(agent: AgentKind) -> String {
    which(agent.as_str()).unwrap_or_else(|| agent.to_string())
}

pub fn agents(agy_folder: &str, local: Option<LocalAgentOptions>) -> Rc<Agents> {
    claim_app_name();
    let agy = AgyAgentOptions { workspace: agy_folder.to_owned(), ..Default::default() };
    create_agents(AgentsOptions { claude: ClaudeAgentOptions::default(), agy, local })
}

pub fn claims() -> Rc<SessionClaims> {
    SessionClaims::new(|_| Ok(false))
}

pub fn person_spec(agent: AgentKind, cwd: &str) -> AgentSessionSpec {
    AgentSessionSpec { env: person_env(), ..AgentSessionSpec::new(agent, cwd, executable(agent)) }
}

pub fn selected(option: &PermissionOption) -> PermissionDecision {
    PermissionDecision::Selected { option_id: option.option_id.clone(), feedback: None }
}

pub fn answer_permissions(controller: &Rc<LiveSessionController>, choose: impl Fn(&PermissionRequest) -> Option<PermissionDecision> + 'static) {
    let own = Rc::downgrade(controller);
    let observer = move |pending: &[Rc<PendingInteraction>]| {
        let Some(controller) = own.upgrade() else { return };
        for asked in pending.iter().filter_map(|item| item.permission()) {
            if let Some(decision) = choose(&asked.request) {
                controller.respond(&asked.request_id, decision);
            }
        }
    };
    controller.set_observers(Some(Rc::new(observer)), None);
}

pub fn tool_calls(items: &[Rc<ConversationItem>]) -> impl DoubleEndedIterator<Item = &Rc<ToolCall>> {
    items.iter().filter_map(|item| item.call())
}

pub fn compact(mut value: Value) -> Value {
    if let Value::Object(fields) = &mut value {
        fields.retain(|_, field| !field.is_null());
    }
    value
}

#[derive(Default)]
pub struct Ledger(RefCell<Map<String, Value>>);

impl Ledger {
    pub fn put(&self, name: &str, value: impl Serialize) {
        self.0.borrow_mut().insert(name.to_owned(), json::to_value(value));
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        self.0.borrow().get(name).cloned()
    }

    pub fn entries(&self) -> Map<String, Value> {
        self.0.borrow().clone()
    }

    pub fn keys(&self) -> Vec<String> {
        self.0.borrow().keys().cloned().collect()
    }

    pub fn text(&self, name: &str) -> String {
        self.0.borrow().get(name).map_or_else(|| "undefined".to_owned(), json::stringify)
    }
}

pub fn seconds_between(from: i64, to: i64) -> f64 {
    jskit::num::round((to - from) as f64 / 1000.0)
}

pub async fn until(timed_out: &str, every: u64, timeout: i64, mut check: impl FnMut() -> Result<bool>) -> Result<()> {
    let deadline = time::now_ms() + timeout;
    while !check()? {
        if time::now_ms() > deadline {
            bail!("{timed_out}");
        }
        sleep(every).await;
    }
    Ok(())
}

pub fn temporary(prefix: &str) -> Result<(TempDir, String)> {
    let folder = tempfile::Builder::new().prefix(prefix).tempdir()?;
    let path = folder.path().to_string_lossy().into_owned();
    Ok((folder, path))
}

pub fn write_executable(path: &str, content: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::write(path, content)?;
    Ok(std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?)
}

pub async fn cli_binary() -> Result<String> {
    let build = Build { package: "soguem-cli", target: None, profile: "dev", lane: "server" };
    Ok(build.executable().await?.to_string_lossy().into_owned())
}

pub fn open_daemon(options: DaemonServerOptions) -> Result<Rc<DaemonServer>> {
    let daemon = DaemonServer::new(options)?;
    daemon.register_route(MCP_PATH, handler(|request| async move { McpHttpEndpoints::shared().handle(request).await }))?;
    let port = daemon.port();
    McpHttpEndpoints::shared().configure(move || Some(format!("http://127.0.0.1:{port}")));
    Ok(daemon)
}

pub struct GateEndpoint {
    pub shim: String,
    server: Server,
}

impl Drop for GateEndpoint {
    fn drop(&mut self) {
        self.server.stop(true);
    }
}

async fn answer(agents: Rc<Agents>, request: Request) -> Response {
    let mut parts = request.path().split('/').skip(1).map(str::to_owned);
    let (route, agent, key) = (parts.next(), parts.next().and_then(|agent| AgentKind::parse(&agent)), parts.next().unwrap_or_default());
    let definition = agent.filter(|_| route.as_deref() == Some("gate")).and_then(|agent| agents.get(agent).ok());
    let Some(definition) = definition else { return McpHttpEndpoints::shared().handle(request).await };
    let payload = request.json().await.unwrap_or_default();
    let output = GateHooks::shared().answer(&key, definition.gate(), &payload);
    Response::text(200, if output.is_null() { String::new() } else { format!("{}\n", json::stringify(&output)) })
}

pub fn serve_endpoints(agents: Rc<Agents>, bin: &str) -> Result<GateEndpoint> {
    let server = bind(Address::loopback(0), Rc::new(move |request| boxed(answer(agents.clone(), request))))?;
    let port = server.port();
    McpHttpEndpoints::shared().configure(move || Some(format!("http://127.0.0.1:{port}")));
    let shim = join(&[bin, "soguem"]);
    let post = "exec curl -s --max-time 20 -X POST -H 'content-type: application/json' --data-binary @-";
    let lines = [
        "#!/bin/sh".to_owned(),
        "agent=claude".to_owned(),
        r#"while [ $# -gt 0 ]; do [ "$1" = "--agent" ] && agent="$2"; shift; done"#.to_owned(),
        format!(r#"{post} "http://127.0.0.1:{port}/gate/$agent/${SESSION_GATE_ENV}""#),
        String::new(),
    ];
    write_executable(&shim, &lines.join("\n"))?;
    Ok(GateEndpoint { shim, server })
}
