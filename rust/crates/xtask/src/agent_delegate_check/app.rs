use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};

use agent_drivers::SessionClaims;
use feature_sessions::SessionsModuleOptions;
use httpkit::Handler;
use indexmap::IndexMap;
use jskit::rt::boxed;
use jskit::{Result, Value, bail, err, json, value};
use serde::de::DeserializeOwned;
use server_data::sys::{join, mkdir_all};
use server_data::{EntityKind, LocalStore, cli_endpoint_path};
use server_host::{
    AppHost, AppHostInit, AttachedClient, BaseServices, HelperProcess, HostServer, IntentHandler, RemoteListener, RemoteListenerOptions, StreamHandler,
};
use server_session::{AgentConfigMemory, LiveSession, SessionEngine, SessionEngineOptions};
use shared_base::new_id;
use shared_protocol::{CLI_INTENT_PREFIX, IntegrationSettings, SESSIONS_LIST_TOPIC, SessionListRow, SessionListState, SessionOpened};
use shared_session::AgentKind;
use soguem_server::cli_endpoint::write_cli_endpoint;
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use soguem_tools::AppEndpoint;

use crate::agent_arguments::DelegateArguments;
use crate::workspace::repo_folder;

struct Client;

impl AttachedClient for Client {
    fn pid(&self) -> i64 {
        i64::from(std::process::id())
    }

    fn spawn_helper(&self, _args: &[String]) -> Result<Rc<dyn HelperProcess>> {
        bail!("헬퍼 없음")
    }
}

struct Recorder {
    daemon: Rc<DaemonServer>,
    intents: RefCell<IndexMap<String, IntentHandler>>,
    topics: RefCell<IndexMap<String, Rc<str>>>,
}

impl HostServer for Recorder {
    fn publish(&self, topic: &str, json: &Rc<str>) {
        self.topics.borrow_mut().insert(topic.to_owned(), json.clone());
        HostServer::publish(&*self.daemon, topic, json);
    }

    fn emit(&self, topic: &str, json: &Rc<str>) {
        HostServer::emit(&*self.daemon, topic, json);
    }

    fn register_intent(&self, name: &str, handler: IntentHandler) -> Result<()> {
        self.intents.borrow_mut().insert(name.to_owned(), handler.clone());
        self.daemon.register_intent(name, handler)
    }

    fn register_stream(&self, name: &str, handler: StreamHandler) -> Result<()> {
        self.daemon.register_stream(name, handler)
    }

    fn register_route(&self, prefix: &str, handler: Handler) -> Result<()> {
        self.daemon.register_route(prefix, handler)
    }

    fn port(&self) -> Option<u16> {
        Some(self.daemon.port())
    }

    fn open_remote(&self, options: RemoteListenerOptions) -> Result<Option<Rc<dyn RemoteListener>>> {
        self.daemon.open_remote(options)
    }
}

pub type EngineOptions = Rc<dyn Fn() -> SessionEngineOptions>;
type Gate = Rc<OnceCell<Weak<SessionEngine>>>;

fn gate_intent(gate: Gate) -> IntentHandler {
    Rc::new(move |args, _| {
        let engine = gate.get().and_then(Weak::upgrade);
        boxed(async move {
            let args = args.unwrap_or_default();
            let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
            let agent = AgentKind::parse(text("agent")).ok_or_else(|| err!("모르는 에이전트입니다: {}", text("agent")))?;
            let output = match engine {
                Some(engine) => engine.gate(text("key"), agent, args.get("payload").unwrap_or(&Value::Null))?,
                None => Value::Null,
            };
            Ok(value!({ "output": output }))
        })
    })
}

fn default_model(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Claude => "haiku",
        AgentKind::Agy => "gemini-3.8-flash",
        AgentKind::Local => "",
    }
}

pub fn row_text(row: &SessionListRow) -> String {
    let nested = if row.parent_key.is_some() { "  ↳ " } else { "" };
    let meta = row.meta.as_ref().map(|meta| format!(" ({meta})")).unwrap_or_default();
    format!("{nested}{}{meta} [{}]", row.title, row.status_label)
}

pub fn list_rows(list: &SessionListState) -> Vec<String> {
    list.pinned.iter().chain(list.groups.iter().flat_map(|group| &group.rows)).map(row_text).collect()
}

pub struct App {
    pub engine: Rc<SessionEngine>,
    pub port: u16,
    pub token: String,
    host: Rc<AppHost>,
    server: Rc<Recorder>,
}

impl App {
    pub async fn boot(home: &str, arguments: &DelegateArguments, given: SessionEngineOptions) -> Result<Rc<Self>> {
        let repo = repo_folder().to_string_lossy().into_owned();
        let engine_home = join(&[home, "home"]);
        mkdir_all(&engine_home)?;
        let store = shared_store(&repo)?;
        let (token, cli_token, gate) = (new_id(), new_id(), Gate::default());
        let daemon = DaemonServer::new(DaemonServerOptions {
            cli_token: Some(cli_token.clone()),
            intents: IndexMap::from([(format!("{CLI_INTENT_PREFIX}session.gate"), gate_intent(gate.clone()))]),
            ..DaemonServerOptions::new(&token)
        })?;
        let port = daemon.port();
        write_cli_endpoint(&cli_endpoint_path(), &AppEndpoint { port: port.into(), token: cli_token, pid: std::process::id().into() })?;
        let server = Rc::new(Recorder { daemon, intents: RefCell::default(), topics: RefCell::default() });
        let packs_root = join(&[&repo, "server", "packs"]);
        let host = AppHost::new(AppHostInit {
            home: Some(engine_home.clone()),
            ..AppHostInit::new(server.clone(), store, move |_| Ok(BaseServices { packs_root: packs_root.clone(), ..Default::default() }))
        })?;
        host.clients.attach(Rc::new(Client));
        let options = SessionEngineOptions {
            home: Some(engine_home),
            agy_workspace: Some(join(&[home, "agy-workspace"])),
            browser_shim_root: Some(join(&[home, "browser"])),
            claims: Some(SessionClaims::new(|_| Ok(false))),
            ..given
        };
        let engine = server_session::engine::install(&host, options)?;
        _ = gate.set(Rc::downgrade(&engine));
        host.r#use(engine.clone())?;
        let options = SessionsModuleOptions { worktrees_root: Some(join(&[home, "worktrees"])), ..Default::default() };
        host.r#use(feature_sessions::install(&host, &engine, options)?)?;
        host.bootstrap().wait().await;
        for agent in [arguments.parent, arguments.worker] {
            engine.permission_modes.remember_config(agent, AgentConfigMemory { model: Some(default_model(agent).to_owned()), effort: None })?;
        }
        engine.permission_modes.remember_agent(arguments.parent)?;
        Ok(Rc::new(App { engine, port, token, host, server }))
    }

    pub async fn call<T: DeserializeOwned>(&self, name: &str, args: Value) -> Result<T> {
        let handler = self.server.intents.borrow().get(name).cloned().ok_or_else(|| err!("의도가 없습니다: {name}"))?;
        Ok(serde_json::from_value(handler(Some(args), None).await?)?)
    }

    pub async fn open(&self, directory: &str) -> Result<Rc<LiveSession>> {
        let opened: SessionOpened = self.call("sessions.open", value!({ "directory": directory })).await?;
        self.engine.need(&opened.id)
    }

    pub async fn resume(&self, session_id: &str, cwd: &str, agent: AgentKind) -> Result<Rc<LiveSession>> {
        let opened: SessionOpened = self.call("sessions.resumePast", value!({ "sessionID": session_id, "cwd": cwd, "agent": agent })).await?;
        self.engine.need(&opened.id)
    }

    pub fn list(&self) -> Vec<String> {
        let published = self.server.topics.borrow().get(SESSIONS_LIST_TOPIC).and_then(|list| json::parse(list));
        published.and_then(|list| serde_json::from_value::<SessionListState>(list).ok()).map(|list| list_rows(&list)).unwrap_or_default()
    }

    pub async fn stop(&self) {
        self.host.shutdown().await;
        self.server.daemon.stop();
    }
}

thread_local! {
    static STORE: RefCell<Option<Rc<LocalStore>>> = const { RefCell::new(None) };
}

fn shared_store(repo: &str) -> Result<Rc<LocalStore>> {
    if let Some(store) = STORE.with_borrow(Clone::clone) {
        return Ok(store);
    }
    let store = LocalStore::temporary()?;
    let settings = IntegrationSettings { soguem_repo_path: repo.to_owned(), modules: vec!["sessions".to_owned()], ..Default::default() };
    store.upsert(EntityKind::Setting, &settings)?;
    STORE.set(Some(store.clone()));
    Ok(store)
}
