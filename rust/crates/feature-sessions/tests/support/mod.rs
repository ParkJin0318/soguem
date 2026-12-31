#![allow(dead_code, unused_imports)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::future::Future;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, FakePromptInput, FakeUpdate, PromptScript};
use agent_drivers::{AgentConnection, AgentKind, AgentSessionSpec, SessionClaims};
use feature_sessions::{SessionsModule, SessionsModuleOptions, install};
use httpkit::Handler;
use jskit::rt::{self, Deferred, LocalFuture, boxed};
use jskit::{Result, Value, bail, json, value};
use server_data::{LocalStore, ProcessResult, ProcessRunOptions, ProcessRunning};
use server_engine::server_agents;
pub use server_host::SessionsSeam;
use server_host::testing::FakeServer;
use server_host::{
    AppHost, AppHostInit, AttachedClient, BaseServices, HelperProcess, HostServer, IntentHandler, RemoteListener, RemoteListenerOptions, StreamHandler,
};
use server_session::{ENGINE_PACKS, LiveSession, SessionEngine, SessionEngineOptions, SessionShellContext, ShellPlan};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::models::{IntegrationSettings, IntegrationSettingsPatch, new_integration_settings};
use tempfile::TempDir;

pub const LIVE: &str = "sessions.live";
pub const LIST: &str = "sessions.list";
pub const ATTENTION: &str = "sessions.attention";
pub const MOOD: &str = "sessions.mood";

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        let home = std::env::temp_dir().join(format!("soguem-sessions-home-{}", std::process::id()));
        unsafe {
            std::env::set_var("SOGUEM_HOME", &home);
            std::env::set_var("SOGUEM_CLI_APP_HOME", &home);
        }
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

thread_local! {
    static HOSTS: RefCell<Vec<(Rc<AppHost>, TempDir)>> = const { RefCell::new(Vec::new()) };
    static STORES: RefCell<Vec<Rc<LocalStore>>> = const { RefCell::new(Vec::new()) };
    static AGENT_COUNT: Cell<usize> = const { Cell::new(0) };
}

struct Disconnect;

impl Drop for Disconnect {
    fn drop(&mut self) {
        for store in STORES.take() {
            store.connection.close();
        }
    }
}

pub fn temporary_store() -> Rc<LocalStore> {
    let store = LocalStore::temporary().unwrap();
    STORES.with_borrow_mut(|stores| stores.push(store.clone()));
    store
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    let _disconnect = Disconnect;
    rt::run(async move {
        let result = work.await;
        let made = HOSTS.take();
        for (host, _) in &made {
            host.shutdown().await;
        }
        drop(made);
        result
    })
}

pub fn temp(prefix: &str) -> (TempDir, String) {
    let folder = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
    let path = fs::canonicalize(folder.path()).unwrap().to_str().unwrap().to_owned();
    (folder, path)
}

pub fn at(parts: &[&str]) -> String {
    server_data::sys::join(parts)
}

pub fn make_folder(path: &str) {
    fs::create_dir_all(path).unwrap();
}

struct PortServer(Rc<FakeServer>);

impl HostServer for PortServer {
    fn publish(&self, topic: &str, json: &Rc<str>) {
        self.0.publish(topic, json);
    }

    fn emit(&self, topic: &str, json: &Rc<str>) {
        self.0.emit(topic, json);
    }

    fn register_intent(&self, name: &str, handler: IntentHandler) -> Result<()> {
        self.0.register_intent(name, handler)
    }

    fn register_stream(&self, name: &str, handler: StreamHandler) -> Result<()> {
        self.0.register_stream(name, handler)
    }

    fn register_route(&self, prefix: &str, handler: Handler) -> Result<()> {
        self.0.register_route(prefix, handler)
    }

    fn port(&self) -> Option<u16> {
        Some(7357)
    }

    fn open_remote(&self, options: RemoteListenerOptions) -> Result<Option<Rc<dyn RemoteListener>>> {
        self.0.open_remote(options)
    }
}

pub struct Window(i64);

impl AttachedClient for Window {
    fn pid(&self) -> i64 {
        self.0
    }

    fn spawn_helper(&self, _args: &[String]) -> Result<Rc<dyn HelperProcess>> {
        bail!("헬퍼 없음")
    }
}

struct NoRepository;

impl ProcessRunning for NoRepository {
    fn run(&self, _executable: &str, _args: &[&str], _options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        rt::ready(Ok(ProcessResult { exit_code: 128, stdout: String::new(), stderr: "not a git repository".to_owned(), stdout_bytes: None }))
    }
}

pub fn script<F>(work: impl Fn(Rc<FakeAgent>, FakePromptInput) -> F + 'static) -> PromptScript
where
    F: Future<Output = Result<Option<String>>> + 'static,
{
    Rc::new(move |agent, input| boxed(work(agent, input)))
}

pub fn ended() -> Result<Option<String>> {
    Ok(Some("end_turn".to_owned()))
}

#[derive(Default)]
pub struct AgentPlan {
    pub init: FakeAgentInit,
    pub script: Option<PromptScript>,
    pub replay: Vec<FakeUpdate>,
    pub listed: Vec<Value>,
}

impl AgentPlan {
    pub fn with(init: FakeAgentInit) -> Self {
        AgentPlan { init, ..Default::default() }
    }

    pub fn id(session_id: &str) -> Self {
        Self::with(FakeAgentInit { session_id: Some(session_id.to_owned()), ..Default::default() })
    }

    pub fn configs(options: Vec<Value>) -> Self {
        Self::with(FakeAgentInit { config_options: Some(options), ..Default::default() })
    }

    pub fn scripted(script: PromptScript) -> Self {
        AgentPlan { script: Some(script), ..Default::default() }
    }

    pub fn replaying(updates: Vec<Value>) -> Self {
        Self::default().replay(updates)
    }

    pub fn script(mut self, script: PromptScript) -> Self {
        self.script = Some(script);
        self
    }

    pub fn replay(mut self, updates: Vec<Value>) -> Self {
        self.replay = updates.into_iter().map(FakeUpdate::from).collect();
        self
    }

    pub fn listed(mut self, listed: Vec<Value>) -> Self {
        self.listed = listed;
        self
    }
}

pub fn user_said(text: &str) -> Value {
    value!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": text } })
}

pub fn agent_said(text: &str) -> Value {
    value!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } })
}

type ProbeAgent = Rc<dyn Fn(AgentKind) -> LocalFuture<Result<Option<agent_drivers::AgentOptions>>>>;

#[derive(Default)]
pub struct WorldInit {
    pub store: Option<Rc<LocalStore>>,
    pub unattended: bool,
    pub live_elsewhere: Rc<RefCell<Vec<String>>>,
    pub resolve_executable: Option<Rc<dyn Fn(&str, Option<&str>) -> Option<String>>>,
    pub workspace: Option<String>,
    pub worktrees_root: Option<String>,
    pub session_cap: Option<usize>,
    pub engine_packs: bool,
    pub shell_runner: Option<Rc<dyn ProcessRunning>>,
    pub probe_agent: Option<ProbeAgent>,
    pub prewarm: bool,
}

pub struct World {
    pub server: Rc<FakeServer>,
    pub store: Rc<LocalStore>,
    pub host: Rc<AppHost>,
    pub module: Rc<SessionsModule>,
    pub engine: Rc<SessionEngine>,
    pub agents: Rc<RefCell<Vec<Rc<FakeAgent>>>>,
    pub specs: Rc<RefCell<Vec<AgentSessionSpec>>>,
    pub plans: Rc<RefCell<VecDeque<AgentPlan>>>,
    pub root: String,
    pub workspace: String,
    pub worktrees_root: String,
    pub shell_runs: Rc<Cell<usize>>,
}

pub async fn make_world() -> World {
    make_world_with(WorldInit::default()).await
}

pub async fn make_world_on(store: &Rc<LocalStore>) -> World {
    make_world_with(WorldInit { store: Some(store.clone()), ..Default::default() }).await
}

pub async fn make_world_with(init: WorldInit) -> World {
    let (held, root) = temp("sessions-test-");
    let home = at(&[&root, "home"]);
    let workspace = init.workspace.unwrap_or_else(|| at(&[&root, "ws"]));
    let worktrees_root = init.worktrees_root.unwrap_or_else(|| at(&[&root, "session-worktrees"]));
    for folder in [home.clone(), at(&[&workspace, "alpha"]), at(&[&workspace, "soguem"])] {
        make_folder(&folder);
    }
    fs::write(at(&[&workspace, "note.txt"]), "파일은 목록에 넣지 않는다").unwrap();
    let packs_root = at(&[&workspace, "soguem", "server", "packs"]);
    if init.engine_packs {
        for pack in ENGINE_PACKS {
            make_folder(&at(&[&packs_root, pack]));
        }
    }

    let server = FakeServer::new();
    let store = init.store.unwrap_or_else(temporary_store);
    let repository = at(&[&workspace, "soguem"]);
    let host = AppHost::new(AppHostInit {
        home: Some(home.clone()),
        default_settings: Rc::new(move || {
            new_integration_settings(IntegrationSettingsPatch {
                soguem_repo_path: Some(repository.clone()),
                claude_executable: Some("claude".to_owned()),
                ..Default::default()
            })
        }),
        ..AppHostInit::new(Rc::new(PortServer(server.clone())), store.clone(), move |_| {
            Ok(BaseServices { packs_root: packs_root.clone(), ..Default::default() })
        })
    })
    .unwrap();
    HOSTS.with_borrow_mut(|hosts| hosts.push((host.clone(), held)));
    if !init.unattended {
        host.clients.attach(Rc::new(Window(1)));
    }

    let agents: Rc<RefCell<Vec<Rc<FakeAgent>>>> = Rc::default();
    let specs: Rc<RefCell<Vec<AgentSessionSpec>>> = Rc::default();
    let plans: Rc<RefCell<VecDeque<AgentPlan>>> = Rc::default();
    let shell_runs: Rc<Cell<usize>> = Rc::default();

    let (made, seen, planned) = (agents.clone(), specs.clone(), plans.clone());
    let (counted, shell_home, live_elsewhere) = (shell_runs.clone(), home.clone(), init.live_elsewhere);
    let mut options = SessionEngineOptions {
        resume_delay_ms: Some(0),
        make_connection: Some(Rc::new(move |spec, open| {
            seen.borrow_mut().push(spec.clone());
            let plan = planned.borrow_mut().pop_front().unwrap_or_default();
            AGENT_COUNT.set(AGENT_COUNT.get() + 1);
            let session_id = plan.init.session_id.clone().unwrap_or_else(|| format!("sid-{}", AGENT_COUNT.get()));
            let agent = FakeAgent::new(FakeAgentInit { session_id: Some(session_id), spec: Some(spec.clone()), open: Some(open.clone()), ..plan.init });
            if let Some(script) = plan.script {
                agent.set_script(move |agent, input| script(agent, input));
            }
            agent.replay.replace(plan.replay);
            agent.listed.replace(plan.listed);
            made.borrow_mut().push(agent.clone());
            agent as Rc<dyn AgentConnection>
        })),
        shell: Some(Rc::new(SessionShellContext::with(
            Rc::new(move |_, _, _, _| {
                counted.set(counted.get() + 1);
                rt::ready(None)
            }),
            move || ShellPlan {
                shell: "/bin/zsh".to_owned(),
                environment: [("PATH", "/login/bin"), ("HOME", shell_home.as_str())].map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
            },
            &home,
        ))),
        home: Some(home),
        attention_timing: Some(server_session::AttentionTiming { summary_wait_ms: 150, poll_ms: 10 }),
        session_cap: init.session_cap,
        claims: Some(SessionClaims::new(move |session_id| Ok(live_elsewhere.borrow().iter().any(|live| live == session_id)))),
        runner: Some(Rc::new(NoRepository)),
        agy_workspace: Some(at(&[&root, "agy-workspace"])),
        browser_shim_root: Some(at(&[&root, "browser"])),
        resolve_executable: init.resolve_executable,
        model_probe_delay_ms: init.probe_agent.is_some().then_some(0),
        probe_agent: init.probe_agent,
        publish_interval_ms: Some(1),
        ..Default::default()
    };
    if let Some(runner) = init.shell_runner {
        options.local_tools.runner = Some(runner);
    }
    let engine = server_session::install(&host, options).unwrap();
    let module = install(&host, &engine, SessionsModuleOptions { worktrees_root: Some(worktrees_root.clone()), prewarm: init.prewarm.then_some(0) }).unwrap();
    host.r#use(engine.clone()).unwrap();
    host.r#use(module.clone()).unwrap();
    host.bootstrap().wait().await;
    World { server, store, host, module, engine, agents, specs, plans, root, workspace, worktrees_root, shell_runs }
}

impl World {
    pub fn plan(&self, plan: AgentPlan) {
        self.plans.borrow_mut().push_back(plan);
    }

    pub fn agent(&self, index: usize) -> Rc<FakeAgent> {
        self.agents.borrow()[index].clone()
    }

    pub fn last_agent(&self) -> Rc<FakeAgent> {
        self.agents.borrow().last().unwrap().clone()
    }

    pub fn agent_count(&self) -> usize {
        self.agents.borrow().len()
    }

    pub fn spec(&self, index: usize) -> AgentSessionSpec {
        self.specs.borrow()[index].clone()
    }

    pub fn folder(&self, name: &str) -> String {
        at(&[&self.workspace, name])
    }

    pub fn session(&self, id: &str) -> Rc<LiveSession> {
        self.engine.session(id).unwrap_or_else(|| panic!("no session {id}"))
    }

    pub async fn try_call(&self, name: &str, args: Value) -> Result<Value> {
        self.server.call(name, Some(args)).await
    }

    #[track_caller]
    pub fn call(&self, name: &str, args: Value) -> impl Future<Output = Value> + use<> {
        let from = Location::caller();
        let (name, called) = (name.to_owned(), self.server.call(name, Some(args)));
        async move { called.await.unwrap_or_else(|error| panic!("{name}: {error} ({from})")) }
    }

    pub async fn refused(&self, name: &str, args: Value) -> String {
        match self.try_call(name, args).await {
            Ok(value) => panic!("{name} did not fail: {value}"),
            Err(error) => error.to_string(),
        }
    }

    pub async fn open(&self, args: Value) -> String {
        id_of(&self.call("sessions.open", args).await)
    }

    #[track_caller]
    pub fn submit(&self, id: &str, text: &str) -> impl Future<Output = Value> + use<> {
        self.call("session.submit", value!({ "id": id, "text": text, "images": [] }))
    }

    pub fn events(&self, topic: &str) -> Vec<Value> {
        self.server.emitted().into_iter().filter(|entry| entry.topic == topic).map(|entry| entry.value).collect()
    }

    pub fn composer(&self, id: &str) -> Vec<Value> {
        self.events(&composer_topic(id))
    }

    pub fn notified(&self) -> Vec<Value> {
        self.events("notification")
    }

    pub fn list(&self) -> Value {
        self.server.last(LIST).unwrap_or_default()
    }
}

pub fn attach_window(world: &World) {
    world.host.clients.attach(Rc::new(Window(2)));
}

pub async fn change_settings(world: &World, change: impl FnOnce(&mut IntegrationSettings)) {
    let mut settings = (*world.host.settings()).clone();
    change(&mut settings);
    world.host.save_settings(settings).await.unwrap();
}

pub fn head_topic(id: &str) -> String {
    format!("session:{id}")
}

pub fn items_topic(id: &str) -> String {
    format!("session.items:{id}")
}

pub fn composer_topic(id: &str) -> String {
    format!("session.composer:{id}")
}

pub fn id_of(value: &Value) -> String {
    value["id"].as_str().unwrap_or_else(|| panic!("no id in {value}")).to_owned()
}

pub fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or_else(|| panic!("not text: {value}")).to_owned()
}

pub struct Tab {
    pub id: String,
    pub agent: Rc<FakeAgent>,
}

pub async fn open_tab(world: &World) -> Tab {
    open_tab_in(world, "alpha").await
}

pub async fn open_tab_in(world: &World, name: &str) -> Tab {
    let id = world.open(value!({ "directory": world.folder(name) })).await;
    let agent = world.last_agent();
    booted(world, &id).await;
    Tab { id, agent }
}

pub async fn open_tab_with(world: &World, name: &str, plan: AgentPlan) -> Tab {
    world.plan(plan);
    open_tab_in(world, name).await
}

pub fn agy_model() -> Value {
    value!({
        "id": "model", "name": "Model", "category": "model", "currentValue": "gemini-4-neon",
        "options": [{ "value": "gemini-4-neon", "name": "Gemini 4 Neon" }, { "value": "gemini-3.8-flash", "name": "Gemini 3.8 Flash" }],
    })
}

pub fn config_options(options: &[Value]) -> Vec<agent_drivers::SessionConfigOption> {
    options.iter().map(|option| serde_json::from_value(option.clone()).unwrap()).collect()
}

pub fn observe_agy(world: &World) {
    world.engine.models.observe(AgentKind::Agy, &config_options(&[agy_model()]), &Rc::new(()));
}

pub async fn open_agy_tab(world: &World) -> String {
    world.engine.permission_modes.remember_agent(AgentKind::Agy).unwrap();
    let id = world.open(value!({ "directory": world.folder("alpha") })).await;
    booted(world, &id).await;
    id
}

#[track_caller]
pub fn until(condition: impl Fn() -> bool) -> impl Future<Output = ()> {
    let from = Location::caller();
    async move {
        if let Err(error) = agent_drivers::testing::until(condition).await {
            panic!("{error} ({from})");
        }
    }
}

pub async fn booted(world: &World, id: &str) {
    let session = world.session(id);
    until(|| {
        let status = session.controller.snapshot().status;
        status.session_id.is_some() && status.is_starting != Some(true)
    })
    .await;
    synced(world, id).await;
}

pub async fn synced(world: &World, id: &str) {
    let Some(session) = world.engine.session(id) else { return };
    until(|| session.model().revision == session.controller.snapshot().revision).await;
}

pub async fn turns_done(world: &World, id: &str, agent: &FakeAgent, prompts: usize) {
    let session = world.session(id);
    until(|| agent.prompts.borrow().len() >= prompts && !session.controller.snapshot().status.is_turn_active).await;
    synced(world, id).await;
}

pub async fn talk(world: &World, session_id: &str, text: &str) -> Tab {
    talk_in(world, session_id, text, "alpha").await
}

pub async fn talk_in(world: &World, session_id: &str, text: &str, name: &str) -> Tab {
    let tab = open_tab_with(world, name, AgentPlan::id(session_id)).await;
    world.submit(&tab.id, text).await;
    turns_done(world, &tab.id, &tab.agent, 1).await;
    tab
}

#[derive(Clone)]
pub struct HeldTurns {
    waiting: Rc<RefCell<Vec<Deferred<String>>>>,
    pub script: PromptScript,
}

pub fn held_turns() -> HeldTurns {
    held_turns_for(|_| true)
}

pub fn held_turns_for(holds: impl Fn(&str) -> bool + 'static) -> HeldTurns {
    let waiting: Rc<RefCell<Vec<Deferred<String>>>> = Rc::default();
    let open = waiting.clone();
    let script: PromptScript = Rc::new(move |fake, input| {
        if !holds(&input.text) {
            return rt::ready(ended());
        }
        let before = fake.cancelled.get();
        let turn: Deferred<String> = Deferred::new();
        open.borrow_mut().push(turn.clone());
        let (open, watched) = (open.clone(), turn.clone());
        rt::spawn(async move {
            while !watched.settled() {
                rt::sleep(5).await;
                if fake.cancelled.get() != before && !watched.settled() {
                    open.borrow_mut().retain(|other| !other.same(&watched));
                    watched.resolve("cancelled".to_owned());
                }
            }
        });
        boxed(async move { Ok(Some(turn.wait().await)) })
    });
    HeldTurns { waiting, script }
}

impl HeldTurns {
    pub fn open(&self) -> usize {
        self.waiting.borrow().len()
    }

    pub fn release(&self) {
        self.release_with("end_turn");
    }

    pub fn release_with(&self, stop: &str) {
        if self.open() == 0 {
            return;
        }
        let turn = self.waiting.borrow_mut().remove(0);
        turn.resolve(stop.to_owned());
    }
}

pub fn permission_options() -> Value {
    value!([
        { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
        { "optionId": "reject", "name": "Reject", "kind": "reject_once" },
    ])
}

pub async fn settle() {
    rt::sleep(30).await;
}

pub async fn working() {
    rt::sleep(25).await;
}

pub fn head(world: &World, id: &str) -> Value {
    world.server.last(&head_topic(id)).unwrap_or_default()
}

pub fn live(world: &World) -> Value {
    world.server.last(LIVE).unwrap()
}

pub fn sessions(world: &World) -> Vec<Value> {
    array(&live(world)["sessions"])
}

pub fn array(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

pub fn texts(agent: &FakeAgent) -> Vec<String> {
    agent.prompts.borrow().iter().map(|prompt| prompt.text.clone()).collect()
}

pub fn prompt_text(agent: &FakeAgent, index: usize) -> String {
    agent.prompts.borrow()[index].text.clone()
}

pub fn config_changes(agent: &FakeAgent) -> Vec<(String, String)> {
    agent.config_changes.borrow().iter().map(|change| (change.config_id.clone(), change.value.clone())).collect()
}

pub fn changed(id: &str, value: &str) -> (String, String) {
    (id.to_owned(), value.to_owned())
}

pub fn claude_argv(world: &World, spec: &AgentSessionSpec) -> Vec<String> {
    server_agents(Some(&at(&[&world.root, "agy-workspace"]))).get(AgentKind::Claude).unwrap().command(spec).unwrap().argv
}

pub fn flag_value(argv: &[String], flag: &str) -> Option<String> {
    let index = argv.iter().position(|argument| argument == flag)?;
    argv.get(index + 1).cloned()
}

pub async fn items(world: &World, id: &str) -> Vec<Value> {
    array(&world.call("session.items", value!({ "id": id })).await["items"])
}

pub fn snapshot_items(world: &World, id: &str) -> Vec<Value> {
    world.session(id).controller.snapshot().items.iter().map(json::to_value).collect()
}

pub fn model_items(session: &LiveSession) -> Vec<Value> {
    session.model().items.iter().map(json::to_value).collect()
}

pub fn notice_text(item: &Value) -> &str {
    match item["content"]["kind"].as_str() {
        Some("notice") => item["content"]["notice"]["text"].as_str().unwrap_or_default(),
        _ => "",
    }
}

pub fn has_notice(items: &[Value], kind: &str, holds: impl Fn(&str) -> bool) -> bool {
    items.iter().any(|item| item["content"]["kind"] == "notice" && item["content"]["notice"]["kind"] == kind && holds(notice_text(item)))
}

pub fn shown_users(items: &[Value]) -> Vec<(String, bool)> {
    items.iter().filter(|item| item["content"]["kind"] == "user").map(|item| (text_of(&item["content"]["text"]), item["carried"] == true)).collect()
}

pub fn said(text: &str, carried: bool) -> (String, bool) {
    (text.to_owned(), carried)
}

#[derive(Default)]
pub struct Switch {
    pub draft: Option<&'static str>,
    pub init: FakeAgentInit,
    pub script: Option<PromptScript>,
    pub others: usize,
}

pub async fn switch_to_agy(world: &World, id: &str) -> String {
    switch_to_agy_with(world, id, Switch::default()).await
}

pub async fn switch_to_agy_with(world: &World, id: &str, options: Switch) -> String {
    observe_agy(world);
    let config = options.init.config_options.clone().unwrap_or_else(|| vec![agy_model()]);
    world.plan(AgentPlan { init: FakeAgentInit { config_options: Some(config), ..options.init }, script: options.script, ..Default::default() });
    let known: Vec<Value> = sessions(world).iter().map(|session| session["id"].clone()).collect();
    let mut args = value!({ "id": id, "value": "agy:gemini-4-neon" });
    if let Some(draft) = options.draft {
        args["carry"] = value!({ "draft": draft });
    }
    world.call("session.setModel", args).await;
    let fresh = || sessions(world).into_iter().find(|session| !known.contains(&session["id"]));
    until(|| sessions(world).len() == 1 + options.others && fresh().is_some()).await;
    let next = id_of(&fresh().unwrap());
    booted(world, &next).await;
    next
}

pub fn pick(rows: &Value, fields: &[&str]) -> Value {
    let picked = |row: &Value| {
        let values: Vec<Value> = fields.iter().map(|field| field.split('.').fold(row, |value, part| &value[part]).clone()).collect();
        if let [only] = &values[..] { only.clone() } else { Value::Array(values) }
    };
    Value::Array(rows.as_array().map(|rows| rows.iter().map(picked).collect()).unwrap_or_default())
}

fn mismatch(actual: &Value, expected: &Value, path: &str) -> Option<String> {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected.iter().find_map(|(key, value)| match actual.get(key) {
            Some(found) => mismatch(found, value, &format!("{path}.{key}")),
            None => Some(format!("{path}.{key}: missing, expected {value}")),
        }),
        (Value::Array(actual), Value::Array(expected)) if actual.len() == expected.len() => {
            actual.iter().zip(expected).enumerate().find_map(|(index, (found, value))| mismatch(found, value, &format!("{path}[{index}]")))
        }
        _ => (actual != expected).then(|| format!("{path}: {actual} is not {expected}")),
    }
}

pub fn holds(actual: &Value, expected: &Value) -> bool {
    mismatch(actual, expected, "").is_none()
}

#[track_caller]
pub fn assert_holds(actual: &Value, expected: Value) {
    if let Some(difference) = mismatch(actual, &expected, "") {
        panic!("{difference}\nin {actual}");
    }
}

#[track_caller]
pub fn assert_contains(text: &str, part: &str) {
    assert!(text.contains(part), "{part:?} is not in {text:?}");
}

#[track_caller]
pub fn assert_lacks(text: &str, part: &str) {
    assert!(!text.contains(part), "{part:?} is in {text:?}");
}

#[track_caller]
pub fn assert_starts(text: &str, part: &str) {
    assert!(text.starts_with(part), "{text:?} does not start with {part:?}");
}

#[track_caller]
pub fn assert_ends(text: &str, part: &str) {
    assert!(text.ends_with(part), "{text:?} does not end with {part:?}");
}

pub fn noticed(world: &World, id: &str, text: &str) -> bool {
    snapshot_items(world, id).iter().any(|item| notice_text(item).contains(text))
}

pub fn answering() -> PromptScript {
    script(|fake, input| async move {
        let message = format!("msg-{}", fake.prompts.borrow().len());
        fake.update(&input.session_id, value!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "답" }, "messageId": message }));
        Ok(None)
    })
}

pub fn mcp_names(spec: &AgentSessionSpec) -> Vec<String> {
    spec.mcp_servers.iter().map(|server| server.name.clone()).collect()
}

pub fn user_content(text: &str) -> shared_session::ConversationContent {
    serde_json::from_value(value!({ "kind": "user", "text": text })).unwrap()
}

#[track_caller]
pub fn assert_same_items(actual: &[Rc<shared_session::ConversationItem>], expected: &[Rc<shared_session::ConversationItem>]) {
    assert_eq!(actual.len(), expected.len());
    assert!(actual.iter().zip(expected).all(|(left, right)| Rc::ptr_eq(left, right)));
}

pub fn running(agent: &FakeAgent) -> bool {
    agent.is_running()
}

pub fn gate(world: &World, key: &str, agent: AgentKind, payload: Value) -> Value {
    world.engine.gate(key, agent, &payload).unwrap()
}

pub fn answered_request(plan: impl Fn(&str) -> (&'static str, Value) + 'static, answers: &Rc<RefCell<Vec<Value>>>) -> PromptScript {
    let answers = answers.clone();
    script(move |fake, input| {
        let (answers, (method, request)) = (answers.clone(), plan(&input.session_id));
        async move {
            let answer = fake.request(method, request, None).await?;
            answers.borrow_mut().push(answer);
            Ok(None)
        }
    })
}

pub fn permission_request(session_id: &str, tool_call: Value) -> Value {
    value!({ "sessionId": session_id, "options": permission_options(), "toolCall": tool_call })
}

pub fn asking(answers: &Rc<RefCell<Vec<Value>>>, tool_call: Value) -> PromptScript {
    answered_request(move |session_id| ("session/request_permission", permission_request(session_id, tool_call.clone())), answers)
}
