use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use agent_drivers::{AgentKind, AgentOptions, Agents, BareInput, BareSpec, GateHooks, ModelCatalog, ModelCatalogInit, OptionsProbe, probe_agent_options};
use jskit::Result;
use jskit::rt::{self, LocalFuture, boxed, ready};
use server_data::support_directory;
use server_engine::{agent_executable_setting, agent_executables_key, server_agents};
use server_host::{AppHost, AppModule, Parts};
use server_session::engine::SESSION_ENGINE;
use server_session::permission_memory::PermissionModeMemory;
use server_session::shell_environment::{SessionShellContext, resolve_executable};
use soguem_tools::{APP_OPERATIONS, AppSessionGate, SESSION_GATE_AGENTS, SessionGateAgent, SessionGateArgs};
use zodlite::{enumeration, object, shape, string, unknown};

pub const AGENT_BASE_MODULE: &str = "agentBase";

const MODEL_PROBE_DELAY_MS: u64 = 3_000;

#[derive(Clone, Default)]
pub struct AgentBaseOptions {
    pub probe_models: bool,
    pub probe_agent: Option<OptionsProbe>,
    pub agents: Option<Rc<Agents>>,
    pub delay_ms: Option<u64>,
    pub changed: Option<Rc<dyn Fn()>>,
}

pub struct AgentBase {
    host: Weak<AppHost>,
    agents: Rc<Agents>,
    probe: OptionsProbe,
    changed: Option<Rc<dyn Fn()>>,
    delay_ms: u64,
    closed: Cell<bool>,
    scheduled: RefCell<Option<String>>,
    catalog: RefCell<Option<Rc<ModelCatalog>>>,
}

async fn probe_installed(host: Rc<AppHost>, agents: Rc<Agents>, shell: Rc<SessionShellContext>, agent: AgentKind) -> Result<Option<AgentOptions>> {
    let env = shell.environment().await;
    let settings = host.settings();
    let Some(executable) = resolve_executable(agent_executable_setting(&settings, agent), env.get("PATH").map(String::as_str)) else {
        return Ok(None);
    };
    let spec = BareSpec { cwd: support_directory(), env, executable };
    let input = BareInput { definition: agents.get(agent)?, spec, connection: None, timeout_ms: None };
    probe_agent_options(input).await.map(Some)
}

impl AgentBase {
    fn owned(&self) -> Option<Rc<AppHost>> {
        self.host.upgrade().filter(|host| !self.closed.get() && !host.onboarding() && !host.has_module(SESSION_ENGINE))
    }

    pub async fn refresh_models(&self) -> Result<()> {
        let Some(host) = self.owned() else { return Ok(()) };
        let known = self.catalog.borrow().clone();
        let catalog = match known {
            Some(catalog) => catalog,
            None => {
                let memory = PermissionModeMemory::new(host.store.clone());
                let restored = memory.catalog()?;
                let mut init = ModelCatalogInit::new(self.agents.clone(), self.probe.clone());
                init.restore = Some(Rc::new(move || restored.clone()));
                init.persist = Some(Rc::new(move |entry| {
                    if let Err(error) = memory.remember_catalog(entry) {
                        jskit::console_error!("[models] {} 의 모델 목록을 저장하지 못했습니다: {error}", entry.agent);
                    }
                }));
                init.changed = self.changed.clone();
                let catalog = ModelCatalog::new(init);
                self.catalog.replace(Some(catalog.clone()));
                catalog
            }
        };
        catalog.refresh().await;
        Ok(())
    }
}

impl AppModule for AgentBase {
    fn name(&self) -> &str {
        AGENT_BASE_MODULE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<AgentBase>(self)
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        let Some(host) = self.owned() else { return ready(Ok(())) };
        let executables = agent_executables_key(&host.settings());
        if self.scheduled.borrow().as_ref() != Some(&executables) {
            self.scheduled.replace(Some(executables));
            rt::set_timeout(self.delay_ms, move || {
                rt::spawn(async move {
                    let _ = self.refresh_models().await;
                });
            });
        }
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.closed.set(true);
        ready(Ok(()))
    }
}

pub fn install(host: &Rc<AppHost>, options: AgentBaseOptions) -> Result<Rc<AgentBase>> {
    let agents = options.agents.unwrap_or_else(|| server_agents(None));
    let gates = agents.clone();
    let schema = object(shape! { "key": string(), "agent": enumeration(SESSION_GATE_AGENTS), "payload": unknown() });
    host.cli(APP_OPERATIONS.session_gate, schema, async move |args: SessionGateArgs, _| {
        let kind = match args.agent {
            SessionGateAgent::Claude => AgentKind::Claude,
            SessionGateAgent::Agy => AgentKind::Agy,
        };
        let definition = gates.get(kind)?;
        Ok(AppSessionGate { output: GateHooks::shared().answer(&args.key, definition.gate(), &args.payload) })
    })?;

    let probe = options.probe_agent.unwrap_or_else(|| {
        let (own, agents, shell) = (Rc::downgrade(host), agents.clone(), Rc::new(SessionShellContext::new()));
        let probing = options.probe_models;
        Rc::new(move |agent| match own.upgrade().filter(|_| probing) {
            Some(host) => boxed(probe_installed(host, agents.clone(), shell.clone(), agent)),
            None => ready(Ok(None)),
        })
    });
    Ok(Rc::new(AgentBase {
        host: Rc::downgrade(host),
        agents,
        probe,
        changed: options.changed,
        delay_ms: options.delay_ms.unwrap_or(MODEL_PROBE_DELAY_MS),
        closed: Cell::new(false),
        scheduled: RefCell::default(),
        catalog: RefCell::default(),
    }))
}
