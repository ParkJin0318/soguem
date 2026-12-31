use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use agent_drivers::{
    AgentConnection, AgentDefinition, AgentErrorCode, AgentKind, AgentSession, AgentSessionInit, AgentSessionSpec, AppToolServer, GateDecision, GateEntry,
    PermissionDecision, PermissionRequest, PermissionWant, PromptInput, SessionClaims, SessionEvent, SessionPolicy, SessionPreferences, SessionUpdate,
    SessionWiring, SessionWiringInput, ToolExtras, agent_error_code, connection_error_text, create_tool_server, option_of, tool_text, tool_with, wire_session,
};
use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture, Timer, ready};
use jskit::{Error, Result, Value, bail, json, re, text};
use serde_json::json;
use server_data::{process_env, server_cli_path, support_directory, sys};
use server_engine::{ExecutableResolver, gate_command_for, server_agents};
use server_host::{A2UI_RENDER_TOOL, A2UIRenderToolInit, a2ui_render_tool};
use server_session::resolve_executable;
use shared_base::{t, tc, to_iso};
use shared_content::genui::a2ui::{A2UISurface, A2UISurfaces, RenderCheck, bound_path, preview_surfaces, read_pointer, write_pointer};
use shared_protocol::{
    OnboardingChatActionArgs, OnboardingChatAvailability, OnboardingChatItem, OnboardingChatProgress, OnboardingChatStatus, OnboardingChatStreamEvent,
    OnboardingChatValue, OnboardingField, OnboardingNoticeTone, OnboardingStreamSurface, OnboardingStreamText, OnboardingSurfaceState, SettingsCheckItem,
    committed_field, onboarding_action, onboarding_catalog, surface_commits,
};
use soguem_tools::SESSION_GATE_ENV;
use zodlite::shape;

use super::checklist::{chat_steps, checklist_count, remaining_lines};
use super::draft::OnboardingDraft;
use super::prompts::{onboarding_action_turn, onboarding_kickoff, onboarding_system_prompt};
use super::scan::{OnboardingScan, draft_summary};

pub type ConnectionFactory = Rc<dyn Fn(&AgentSessionSpec) -> Rc<dyn AgentConnection>>;

fn honors(agent: &dyn AgentDefinition, spec: &AgentSessionSpec) -> Result<bool> {
    match agent.validate(spec) {
        Ok(()) => Ok(true),
        Err(error) if agent_error_code(&error) == Some(AgentErrorCode::Unsupported) => Ok(false),
        Err(error) => Err(error),
    }
}

pub const ONBOARDING_MODEL: &str = "sonnet";

fn onboarding_model(agent: AgentKind) -> Option<&'static str> {
    match agent {
        AgentKind::Claude => Some(ONBOARDING_MODEL),
        AgentKind::Agy | AgentKind::Local => None,
    }
}

fn is_candidate(agent: AgentKind) -> bool {
    match agent {
        AgentKind::Claude | AgentKind::Agy => true,
        AgentKind::Local => false,
    }
}

fn agent_name(agent: AgentKind) -> String {
    match agent {
        AgentKind::Claude => "Claude Code".to_owned(),
        AgentKind::Agy => "Antigravity".to_owned(),
        AgentKind::Local => t!("Local model"),
    }
}

fn login_hint(agent: AgentKind) -> String {
    match agent {
        AgentKind::Claude => t!("You're not signed in to Claude Code. Open claude in Terminal and sign in to set up soguem in a conversation."),
        AgentKind::Agy => t!("You're not signed in to Antigravity. Open agy in Terminal and sign in to set up soguem in a conversation."),
        AgentKind::Local => t!("The local model server isn't ready. Check the local model address and launch command in Settings."),
    }
}

pub fn no_agent_reason() -> String {
    t!("Couldn't find Claude Code or Antigravity. Install one and sign in to set up soguem in a conversation.")
}

fn launch_failed(agent: AgentKind, error: &Error) -> String {
    t!("Couldn't launch {kind}: {error}", kind = agent_name(agent), error = connection_error_text(error))
}

pub const ONBOARDING_MCP_SERVER: &str = "onboarding";
const INSPECT_TOOL: &str = "inspect";

fn qualified(name: &str) -> String {
    format!("mcp__{ONBOARDING_MCP_SERVER}__{name}")
}

fn is_allowed(tool_name: &str) -> bool {
    [A2UI_RENDER_TOOL, INSPECT_TOOL].iter().any(|name| qualified(name) == tool_name)
}

const STREAM_INTERVAL_MS: u64 = 50;
const PROBE_TIMEOUT_MS: u64 = 20_000;
const STDERR_TAIL: i64 = 4_000;

pub fn secret_like(text: &str) -> bool {
    [
        re!(r"(?-u:\b)ATATT[A-Za-z0-9_\-=]{20,}"),
        re!(r"(?-u:\b)figd_[A-Za-z0-9_-]{20,}"),
        re!(r"(?-u:\b)gh[pousr]_[A-Za-z0-9]{30,}"),
        re!(r"(?-u:\b)github_pat_[A-Za-z0-9_]{30,}"),
        re!(r"(?-u:\b)xox[abpsr]-[A-Za-z0-9-]{10,}"),
        re!(r"(?-u:\b)sk-ant-[A-Za-z0-9_-]{20,}"),
        re!(r"(?i)calendar/ical/(?-u:\S)*/private-(?-u:\S)*"),
    ]
    .iter()
    .any(|pattern| pattern.test(text))
}

#[derive(Clone, Debug, PartialEq)]
pub struct OnboardingLaunch {
    pub executable: String,
    pub environment: IndexMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OnboardingLaunchProblem {
    pub problem: String,
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OnboardingLaunchOutcome {
    Launch(OnboardingLaunch),
    Problem(OnboardingLaunchProblem),
}

pub type OnboardingLauncher = Rc<dyn Fn(AgentKind) -> LocalFuture<Result<OnboardingLaunchOutcome>>>;

pub struct OnboardingChatInit {
    pub draft: Rc<OnboardingDraft>,
    pub scan: Rc<dyn Fn() -> LocalFuture<Result<OnboardingScan>>>,
    pub readiness: Rc<dyn Fn() -> Vec<SettingsCheckItem>>,
    pub launch: OnboardingLauncher,
    pub publish: Rc<dyn Fn(OnboardingChatValue)>,
    pub emit: Rc<dyn Fn(OnboardingChatStreamEvent)>,
    pub connection: Option<ConnectionFactory>,
    pub agent: Option<AgentKind>,
    pub observe: Option<Rc<dyn Fn(&SessionEvent)>>,
    pub model: Option<String>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

struct Connected {
    agent: Rc<AgentSession>,
    wiring: Rc<SessionWiring>,
}

struct Session {
    agent: Rc<AgentSession>,
    wiring: Rc<SessionWiring>,
    opened: Cell<bool>,
    in_flight: Cell<bool>,
    queued: RefCell<Vec<String>>,
    closed: Cell<bool>,
}

#[derive(Default)]
struct Streaming {
    text: RefCell<Option<OnboardingStreamText>>,
    tools: RefCell<IndexMap<String, String>>,
    timer: RefCell<Option<Timer>>,
}

thread_local! {
    static KEYS: Cell<u64> = const { Cell::new(0) };
}

fn next_key() -> u64 {
    KEYS.set(KEYS.get() + 1);
    KEYS.get()
}

fn surface_of(entry: &Value) -> Option<&str> {
    let entry = entry.as_object().filter(|entry| !entry.contains_key("createSurface"))?;
    let message = entry.get("updateComponents").or_else(|| entry.get("updateDataModel")).or_else(|| entry.get("deleteSurface"))?;
    message.get("surfaceId")?.as_str()
}

fn permission_decision(request: &PermissionRequest) -> PermissionDecision {
    let want = if is_allowed(&request.tool_name) { PermissionWant::Allow } else { PermissionWant::Reject };
    option_of(&request.options, want)
        .map_or(PermissionDecision::Cancelled, |option| PermissionDecision::Selected { option_id: option.option_id.clone(), feedback: None })
}

pub struct OnboardingChat {
    this: Weak<OnboardingChat>,
    init: OnboardingChatInit,
    availability: RefCell<OnboardingChatAvailability>,
    status: Cell<OnboardingChatStatus>,
    failure: RefCell<Option<String>>,
    items: RefCell<Vec<OnboardingChatItem>>,
    surfaces: RefCell<A2UISurfaces>,
    surface_items: RefCell<IndexMap<String, String>>,
    turn_surface: RefCell<Option<String>>,
    session: RefCell<Option<Rc<Session>>>,
    opening: RefCell<Option<Deferred<Result<()>>>>,
    stream: Streaming,
    sequence: Cell<u64>,
    turn_said: RefCell<String>,
    text_after_tool: Cell<bool>,
    candidates: Vec<Rc<dyn AgentDefinition>>,
    agent: RefCell<Rc<dyn AgentDefinition>>,
}

fn opening_spec(
    definition: &dyn AgentDefinition,
    launch: &OnboardingLaunch,
    env: IndexMap<String, String>,
    wiring: &SessionWiring,
) -> Result<AgentSessionSpec> {
    let base = AgentSessionSpec {
        env,
        mcp_servers: wiring.spec.mcp_servers.clone(),
        gate_command: wiring.spec.gate_command.clone(),
        gate: Some(wiring.spec.gate.clone()),
        system_prompt_append: Some(onboarding_system_prompt(&onboarding_catalog())?),
        no_builtin_tools: true,
        isolated: true,
        ..AgentSessionSpec::new(definition.kind(), sys::homedir(), launch.executable.clone())
    };
    let quiet = AgentSessionSpec { thinking_off: true, ..base.clone() };
    Ok(if honors(definition, &quiet)? { quiet } else { base })
}

impl OnboardingChat {
    pub fn new(init: OnboardingChatInit) -> Rc<Self> {
        let agents = server_agents(None);
        let chosen = |kind: AgentKind| init.agent.map_or_else(|| is_candidate(kind), |only| kind == only);
        let candidates: Vec<Rc<dyn AgentDefinition>> = agents.all().iter().filter(|definition| chosen(definition.kind())).cloned().collect();
        let agent = RefCell::new(candidates[0].clone());
        Rc::new_cyclic(|this| OnboardingChat {
            this: this.clone(),
            init,
            availability: RefCell::new(OnboardingChatAvailability::Checking),
            status: Cell::new(OnboardingChatStatus::Idle),
            failure: RefCell::default(),
            items: RefCell::default(),
            surfaces: RefCell::default(),
            surface_items: RefCell::default(),
            turn_surface: RefCell::default(),
            session: RefCell::default(),
            opening: RefCell::default(),
            stream: Streaming::default(),
            sequence: Cell::new(0),
            turn_said: RefCell::default(),
            text_after_tool: Cell::new(false),
            candidates,
            agent,
        })
    }

    fn rc(&self) -> Rc<Self> {
        self.this.upgrade().expect("a chat lives in its Rc")
    }

    pub fn value(&self) -> OnboardingChatValue {
        let topic = self.init.draft.topic();
        let count = checklist_count(&topic.checklist);
        let availability = match self.availability.borrow().clone() {
            OnboardingChatAvailability::Ready { agent, .. } => OnboardingChatAvailability::Ready { account: tc!("chat", "Signed in"), agent },
            availability => availability,
        };
        let items = self.items.borrow().clone();
        let progress =
            OnboardingChatProgress { modules: topic.draft.modules.len() as _, filled: count.filled, fields: count.fields, steps: chat_steps(&items) };
        OnboardingChatValue { availability, status: self.status.get(), failure: self.failure.borrow().clone(), items, progress }
    }

    pub fn refresh(&self) {
        (self.init.publish)(self.value());
    }

    pub async fn check_availability(&self) -> Result<()> {
        self.availability.replace(OnboardingChatAvailability::Checking);
        self.refresh();
        let (mut problems, mut missing) = (Vec::new(), Vec::new());
        for candidate in &self.candidates {
            let Some(outcome) = self.probe(candidate).await? else {
                self.agent.replace(candidate.clone());
                let agent = Some(agent_name(candidate.kind()));
                self.availability.replace(OnboardingChatAvailability::Ready { account: tc!("chat", "Signed in"), agent });
                self.refresh();
                return Ok(());
            };
            let reasons = if outcome.missing { &mut missing } else { &mut problems };
            reasons.push(outcome.problem);
        }
        let reasons = if !problems.is_empty() {
            problems
        } else if self.candidates.len() > 1 {
            vec![no_agent_reason()]
        } else {
            missing
        };
        let reason = reasons.into_iter().collect::<IndexSet<_>>().into_iter().collect::<Vec<_>>().join(" ");
        self.availability.replace(OnboardingChatAvailability::Unavailable { reason });
        self.refresh();
        Ok(())
    }

    async fn probe(&self, candidate: &Rc<dyn AgentDefinition>) -> Result<Option<OnboardingLaunchProblem>> {
        let kind = candidate.kind();
        let launch = match (self.init.launch)(kind).await? {
            OnboardingLaunchOutcome::Launch(launch) => launch,
            OnboardingLaunchOutcome::Problem(problem) => return Ok(Some(problem)),
        };
        let key = format!("onboarding-probe-{}", next_key());
        let result = match self.connect(candidate, &launch, &key, Vec::new(), None, false) {
            Ok(probe) => {
                let opened = with_timeout(probe.agent.opened(), PROBE_TIMEOUT_MS).await;
                if opened.is_ok() {
                    probe.agent.dismiss().await;
                }
                probe.agent.terminate_now();
                probe.wiring.release();
                opened
            }
            Err(error) => Err(error),
        };
        Ok(result.err().map(|error| {
            let signed_out = agent_error_code(&error) == Some(AgentErrorCode::AuthRequired);
            OnboardingLaunchProblem { problem: if signed_out { login_hint(kind) } else { launch_failed(kind, &error) }, missing: false }
        }))
    }

    pub fn start(&self) -> Deferred<Result<()>> {
        if let Some(opening) = self.opening.borrow().as_ref() {
            return opening.clone();
        }
        let opening = Deferred::new();
        self.opening.replace(Some(opening.clone()));
        let this = self.rc();
        let finished = opening.clone();
        rt::spawn(async move {
            let result = rt::caught(this.open()).await.flatten();
            this.opening.take();
            finished.resolve(result);
        });
        opening
    }

    async fn open(&self) -> Result<()> {
        if !matches!(*self.availability.borrow(), OnboardingChatAvailability::Ready { .. }) {
            bail!("{}", t!("Setup by conversation isn't available on this Mac. Continue with the form."));
        }
        if self.session.borrow().is_some() {
            if self.status.get() != OnboardingChatStatus::Failed {
                return Ok(());
            }
            self.close_session(true);
        }
        let definition = self.agent.borrow().clone();
        let kind = definition.kind();
        let launch = match (self.init.launch)(kind).await? {
            OnboardingLaunchOutcome::Launch(launch) => launch,
            OnboardingLaunchOutcome::Problem(problem) => bail!("{}", problem.problem),
        };
        self.failure.take();
        self.close_open_surfaces();
        self.surfaces.take();
        self.surface_items.take();
        if !self.items.borrow().is_empty() {
            let id = self.next_id();
            self.push(OnboardingChatItem::Notice { id, text: t!("Starting a new conversation."), tone: OnboardingNoticeTone::Info });
        }
        self.status.set(OnboardingChatStatus::Thinking);
        self.refresh();

        let scan = (self.init.scan)().await.ok();
        let key = format!("onboarding-{}", next_key());
        let model = self.init.model.clone().or_else(|| onboarding_model(kind).map(str::to_owned));
        let session = match self.connect(&definition, &launch, &key, vec![self.tools()], model, true) {
            Ok(Connected { agent, wiring }) => {
                Rc::new(Session { agent, wiring, opened: Cell::new(false), in_flight: Cell::new(false), queued: RefCell::default(), closed: Cell::new(false) })
            }
            Err(error) => {
                self.fail(launch_failed(kind, &error), true);
                return Ok(());
            }
        };
        self.session.replace(Some(session.clone()));
        if let Err(error) = session.agent.opened().await {
            self.fail(launch_failed(kind, &error), true);
            return Ok(());
        }
        session.opened.set(true);
        let scan = scan.map_or_else(|| json!({ "machine": [] }), |scan| json::to_value(&scan));
        let kickoff = onboarding_kickoff(&scan, &self.summary(), &self.remaining())?;
        self.turn(&session, kickoff);
        Ok(())
    }

    pub fn send(&self, text: &str) -> Result<()> {
        let trimmed = text::trim(text);
        if trimmed.is_empty() {
            return Ok(());
        }
        if secret_like(trimmed) {
            bail!("{}", t!("Text that looks like a token or a private URL isn't sent to the conversation. Enter the ICS URL in its field."));
        }
        let session = self.live_session()?;
        let id = self.next_id();
        self.push(OnboardingChatItem::Human { id, text: trimmed.to_owned() });
        self.turn(&session, trimmed.to_owned());
        self.refresh();
        Ok(())
    }

    pub fn action(&self, args: &OnboardingChatActionArgs) -> Result<()> {
        let session = self.live_session()?;
        let surface = self.surfaces.borrow().get(&args.surface_id).cloned();
        let open = self.surface_item(&args.surface_id).filter(|(_, state)| *state == OnboardingSurfaceState::Open);
        let (Some((item_id, _)), Some(surface)) = (open, surface) else { bail!("{}", t!("This screen was already answered or closed.")) };
        let catalog = onboarding_catalog();
        let at = to_iso(self.init.now.as_ref().map_or_else(jskit::time::now_ms, |now| now()));
        let Some(action) = onboarding_action(&catalog, &surface, &args.component_id, &args.data_model, &at) else {
            bail!("{}", t!("This control can't be pressed."));
        };
        let changes = self.init.draft.commit(&surface_commits(&surface, &args.data_model))?;
        let component = surface.components.get(&args.component_id);
        let label = component.and_then(|component| component.prop("label")).and_then(Value::as_str).unwrap_or(&action.name).to_owned();
        let answered = A2UISurface { data_model: args.data_model.clone(), ..surface };
        self.replace_surface(&item_id, Some(answered), OnboardingSurfaceState::Answered);
        let id = self.next_id();
        self.push(OnboardingChatItem::Action { id, label: label.clone(), changes: changes.clone() });
        let turn = onboarding_action_turn(&label, &action, &changes, &self.summary(), &self.remaining())?;
        self.turn(&session, turn);
        self.refresh();
        Ok(())
    }

    pub fn stop(&self) {
        let session = self.session.borrow().clone();
        if let Some(session) = session.filter(|session| session.opened.get()) {
            session.agent.cancel();
        }
    }

    pub fn shutdown(&self) {
        self.close_session(true);
    }

    fn is_current(&self, session: &Rc<Session>) -> bool {
        self.session.borrow().as_ref().is_some_and(|current| Rc::ptr_eq(current, session))
    }

    fn turn(&self, session: &Rc<Session>, text: String) {
        self.status.set(OnboardingChatStatus::Thinking);
        if session.in_flight.get() {
            session.queued.borrow_mut().push(text);
            return;
        }
        session.in_flight.set(true);
        self.turn_surface.take();
        self.turn_said.take();
        self.text_after_tool.set(false);
        if !session.opened.get() {
            return;
        }
        let answered = session.agent.prompt(PromptInput::text(text));
        let this = self.rc();
        let session = session.clone();
        rt::spawn(async move {
            let result = answered.await;
            if !this.is_current(&session) {
                return;
            }
            match result {
                Ok(result) => this.turn_ended(&session, &result.stop_reason),
                Err(error) if !session.closed.get() => this.fail(connection_error_text(&error), false),
                Err(_) => {}
            }
        });
    }

    fn summary(&self) -> serde_json::Map<String, Value> {
        let topic = self.init.draft.topic();
        draft_summary(&topic.draft, &(self.init.readiness)(), &topic.checklist)
    }

    fn remaining(&self) -> Vec<String> {
        remaining_lines(&self.init.draft.topic().checklist, &(self.init.readiness)())
    }

    fn with_draft_values(&self, surface: A2UISurface) -> A2UISurface {
        let draft = self.init.draft.draft();
        let mut data_model = surface.data_model.clone();
        for component in surface.components.values().filter(|component| component.component != "SecretField") {
            let (Some(field), Some(path)) = (committed_field(component), bound_path(component)) else { continue };
            if read_pointer(&data_model, path).is_some() {
                continue;
            }
            let value = match field {
                OnboardingField::Modules => json!(draft.modules),
                OnboardingField::Theme => json!({ "mode": draft.theme.mode }),
                OnboardingField::ClaudeExecutable => json!(draft.claude_executable),
                OnboardingField::AgyExecutable => json!(draft.agy_executable),
                OnboardingField::VaultPath => json!(draft.vault_path),
                OnboardingField::SoguemRepoPath => json!(draft.soguem_repo_path),
                OnboardingField::CalendarIcsUrl => json!(draft.calendar_ics_url),
            };
            data_model = write_pointer(&data_model, path, Some(value));
        }
        A2UISurface { data_model, ..surface }
    }

    fn connect(
        &self,
        definition: &Rc<dyn AgentDefinition>,
        launch: &OnboardingLaunch,
        key: &str,
        servers: Vec<AppToolServer>,
        model: Option<String>,
        receives: bool,
    ) -> Result<Connected> {
        let cli = server_cli_path(None);
        let mut env = process_env();
        env.extend(launch.environment.clone());
        env.insert("ENABLE_CLAUDEAI_MCP_SERVERS".to_owned(), "false".to_owned());
        env.insert("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS".to_owned(), "1".to_owned());
        env.insert("SOGUEM_CLI_APP_HOME".to_owned(), support_directory());
        env.insert(SESSION_GATE_ENV.to_owned(), key.to_owned());
        if launch.environment.get("SOGUEM_CLI_BIN").is_none_or(String::is_empty) && sys::exists(&cli) {
            env.insert("SOGUEM_CLI_BIN".to_owned(), cli);
        }
        let resolve: ExecutableResolver = Rc::new(resolve_executable);
        let judge =
            GateEntry::new(|call| (!is_allowed(&call.tool_name)).then(|| GateDecision::deny("온보딩 대화에는 이 도구가 없습니다. render 로 화면을 띄웁니다.")));
        let wiring =
            wire_session(SessionWiringInput { servers, gate_command: Some(gate_command_for(&env, Some(&resolve))), ..SessionWiringInput::new(key, judge) });
        let connected =
            opening_spec(definition.as_ref(), launch, env, &wiring).and_then(|spec| self.connected(definition, spec, key, &wiring, model, receives));
        if connected.is_err() {
            wiring.release();
        }
        Ok(Connected { agent: connected?, wiring })
    }

    fn connected(
        &self,
        definition: &Rc<dyn AgentDefinition>,
        spec: AgentSessionSpec,
        key: &str,
        wiring: &Rc<SessionWiring>,
        model: Option<String>,
        receives: bool,
    ) -> Result<Rc<AgentSession>> {
        let connection = self.init.connection.as_ref().map(|connection| connection(&spec));
        let agent = AgentSession::new(AgentSessionInit {
            preferences: model.map(|model| SessionPreferences { model: Some(model), ..SessionPreferences::default() }),
            policy: SessionPolicy {
                permission: Some(Rc::new(|request| ready(Ok(permission_decision(&request))))),
                elicitation: Some(Rc::new(|_| ready(Ok(json!({ "action": "decline" }))))),
            },
            claims: Some(SessionClaims::new(|_| Ok(false))),
            connection,
            ..AgentSessionInit::new(key, definition.clone(), spec)
        });
        if let Some(observe) = self.init.observe.clone() {
            agent.listen(move |event| observe(event));
        }
        let this = self.this.clone();
        let released = wiring.clone();
        let key = key.to_owned();
        agent.listen(move |event| match event {
            SessionEvent::Update { update } if receives => {
                if let Some(this) = this.upgrade() {
                    this.receive(update);
                }
            }
            SessionEvent::Exited { stderr_tail, .. } => {
                released.release();
                if let Some(this) = this.upgrade() {
                    this.exited(&key, text::slice_from(stderr_tail, -STDERR_TAIL));
                }
            }
            _ => {}
        });
        agent.start()?;
        Ok(agent)
    }

    fn exited(&self, key: &str, stderr: &str) {
        let session = self.session.borrow().clone();
        if session.is_none_or(|session| session.agent.id != key || session.closed.get()) {
            return;
        }
        let stderr = text::trim(stderr);
        let reason = match stderr.rsplit('\n').next().filter(|_| !stderr.is_empty()) {
            Some(last) => t!("The conversation ended: {last}", last = last),
            None => t!("The conversation ended."),
        };
        self.fail(reason, true);
    }

    fn tools(&self) -> AppToolServer {
        let (surfaces, guard, accept, settled, inspect) = (self.rc(), self.rc(), self.rc(), self.rc(), self.rc());
        let render = a2ui_render_tool(A2UIRenderToolInit {
            catalog: Rc::new(onboarding_catalog),
            surfaces: Rc::new(move || surfaces.surfaces.borrow().clone()),
            guard: Some(Rc::new(move |raw| guard.guard(raw))),
            accept: Rc::new(move |result| ready(Ok(accept.accept(result)))),
            settled: Some(Rc::new(move || settled.clear_preview())),
        });
        let extras = ToolExtras { always_load: true, ..ToolExtras::default() };
        let description = "지금 초안과 이 맥의 점검(준비 상태)을 다시 읽는다. 설치 뒤에 부른다.";
        let inspect = tool_with(INSPECT_TOOL, description, shape! {}, extras, move |_: Value| {
            let this = inspect.clone();
            async move {
                let scan = (this.init.scan)().await.ok();
                Ok(tool_text(json::stringify(&json!({ "scan": scan, "draft": this.summary(), "remaining": this.remaining() }))))
            }
        });
        create_tool_server(ONBOARDING_MCP_SERVER, vec![render, inspect])
    }

    fn guard(&self, raw: &[Value]) -> Vec<String> {
        let answered = |id: &&str| self.surface_item(id).is_some_and(|(_, state)| state != OnboardingSurfaceState::Open);
        raw.iter().filter_map(surface_of).filter(answered).map(|id| format!("화면 {id} 는 이미 답했거나 닫혔습니다. 새 surfaceId 로 엽니다")).collect()
    }

    fn accept(&self, result: RenderCheck) -> String {
        let mut surfaces = result.surfaces;
        for id in &result.touched {
            if let Some(surface) = surfaces.get_mut(id) {
                *surface = self.with_draft_values(surface.clone());
            }
        }
        self.surfaces.replace(surfaces.clone());
        for id in &result.deleted {
            if let Some((item_id, OnboardingSurfaceState::Open)) = self.surface_item(id) {
                self.replace_surface(&item_id, None, OnboardingSurfaceState::Closed);
            }
        }
        for id in &result.touched {
            let Some(surface) = surfaces.get(id).cloned() else { continue };
            if let Some((item_id, state)) = self.surface_item(id) {
                self.replace_surface(&item_id, Some(surface), state);
                continue;
            }
            self.close_open_surfaces();
            let fresh = self.next_id();
            self.surface_items.borrow_mut().insert(id.clone(), fresh.clone());
            self.turn_surface.borrow_mut().get_or_insert_with(|| fresh.clone());
            self.push(OnboardingChatItem::Surface { id: fresh, surface, state: OnboardingSurfaceState::Open });
        }
        self.refresh();
        format!("화면 {} 를 띄웠습니다. 사람이 단추를 누르면 그 사건이 다음 메시지로 옵니다. 더 쓰지 않고 이 턴을 끝냅니다.", result.touched.join(", "))
    }

    fn receive(&self, update: &SessionUpdate) {
        match update {
            SessionUpdate::AgentText { text, parent_tool_use_id: None, .. } => {
                let apart = self.text_after_tool.replace(false) && re!(r"\S$").test(&self.turn_said.borrow()) && re!(r"^\S").test(text);
                let chunk = if apart { format!("\n\n{text}") } else { text.clone() };
                self.turn_said.borrow_mut().push_str(&chunk);
                self.stream
                    .text
                    .borrow_mut()
                    .get_or_insert_with(|| OnboardingStreamText { id: format!("stream-{}", self.sequence.get() + 1), text: String::new() })
                    .text
                    .push_str(&chunk);
                self.schedule();
            }
            SessionUpdate::ToolCall { update, .. } => {
                if update.parent_tool_use_id.is_none() {
                    self.text_after_tool.set(true);
                }
                let id = &update.tool_call_id;
                let known = self.stream.tools.borrow().contains_key(id);
                if !known && update.name.as_deref() != Some(&qualified(A2UI_RENDER_TOOL)) {
                    return;
                }
                match update.raw_input.as_ref().filter(|input| !input.is_null()) {
                    Some(input) => {
                        self.stream.tools.borrow_mut().insert(id.clone(), json::stringify(input));
                    }
                    None if !known => {
                        self.stream.tools.borrow_mut().insert(id.clone(), String::new());
                    }
                    None => {}
                }
                self.schedule();
            }
            _ => {}
        }
    }

    fn turn_ended(&self, session: &Rc<Session>, stop_reason: &str) {
        let said = self.turn_said.take();
        let said = text::trim(&said);
        if !said.is_empty() {
            let item = OnboardingChatItem::Agent { id: self.next_id(), text: said.to_owned() };
            let mut items = self.items.borrow_mut();
            let turn_surface = self.turn_surface.borrow();
            let at = turn_surface.as_ref().and_then(|id| items.iter().position(|each| each.id() == id)).unwrap_or(items.len());
            items.insert(at, item);
        }
        self.stream.text.take();
        self.stream.tools.take();
        self.flush();
        if stop_reason == "refusal" {
            self.fail(t!("Couldn't respond."), false);
            return;
        }
        session.in_flight.set(false);
        let next = {
            let mut queued = session.queued.borrow_mut();
            (!queued.is_empty()).then(|| queued.remove(0))
        };
        match next {
            Some(next) => self.turn(session, next),
            None => self.status.set(OnboardingChatStatus::Waiting),
        }
        self.refresh();
    }

    fn schedule(&self) {
        if self.stream.timer.borrow().is_some() {
            return;
        }
        let this = self.this.clone();
        let timer = rt::set_timeout(STREAM_INTERVAL_MS, move || {
            if let Some(this) = this.upgrade() {
                this.stream.timer.take();
                this.flush();
            }
        });
        self.stream.timer.replace(Some(timer));
    }

    fn flush(&self) {
        let text = self.stream.text.borrow().clone().filter(|stream| !text::trim(&stream.text).is_empty());
        let call = self.stream.tools.borrow().last().map(|(id, json)| (id.clone(), json.clone()));
        let surface = call.and_then(|(id, json)| {
            let surface = preview_surfaces(&self.surfaces.borrow(), &json).pop()?;
            Some(OnboardingStreamSurface { id, surface })
        });
        (self.init.emit)(OnboardingChatStreamEvent { text, surface });
    }

    fn clear_preview(&self) {
        self.stream.tools.take();
        self.flush();
    }

    fn close_open_surfaces(&self) {
        for item in self.items.borrow_mut().iter_mut() {
            if let OnboardingChatItem::Surface { state, .. } = item
                && *state == OnboardingSurfaceState::Open
            {
                *state = OnboardingSurfaceState::Closed;
            }
        }
    }

    fn live_session(&self) -> Result<Rc<Session>> {
        match self.session.borrow().clone() {
            Some(session) if self.status.get() != OnboardingChatStatus::Failed => Ok(session),
            _ => bail!("{}", t!("The conversation isn't open. Click [Try again].")),
        }
    }

    fn fail(&self, reason: String, close: bool) {
        self.failure.replace(Some(reason));
        self.status.set(OnboardingChatStatus::Failed);
        if let Some(session) = self.session.borrow().as_ref() {
            session.in_flight.set(false);
            session.queued.take();
        }
        if close {
            self.close_session(false);
        }
        self.stream.text.take();
        self.stream.tools.take();
        self.flush();
        self.refresh();
    }

    fn close_session(&self, forget: bool) {
        let Some(session) = self.session.borrow().clone() else { return };
        if forget {
            self.session.take();
        }
        session.closed.set(true);
        let dismissed = session.agent.dismiss();
        rt::spawn(async move {
            let _ = rt::caught(dismissed).await;
            session.wiring.release();
        });
    }

    fn push(&self, item: OnboardingChatItem) {
        self.items.borrow_mut().push(item);
    }

    fn surface_item(&self, surface_id: &str) -> Option<(String, OnboardingSurfaceState)> {
        let item_id = self.surface_items.borrow().get(surface_id).cloned()?;
        self.items.borrow().iter().find_map(|item| match item {
            OnboardingChatItem::Surface { id, state, .. } if *id == item_id => Some((id.clone(), *state)),
            _ => None,
        })
    }

    fn replace_surface(&self, item_id: &str, next: Option<A2UISurface>, next_state: OnboardingSurfaceState) {
        for item in self.items.borrow_mut().iter_mut() {
            if let OnboardingChatItem::Surface { id, surface, state } = item
                && id == item_id
            {
                *state = next_state;
                if let Some(next) = &next {
                    *surface = next.clone();
                }
            }
        }
    }

    fn next_id(&self) -> String {
        self.sequence.set(self.sequence.get() + 1);
        format!("item-{}", self.sequence.get())
    }
}

async fn with_timeout<T>(task: LocalFuture<Result<T>>, ms: u64) -> Result<T> {
    rt::within(ms, task).await.unwrap_or_else(|| Err(Error::msg(t!("No response"))))
}
