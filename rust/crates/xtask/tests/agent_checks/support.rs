use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::{FakeAgent, FakeAgentInit};
use agent_drivers::{AgentDefinition, AgentMcpServer, AgentSessionSpec, SessionAbilities, SessionUpdate};
use jskit::rt;
use jskit::{Result, Value, value};
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_session::AgentKind;
use xtask::agent_checks::{agents, claims};

pub fn run<T>(work: impl Future<Output = T>) -> T {
    static PREPARED: Once = Once::new();
    PREPARED.call_once(|| {
        let home = std::env::temp_dir().join(format!("soguem-agent-checks-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        unsafe {
            std::env::set_var("SOGUEM_HOME", &home);
            std::env::set_var("SOGUEM_CLI_APP_HOME", &home);
        }
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
    rt::run(work)
}

pub fn claude() -> Rc<dyn AgentDefinition> {
    agents("/nonexistent/agy", None).get(AgentKind::Claude).unwrap()
}

pub fn spec() -> AgentSessionSpec {
    AgentSessionSpec::new(AgentKind::Claude, "/tmp/repo", "/nonexistent/claude")
}

pub fn fake() -> Rc<FakeAgent> {
    let abilities = SessionAbilities { deny_feedback: true, ..Default::default() };
    FakeAgent::new(FakeAgentInit { spec: Some(spec()), abilities, ..Default::default() })
}

pub fn controller(agent: &Rc<FakeAgent>) -> Rc<LiveSessionController> {
    let mut start = AgentSessionStart::new(claude(), spec());
    start.open = Some(agent.opening.borrow().clone());
    start.connection = Some(agent.clone());
    let mut init = LiveSessionControllerInit::new("check", start);
    init.claims = Some(claims());
    LiveSessionController::new(init)
}

pub fn update(update: Value) -> SessionUpdate {
    serde_json::from_value(update).unwrap()
}

pub fn server(agent: &FakeAgent, name: &str) -> Option<AgentMcpServer> {
    agent.spec()?.mcp_servers.iter().find(|server| server.name == name).cloned()
}

pub struct FakeCall<'a> {
    pub agent: &'a Rc<FakeAgent>,
    pub id: &'a str,
    pub name: &'a str,
    pub input: Value,
}

impl FakeCall<'_> {
    pub fn started(&self) {
        let kind = if self.name == "Bash" { "execute" } else { "other" };
        self.agent.update(
            &self.agent.session_id(),
            value!({ "sessionUpdate": "tool_call", "toolCallId": self.id, "name": self.name, "kind": kind, "status": "in_progress", "rawInput": self.input }),
        );
    }

    pub fn ended(&self, status: &str, text: &str) {
        let content = value!([{ "type": "content", "content": { "type": "text", "text": text } }]);
        self.agent.update(
            &self.agent.session_id(),
            value!({ "sessionUpdate": "tool_call_update", "toolCallId": self.id, "name": self.name, "status": status, "content": content }),
        );
    }

    pub async fn allowed(&self) -> Result<bool> {
        let options = value!([
            { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
            { "optionId": "no", "name": "Reject", "kind": "reject_once" },
        ]);
        let call = value!({ "toolCallId": self.id, "name": self.name, "rawInput": self.input });
        let params = value!({ "sessionId": self.agent.session_id(), "toolCall": call, "options": options });
        let outcome = self.agent.request("session/request_permission", params, None).await?;
        Ok(outcome["outcome"]["optionId"] == "yes")
    }
}
