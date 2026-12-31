use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use agent_drivers::{
    AgentConnection, AgentDefinition, AgentKind, AgentOptions, AgentRoots, AgentRunPlan, AgentRunRequest, AgentRunResult, AgentRunner, AgentSessionSpec,
    Agents, AnnouncedCheck, BareConnect, BareInput, BareSpec, Env, GateCall, GateEntry, GateHooks, HistoryLatest, HistorySearch, McpHttpEndpoints,
    ModelCatalog, ModelCatalogInit, OptionsProbe, SessionClaims, SessionClose, SessionOpen, SessionPreferences, SessionWiringInput, agent_label,
    canonical_mode_id, config_by_category, probe_agent_options, probe_plan_usage, wire_session,
};
use futures::future::join_all;
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, Deferred, Listeners, LocalFuture, Unsubscribe, boxed, ready};
use jskit::{Result, bail, err, json, text, time};
use serde_json::{Value, json};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, TerminalSeams, run_in_terminal, server_cli_path, support_directory, sys};
use server_engine::{
    ExecutableResolver, FileMention, FileMentionIndex, HeadlessRunnerOptions, agent_executables_key, executable_setting, follow_local_model_url,
    gate_command_for, headless_runner, server_agents,
};
use server_host::{AppHost, AppModule, BaseServices, ClientRegistry, Parts, SessionAttentionNotice};
use shared_base::{error_message, new_id, t};
use shared_protocol::{
    ComposerInjection, LiveSessionSummary, LiveSessionsState, SESSIONS_ATTENTION_TOPIC, SESSIONS_INPUT_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_MOOD_TOPIC,
    SessionCloseConfirmation, SessionCloseReply, SessionHead, SessionItemsPatch, SessionMentionCandidate, SessionTranscript, session_changes_topic,
    session_composer_topic, session_items_topic, session_topic,
};
use shared_session::{
    AttachedSnippet, CardSection, CommandCard, ConversationContent, EarlierSession, LiveSessionPhase, ModelRef, Notice, NoticeKind, PendingInteraction,
    PlanUsage, RewindPoint, RewindPreview, RewindScope, SESSION_MODE, SessionCardName, SessionHistoryEntry, SessionModelMenu, SessionPanel, SessionPanelName,
    SessionPanelResult, SessionSearchHit, SessionSearchResult, TURN_MCP_SERVER, TURN_SYSTEM_PROMPT, TerminalLaunchTarget, TerminalLaunchTargetKind,
    ToolCallState, UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME, mcp_approval_request_id, new_conversation_item, parse_model_key, phase_display_name,
    preview_topic, running_background_count,
};
use soguem_tools::{SERVER_SESSION_ENV, SESSION_GATE_ENV};

use crate::attention::{SessionAttention, SessionAttentionInit};
use crate::attention_request::attention_request;
use crate::auto_continue::{AutomaticPrompt, InterruptedTurn, QUIT_RESUME, SleepWatch, SleepWatchInit, SleepWatchTarget, pick_interrupted};
use crate::browser_shim::{BrowserShim, BrowserShimInit};
use crate::cards::{CardContext, card_title, pending_card, plan_section, session_card};
use crate::changes::{SessionChanges, SessionChangesInit};
use crate::checkpoints::SessionCheckpoints;
use crate::desktop_parity::thinking_display;
use crate::extensions::{SessionContribution, SessionExtension, SessionExtensionContext, merge_contributions, run_gates};
use crate::input_preferences::{read_input_preferences, watch_input_preferences};
use crate::intents::register_session_intents;
use crate::live_session::{LiveSession, LiveSessionInit, LiveSessionRequest, LiveSessionSink, SessionModels};
use crate::live_session_controller::{AgentSessionStart, CarriedConversation, CliOutput, LiveSessionController, LiveSessionControllerInit};
use crate::local_commands::{LocalCommandTools, OpenTerminal, ResolveCommand, SessionEnvironment};
use crate::mcp_approval::pending_project_mcp_servers;
use crate::model_menu::{ModelMenuInput, session_model_menu};
use crate::mood::{session_indicator, session_mood};
use crate::packs::{engine_pack_directories, is_pack_off};
use crate::panels::{PanelContext, ReadLocalUsage, ReadPlanUsage, session_panel, session_panel_action};
use crate::peer_transcript::peer_mention_snippet;
use crate::permission_memory::{AgentConfigMemory, PermissionModeMemory};
use crate::preview::{PreviewSeams, PreviewService, PreviewServiceInit};
use crate::preview_tools::{preview_allowed_tools, preview_mcp_server, preview_system_prompt};
use crate::prompt_history::PromptHistory;
use crate::send_gate::send_gate;
use crate::session_times::{SessionActivity, SessionTimes, default_session_cap, sessions_over_cap};
use crate::shell_environment::{SessionShellContext, resolve_executable as real_resolve_executable};
use crate::turn_tools::turn_mcp_server;

pub const SESSION_ENGINE: &str = "sessionEngine";

const TRANSCRIPT_CACHE_MS: i64 = 120_000;
const TRANSCRIPT_CACHE_SIZE: usize = 4;
const TRANSCRIPT_TIMEOUT_MS: i64 = 60_000;
const TRANSCRIPT_POLL_MS: u64 = 20;
const RESUME_DELAY_MS: u64 = 1_500;
const MODEL_PROBE_DELAY_MS: u64 = 3_000;
const SHUTDOWN_DISCARD_MS: u64 = 1_000;
const SEARCH_LIMIT: usize = 40;
const CLI_TIMEOUT_SECONDS: f64 = 30.0;

#[derive(Clone)]
pub struct SessionLaunch {
    pub agent: AgentKind,
    pub open: Option<SessionOpen>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub worker_of: Option<String>,
    pub earlier: Vec<EarlierSession>,
    pub carried: Option<CarriedConversation>,
}

impl SessionLaunch {
    pub fn new(agent: AgentKind) -> Self {
        SessionLaunch { agent, open: None, mode: None, model: None, worker_of: None, earlier: Vec::new(), carried: None }
    }
}

#[derive(Clone)]
pub struct CreateSession {
    pub target: TerminalLaunchTarget,
    pub launch: SessionLaunch,
    pub spare: bool,
}

impl CreateSession {
    pub fn new(target: TerminalLaunchTarget, launch: SessionLaunch) -> Self {
        CreateSession { target, launch, spare: false }
    }
}

#[derive(Clone, Default)]
pub struct SleepWatchOptions {
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub tick_ms: Option<i64>,
    pub gap_ms: Option<i64>,
    pub grace_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug)]
pub struct AttentionTiming {
    pub summary_wait_ms: i64,
    pub poll_ms: u64,
}

#[derive(Clone, Default)]
pub struct PreviewOptions {
    pub seams: Option<Rc<dyn PreviewSeams>>,
    pub ready_timeout_ms: Option<i64>,
}

#[derive(Clone, Default)]
pub struct LocalToolOptions {
    pub home: Option<String>,
    pub runner: Option<Rc<dyn ProcessRunning>>,
    pub environment: Option<SessionEnvironment>,
    pub open_terminal: Option<OpenTerminal>,
    pub resolve: Option<ResolveCommand>,
}

#[derive(Clone, Default)]
pub struct SessionEngineOptions {
    pub make_connection: Option<BareConnect>,
    pub resume_delay_ms: Option<u64>,
    pub model_probe_delay_ms: Option<u64>,
    pub sleep_watch: SleepWatchOptions,
    pub attention_timing: Option<AttentionTiming>,
    pub session_cap: Option<usize>,
    pub preview: PreviewOptions,
    pub browser_shim_root: Option<String>,
    pub shell: Option<Rc<SessionShellContext>>,
    pub home: Option<String>,
    pub claims: Option<Rc<SessionClaims>>,
    pub file_index: Option<Rc<FileMentionIndex>>,
    pub resolve_executable: Option<ExecutableResolver>,
    pub publish_interval_ms: Option<u64>,
    pub runner: Option<Rc<dyn ProcessRunning>>,
    pub changes_debounce_ms: Option<u64>,
    pub local_tools: LocalToolOptions,
    pub agy_workspace: Option<String>,
    pub probe_models: bool,
    pub probe_agent: Option<OptionsProbe>,
    pub models_changed: Option<Rc<dyn Fn()>>,
}

#[derive(Clone, Debug)]
pub struct TranscriptInput {
    pub session_id: String,
    pub cwd: String,
    pub agent: AgentKind,
    pub title: Option<String>,
    pub earlier: Vec<EarlierSession>,
}

#[derive(Clone, Debug)]
pub struct ConsultInput {
    pub agent: AgentKind,
    pub model: Option<String>,
    pub prompt: String,
    pub system_prompt: String,
    pub timeout_seconds: f64,
}

pub trait SessionSource {
    fn sessions(&self) -> Vec<Rc<LiveSession>>;

    fn request(&self, session: &Rc<LiveSession>, request: LiveSessionRequest);

    fn close(&self, session: &Rc<LiveSession>, discard_worktree: bool) -> Result<()>;

    fn close_confirmation(&self, _session: &Rc<LiveSession>) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(None))
    }

    fn before_shutdown(&self) -> Vec<Rc<LiveSession>> {
        Vec::new()
    }

    fn interrupted_turns(&self) -> LocalFuture<Result<Vec<InterruptedTurn>>> {
        ready(Ok(Vec::new()))
    }

    fn outstanding(&self, _session: &Rc<LiveSession>) -> i64 {
        0
    }
}

pub trait SessionExtensionHost {
    fn extend(&self, extension: Rc<dyn SessionExtension>);

    fn unextend(&self, name: &str);
}

#[derive(Clone)]
pub struct PhaseChange {
    pub session: Rc<LiveSession>,
    pub head: Rc<SessionHead>,
    pub previous: LiveSessionPhase,
}

#[derive(Clone, Debug, Default)]
pub struct LiveExtras {
    pub focused_session_id: Option<String>,
    pub launch_targets: Option<Vec<TerminalLaunchTarget>>,
    pub launch_targets_title: Option<String>,
    pub dormant: Option<Vec<SessionSearchHit>>,
    pub archived: Option<Vec<SessionSearchHit>>,
}

type Reading = Deferred<Result<SessionTranscript>>;

struct CachedTranscript {
    at: i64,
    reading: Reading,
}

pub struct SessionEngine {
    me: Weak<SessionEngine>,
    host: Rc<AppHost>,
    closed: Cell<bool>,
    resumed_at_launch: Cell<bool>,
    probed_executables: RefCell<Option<String>>,
    resume_delay_ms: u64,
    model_probe_delay_ms: u64,
    pub sleep_watch: Rc<SleepWatch>,
    sources: RefCell<Vec<Rc<dyn SessionSource>>>,
    extensions: RefCell<IndexMap<String, Rc<dyn SessionExtension>>>,
    engine_packs: RefCell<Vec<String>>,
    packs_root: RefCell<Option<String>>,
    live_extras: RefCell<Option<Rc<dyn Fn() -> LiveExtras>>>,
    runner: Rc<dyn ProcessRunning>,
    make_connection: Option<BareConnect>,
    shell: Rc<SessionShellContext>,
    pub home: String,
    claims: Option<Rc<SessionClaims>>,
    file_index: Rc<FileMentionIndex>,
    publish_interval_ms: Option<u64>,
    resolve_executable: ExecutableResolver,
    local_tools: LocalCommandTools,
    prompt_history: Rc<PromptHistory>,
    pub permission_modes: Rc<PermissionModeMemory>,
    mcp: Rc<McpHttpEndpoints>,
    pub agents: Rc<Agents>,
    pub models: Rc<ModelCatalog>,
    probes_models: bool,
    pub changes: Rc<SessionChanges>,
    pub checkpoints: Rc<SessionCheckpoints>,
    last_phase: RefCell<IndexMap<String, LiveSessionPhase>>,
    pub attention: Rc<SessionAttention>,
    times: SessionTimes,
    session_cap: usize,
    pub previews: Rc<PreviewService>,
    browser_shim: Rc<BrowserShim>,
    stop_watching_input: RefCell<Option<Unsubscribe>>,
    transcripts: RefCell<IndexMap<String, CachedTranscript>>,
    spares: RefCell<IndexSet<String>>,
    phase_listeners: Listeners<PhaseChange>,
}

pub fn install(host: &Rc<AppHost>, options: SessionEngineOptions) -> Result<Rc<SessionEngine>> {
    let engine = SessionEngine::new(host, options);
    register_session_intents(host, &engine)?;
    Ok(engine)
}

fn same_kind(lhs: LiveSessionPhase, rhs: LiveSessionPhase) -> bool {
    std::mem::discriminant(&lhs) == std::mem::discriminant(&rhs)
}

fn path_of(environment: &Env) -> Option<&str> {
    environment.get("PATH").map(String::as_str)
}

impl SessionEngine {
    fn new(host: &Rc<AppHost>, options: SessionEngineOptions) -> Rc<Self> {
        Rc::new_cyclic(|me: &Weak<SessionEngine>| {
            let home = options.home.unwrap_or_else(sys::homedir);
            let SleepWatchOptions { now, tick_ms, gap_ms, grace_ms } = options.sleep_watch;
            let engine = me.clone();
            let sleep_watch = SleepWatch::new(SleepWatchInit {
                now,
                tick_ms,
                gap_ms,
                grace_ms,
                ..SleepWatchInit::new(move || engine.upgrade().map(|engine| engine.sleep_targets()).unwrap_or_default())
            });
            let shell = options.shell.unwrap_or_else(|| Rc::new(SessionShellContext::new()));
            let settings_host = Rc::downgrade(host);
            follow_local_model_url(move || Some(settings_host.upgrade()?.settings().local_model_url.clone()));
            let agents = server_agents(options.agy_workspace.as_deref());
            let runner: Rc<dyn ProcessRunning> = options.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner));
            let publisher = host.clone();
            let changes = SessionChanges::new(SessionChangesInit {
                runner: runner.clone(),
                publish: Rc::new(move |session_id, state| publisher.publish(&session_changes_topic(session_id), &state)),
                debounce_ms: options.changes_debounce_ms,
            });
            let permission_modes = Rc::new(PermissionModeMemory::new(host.store.clone()));
            let engine = me.clone();
            let probe: OptionsProbe = options.probe_agent.unwrap_or_else(|| {
                Rc::new(move |agent| match engine.upgrade() {
                    Some(engine) => engine.probe_agent(agent),
                    None => ready(Ok(None)),
                })
            });
            let (restoring, persisting) = (permission_modes.clone(), permission_modes.clone());
            let (engine, models_changed) = (me.clone(), options.models_changed);
            let models = ModelCatalog::new(ModelCatalogInit {
                restore: Some(Rc::new(move || restoring.catalog().unwrap_or_default())),
                persist: Some(Rc::new(move |entry| _ = persisting.remember_catalog(entry))),
                changed: Some(Rc::new(move || {
                    for session in engine.upgrade().map(|engine| engine.all_sessions()).unwrap_or_default() {
                        session.models_changed();
                    }
                    if let Some(models_changed) = &models_changed {
                        models_changed();
                    }
                })),
                ..ModelCatalogInit::new(agents.clone(), probe)
            });
            let engine = me.clone();
            let environment: SessionEnvironment = Rc::new(move || match engine.upgrade() {
                Some(engine) => engine.environment(),
                None => ready(IndexMap::new()),
            });
            let publisher = host.clone();
            let previews = PreviewService::new(PreviewServiceInit {
                publish: Rc::new(move |session_id, state| publisher.publish(&preview_topic(session_id), &state)),
                environment: environment.clone(),
                seams: options.preview.seams,
                ready_timeout_ms: options.preview.ready_timeout_ms,
            });
            let opening = previews.clone();
            let browser_shim = BrowserShim::new(BrowserShimInit {
                open_preview: Rc::new(move |session_id, url| opening.open(session_id, url)),
                open_external: Rc::new(open_external),
                root: options.browser_shim_root,
            });
            let (levels_host, publisher, engine, notifying, retracting) =
                (host.clone(), host.clone(), me.clone(), host.notifier.clone(), host.notifier.clone());
            let attention = SessionAttention::new(SessionAttentionInit {
                retract: Some(Rc::new(move |session_id| retracting.retract_session(session_id))),
                summary_wait_ms: options.attention_timing.map(|timing| timing.summary_wait_ms),
                poll_ms: options.attention_timing.map(|timing| timing.poll_ms),
                ..SessionAttentionInit::new(
                    move || levels_host.settings().session_notifications,
                    move |state| {
                        publisher.publish(SESSIONS_ATTENTION_TOPIC, &state);
                        if let Some(engine) = engine.upgrade() {
                            engine.publish_mood();
                        }
                    },
                    move |notice| {
                        notifying.session_attention(SessionAttentionNotice { title: notice.title, body: notice.body, session_id: notice.session_id });
                    },
                )
            });
            let resolve_executable: ExecutableResolver = options.resolve_executable.unwrap_or_else(|| Rc::new(real_resolve_executable));
            let resolving = resolve_executable.clone();
            let tools = options.local_tools;
            let local_tools = LocalCommandTools {
                home: tools.home.unwrap_or_else(|| home.clone()),
                runner: tools.runner.unwrap_or_else(|| Rc::new(ShellProcessRunner)),
                environment: tools.environment.unwrap_or(environment),
                open_terminal: tools.open_terminal.unwrap_or_else(|| {
                    Rc::new(|command| {
                        let command = command.to_owned();
                        boxed(async move { run_in_terminal(&command, TerminalSeams::default()).await })
                    })
                }),
                resolve: Some(tools.resolve.unwrap_or_else(|| Rc::new(move |name, environment| resolving(name, path_of(environment))))),
            };
            SessionEngine {
                me: me.clone(),
                host: host.clone(),
                closed: Cell::default(),
                resumed_at_launch: Cell::default(),
                probed_executables: RefCell::default(),
                resume_delay_ms: options.resume_delay_ms.unwrap_or(RESUME_DELAY_MS),
                model_probe_delay_ms: options.model_probe_delay_ms.unwrap_or(MODEL_PROBE_DELAY_MS),
                sleep_watch,
                sources: RefCell::default(),
                extensions: RefCell::default(),
                engine_packs: RefCell::default(),
                packs_root: RefCell::default(),
                live_extras: RefCell::default(),
                checkpoints: SessionCheckpoints::new(runner.clone()),
                runner,
                make_connection: options.make_connection,
                shell,
                prompt_history: Rc::new(PromptHistory::at(&home)),
                home,
                claims: options.claims,
                file_index: options.file_index.unwrap_or_else(|| Rc::new(FileMentionIndex::new(None, None))),
                publish_interval_ms: options.publish_interval_ms,
                resolve_executable,
                local_tools,
                permission_modes,
                mcp: McpHttpEndpoints::shared(),
                agents,
                models,
                probes_models: options.probe_models,
                changes,
                last_phase: RefCell::default(),
                attention,
                times: SessionTimes::new(),
                session_cap: options.session_cap.unwrap_or_else(default_session_cap),
                previews,
                browser_shim,
                stop_watching_input: RefCell::default(),
                transcripts: RefCell::default(),
                spares: RefCell::default(),
                phase_listeners: Listeners::new(),
            }
        })
    }

    fn rc(&self) -> Rc<Self> {
        self.me.upgrade().expect("engine is alive while it is used")
    }

    fn sleep_targets(&self) -> Vec<Rc<dyn SleepWatchTarget>> {
        let running = self.all_sessions().into_iter().filter(|session| session.is_running());
        running.map(|session| Rc::new(SleepTarget { session, clients: self.host.clients.clone() }) as Rc<dyn SleepWatchTarget>).collect()
    }

    pub async fn resume_interrupted_turns(&self) {
        if self.closed.get() {
            return;
        }
        let sources = self.sources.borrow().clone();
        let turns: Vec<InterruptedTurn> =
            join_all(sources.iter().map(|source| source.interrupted_turns())).await.into_iter().flat_map(Result::unwrap_or_default).collect();
        let picked = pick_interrupted(&turns, time::now_ms());
        for turn in picked.dismiss {
            (turn.dismiss)();
        }
        for turn in picked.resume {
            if self.closed.get() {
                return;
            }
            let _ = (turn.resume)(AutomaticPrompt { prompt: QUIT_RESUME.prompt.to_owned(), display: QUIT_RESUME.display() }).await;
        }
    }

    pub fn publish_input(&self) {
        if !self.closed.get() {
            self.host.publish(SESSIONS_INPUT_TOPIC, &read_input_preferences(&self.home));
        }
    }

    pub fn attach(&self, source: Rc<dyn SessionSource>) {
        self.sources.borrow_mut().push(source);
    }

    pub fn decorate_live(&self, extras: impl Fn() -> LiveExtras + 'static) {
        self.live_extras.replace(Some(Rc::new(extras)));
    }

    pub fn all_sessions(&self) -> Vec<Rc<LiveSession>> {
        let sources = self.sources.borrow().clone();
        sources.iter().flat_map(|source| source.sessions()).collect()
    }

    pub fn session(&self, id: &str) -> Option<Rc<LiveSession>> {
        self.all_sessions().into_iter().find(|session| session.id == id)
    }

    pub fn activity(&self, id: &str) -> SessionActivity {
        self.times.activity(id)
    }

    pub fn need(&self, id: &str) -> Result<Rc<LiveSession>> {
        self.session(id).ok_or_else(|| err!("{}", t!("Couldn't find the session. It may already be closed.")))
    }

    fn owner(&self, session: &Rc<LiveSession>) -> Option<Rc<dyn SessionSource>> {
        let sources = self.sources.borrow().clone();
        sources.into_iter().find(|source| source.sessions().iter().any(|candidate| Rc::ptr_eq(candidate, session)))
    }

    pub async fn close(&self, id: &str, discard_worktree: bool) -> Result<SessionCloseReply> {
        let Some(session) = self.session(id) else { return Ok(None) };
        let Some(owner) = self.owner(&session) else { return Ok(None) };
        if !discard_worktree && let Some(confirmation) = owner.close_confirmation(&session).await? {
            return Ok(Some(SessionCloseConfirmation { confirmation }));
        }
        owner.close(&session, discard_worktree)?;
        Ok(None)
    }

    pub async fn resumable_history(&self, id: &str) -> Result<Vec<SessionHistoryEntry>> {
        let session = self.need(id)?;
        let excluding = self.all_sessions().iter().filter(|candidate| candidate.is_running()).filter_map(|candidate| candidate.session_id()).collect();
        Ok(session.resumable_history(excluding).await)
    }

    pub async fn search_sessions(&self, query: &str, directory: Option<&str>, limit: Option<usize>) -> SessionSearchResult {
        let limit = limit.unwrap_or(SEARCH_LIMIT);
        let wanted = if directory.is_none() { limit } else { limit * 5 };
        let in_scope = |cwd: Option<&str>| match (directory, cwd) {
            (None, _) => true,
            (Some(directory), Some(cwd)) => cwd == directory || cwd.strip_prefix(directory).is_some_and(|rest| rest.starts_with('/')),
            (Some(_), None) => false,
        };
        let searches: Vec<_> = self
            .agents
            .all()
            .iter()
            .filter_map(|definition| {
                let options = HistorySearch { home: self.home.clone(), limit: wanted, projects_root: None };
                Some(definition.history()?.search(query, options))
            })
            .collect();
        let mut seen = HashSet::new();
        let mut hits: Vec<SessionSearchHit> = Vec::new();
        let mut partial = false;
        for result in join_all(searches).await.into_iter().map(Result::unwrap_or_default) {
            partial |= result.partial == Some(true);
            for hit in result.hits {
                if in_scope(hit.cwd.as_deref()) && seen.insert(hit.session_id.clone()) {
                    hits.push(hit);
                }
            }
        }
        hits.sort_by(|lhs, rhs| rhs.modified_at.0.partial_cmp(&lhs.modified_at.0).unwrap_or(std::cmp::Ordering::Equal));
        hits.truncate(limit);
        SessionSearchResult { hits, partial: partial.then_some(true) }
    }

    pub fn latest_session_in(&self, cwd: &str, excluding: &HashSet<String>) -> Result<Option<SessionHistoryEntry>> {
        let mut best: Option<(SessionHistoryEntry, i64)> = None;
        for definition in self.agents.all() {
            let Some(history) = definition.history() else { continue };
            let options = HistoryLatest { home: self.home.clone(), excluding: excluding.clone(), projects_root: None };
            let Some(entry) = history.latest_in(cwd, &options)? else { continue };
            let at = entry.updated_at.as_deref().and_then(time::parse).unwrap_or(0);
            if best.as_ref().is_none_or(|(_, latest)| at > *latest) {
                best = Some((entry, at));
            }
        }
        Ok(best.map(|(entry, _)| entry))
    }

    async fn panel_context(self: &Rc<Self>, id: &str) -> Result<PanelContext> {
        let session = self.need(id)?;
        let environment = self.environment().await;
        let definition = self.agents.get(session.agent())?;
        let executable = self.executable_or_setting(session.agent(), &environment);
        let plan_usage: Option<ReadPlanUsage> = definition.usage().filter(|usage| usage.plan()).map(|_| {
            let (engine, definition) = (self.clone(), definition.clone());
            Rc::new(move || engine.read_plan_usage(definition.clone())) as ReadPlanUsage
        });
        let local_usage: Option<ReadLocalUsage> = definition.usage().map(|_| {
            let (home, definition) = (self.home.clone(), definition.clone());
            Rc::new(move || definition.usage()?.local_tokens(&home, None)) as ReadLocalUsage
        });
        Ok(PanelContext { session, definition, home: self.home.clone(), executable, environment, runner: self.runner.clone(), plan_usage, local_usage })
    }

    fn read_plan_usage(self: &Rc<Self>, definition: Rc<dyn AgentDefinition>) -> LocalFuture<Result<Option<PlanUsage>>> {
        let engine = self.clone();
        boxed(async move {
            let environment = engine.environment().await;
            let Some(executable) = engine.executable(definition.kind(), &environment) else { return Ok(None) };
            let spec = BareSpec { cwd: support_directory(), env: environment, executable };
            probe_plan_usage(BareInput { definition, spec, connection: engine.make_connection.clone(), timeout_ms: None }).await.map(Some)
        })
    }

    pub fn show_card(&self, session: &Rc<LiveSession>, name: SessionCardName, command: &str) -> LocalFuture<()> {
        let id = format!("card-{}", new_id());
        session.controller.show_card(&id, pending_card(name, command));
        let (engine, session, command) = (self.rc(), session.clone(), command.to_owned());
        boxed(async move {
            let card = match engine.build_card(&session.id, name, &command).await {
                Ok(card) => card,
                Err(error) => {
                    let empty = t!("Couldn't load · {error}", error = error_message(&error));
                    CommandCard { command, title: card_title(name), empty: Some(empty), ..CommandCard::default() }
                }
            };
            session.controller.show_card(&id, card);
        })
    }

    async fn build_card(self: &Rc<Self>, id: &str, name: SessionCardName, command: &str) -> Result<CommandCard> {
        let history = self.prompt_history.clone();
        let context = CardContext { prompt_activity: Some(Rc::new(move |since| history.activity(since))), ..CardContext::new(self.panel_context(id).await?) };
        session_card(&context, name, command).await
    }

    pub async fn plan_meters(&self, id: &str) -> Result<Option<CardSection>> {
        Ok(plan_section(&self.rc().panel_context(id).await?).await)
    }

    pub async fn panel(&self, id: &str, name: SessionPanelName, row: Option<&str>, argument: Option<&str>) -> Result<SessionPanel> {
        session_panel(&self.rc().panel_context(id).await?, name, row, argument).await
    }

    pub async fn panel_action(&self, id: &str, name: SessionPanelName, row_id: &str) -> Result<SessionPanelResult> {
        session_panel_action(&self.rc().panel_context(id).await?, name, row_id).await
    }

    pub fn read_transcript(&self, input: TranscriptInput) -> LocalFuture<Result<SessionTranscript>> {
        let live = self.all_sessions().into_iter().find(|session| session.session_id().as_deref() == Some(&input.session_id));
        if let Some(live) = live {
            return ready(Ok(SessionTranscript { head: live.head(), items: live.items_snapshot().items }));
        }
        let now = time::now_ms();
        self.transcripts.borrow_mut().retain(|_, entry| now - entry.at <= TRANSCRIPT_CACHE_MS);
        let cached = self.transcripts.borrow().get(&input.session_id).map(|entry| entry.reading.clone());
        let reading = cached.unwrap_or_else(|| self.begin_reading(input, now));
        boxed(async move { reading.wait().await })
    }

    fn begin_reading(&self, input: TranscriptInput, now: i64) -> Reading {
        let reading: Reading = Deferred::new();
        let id = input.session_id.clone();
        {
            let mut transcripts = self.transcripts.borrow_mut();
            transcripts.insert(id.clone(), CachedTranscript { at: now, reading: reading.clone() });
            while transcripts.len() > TRANSCRIPT_CACHE_SIZE {
                transcripts.shift_remove_index(0);
            }
        }
        let (engine, started) = (self.rc(), reading.clone());
        rt::spawn(async move {
            let transcript = rt::caught(engine.load_transcript(&input)).await.flatten();
            if transcript.is_err() {
                let mut transcripts = engine.transcripts.borrow_mut();
                if transcripts.get(&id).is_some_and(|entry| entry.reading.same(&started)) {
                    transcripts.shift_remove(&id);
                }
            }
            started.resolve(transcript);
        });
        reading
    }

    async fn load_transcript(&self, input: &TranscriptInput) -> Result<SessionTranscript> {
        let environment = self.environment().await;
        let executable = self.executable_or_setting(input.agent, &environment);
        let cwd = if sys::exists(&input.cwd) { input.cwd.clone() } else { self.home.clone() };
        let definition = self.agents.get(input.agent)?;
        let spec = AgentSessionSpec {
            env: environment,
            bare: true,
            thinking_display: Some(thinking_display(&*definition, &AgentRoots { home: self.home.clone(), cwd: cwd.clone() })),
            ..AgentSessionSpec::new(input.agent, cwd.clone(), executable)
        };
        let open = SessionOpen::Resume { session_id: input.session_id.clone(), replay: true };
        let recorded = definition.sessions(&self.home).read(&input.session_id, &cwd)?;
        let connection = self.make_connection.as_ref().filter(|_| recorded.is_none()).map(|connect| connect(&spec, &open));
        let start = AgentSessionStart { open: Some(open), connection, ..AgentSessionStart::new(definition, spec) };
        let controller =
            LiveSessionController::new(LiveSessionControllerInit { claims: self.claims.clone(), ..LiveSessionControllerInit::new(new_id(), start) });
        self.carry_into(&controller, None, &input.earlier);
        if let Some(recorded) = recorded {
            controller.replay_recorded(&recorded);
            return Ok(transcript_of(&controller, input, cwd));
        }
        controller.start(None, None, None)?;
        let loaded = until_loaded(&controller).await.map(|()| transcript_of(&controller, input, cwd));
        rt::spawn(controller.close(SessionClose::default()));
        loaded
    }

    pub fn side_question(&self, session: &Rc<LiveSession>, question: &str) -> LocalFuture<Result<String>> {
        session.controller.side_question(question)
    }

    pub async fn consult(&self, input: ConsultInput) -> Result<AgentRunResult> {
        let environment = self.environment().await;
        let executable = self.executable_or_setting(input.agent, &environment);
        if text::trim(&executable).is_empty() {
            bail!("{} 실행 파일이 설정에 없습니다.", agent_label(input.agent));
        }
        let model = match input.model {
            Some(model) => model,
            None => self.permission_modes.config(input.agent)?.model.unwrap_or_default(),
        };
        let plan = AgentRunPlan {
            agent: Some(input.agent),
            prompt: input.prompt,
            model,
            builtin_tools: Some(Vec::new()),
            append_system_prompt: Some(input.system_prompt),
            ..AgentRunPlan::default()
        };
        let request =
            AgentRunRequest { run_id: format!("consult-{}", new_id()), executable, plan, timeout: input.timeout_seconds, ..AgentRunRequest::default() };
        self.headless().run(request).await
    }

    fn headless(&self) -> Rc<dyn AgentRunner> {
        let engine = self.rc();
        let connection = self.make_connection.clone().map(|connect| {
            Rc::new(move |spec: &AgentSessionSpec| connect(spec, &SessionOpen::New)) as Rc<dyn Fn(&AgentSessionSpec) -> Rc<dyn AgentConnection>>
        });
        headless_runner(HeadlessRunnerOptions {
            agents: Some(self.agents.clone()),
            environment: Some(Rc::new(move || {
                let environment = engine.environment();
                boxed(async move { Ok(environment.await) })
            })),
            resolve_executable: Some(self.resolve_executable.clone()),
            connection,
            ..HeadlessRunnerOptions::default()
        })
    }

    pub async fn rewind_points(&self, id: &str) -> Result<Vec<RewindPoint>> {
        let session = self.need(id)?;
        Ok(session.rewind_points(&self.checkpoints.point_ids(id).await))
    }

    pub async fn rewind_preview(&self, id: &str, item_id: &str) -> Result<RewindPreview> {
        let session = self.need(id)?;
        if let Some(own) = self.checkpoints.preview(id, item_id).await? {
            return session.rewind_preview(item_id, Some(own), None);
        }
        let agent = session.agent_rewind_preview(item_id).await;
        let (changes, stat) = agent.map_or((None, None), |agent| (Some(agent.changes), agent.stat));
        session.rewind_preview(item_id, changes, stat)
    }

    pub async fn rewind(&self, id: &str, item_id: &str, scope: RewindScope) -> Result<()> {
        let session = self.need(id)?;
        if scope != RewindScope::Conversation {
            if session.model().status.is_turn_active {
                session.interrupt();
            }
            let changes = if self.checkpoints.point_ids(id).await.contains(item_id) {
                self.checkpoints.restore(id, item_id).await?
            } else {
                session.agent_rewind(item_id).await?
            };
            self.changes.touch(id);
            if scope == RewindScope::Code {
                session.code_rewound(&changes);
            }
        }
        if scope != RewindScope::Code {
            session.rewind_conversation(item_id);
        }
        Ok(())
    }

    pub fn peer_candidates(&self, id: &str, query: &str) -> Result<Vec<SessionMentionCandidate>> {
        let own = self.need(id)?;
        let wanted = text::trim(query).to_lowercase();
        let matches = |session: &Rc<LiveSession>| {
            wanted.is_empty() || session.title().to_lowercase().contains(&wanted) || session.launch_target.label.to_lowercase().contains(&wanted)
        };
        let mut peers: Vec<Rc<LiveSession>> = self
            .all_sessions()
            .into_iter()
            .filter(|session| session.id != own.id && session.is_running() && session.has_conversation() && matches(session))
            .collect();
        peers.sort_by_key(|session| Reverse(self.activity(&session.id).active_at.unwrap_or(0)));
        peers.truncate(if wanted.is_empty() { 3 } else { 8 });
        Ok(peers
            .iter()
            .map(|session| SessionMentionCandidate {
                id: session.id.clone(),
                title: session.title(),
                detail: format!("{} · {}", session.launch_target.label, phase_display_name(session.phase())),
            })
            .collect())
    }

    pub fn peer_snippet(&self, id: &str, peer_id: &str) -> Result<AttachedSnippet> {
        self.need(id)?;
        match self.session(peer_id).filter(|peer| peer.id != id) {
            Some(peer) => Ok(peer_mention_snippet(&peer)),
            None => bail!("{}", t!("Couldn't find that session.")),
        }
    }

    pub async fn file_candidates(&self, id: &str, query: &str) -> Result<Vec<String>> {
        let session = self.need(id)?;
        Ok(FileMention::rank(query, &self.file_index.files(&session.cwd()).await, None))
    }

    pub fn gate(&self, key: &str, agent: AgentKind, payload: &Value) -> Result<Value> {
        Ok(GateHooks::shared().answer(key, self.agents.get(agent)?.gate(), payload))
    }

    fn summary(&self, session: &Rc<LiveSession>) -> LiveSessionSummary {
        let phase = session.phase();
        let model = session.model();
        let background_running = running_background_count(&model) + self.outstanding(session);
        LiveSessionSummary {
            id: session.id.clone(),
            title: session.title(),
            target: session.launch_target.clone(),
            agent: session.agent(),
            parent_id: session.worker_of(),
            pid: session.pid().map(i64::from),
            is_running: session.is_running(),
            phase,
            phase_label: phase_display_name(phase),
            start_error: session.start_error(),
            pending_count: model.pending.len() as i64,
            background_running: (background_running > 0).then_some(background_running),
        }
    }

    fn head_changed(&self, session: &Rc<LiveSession>) {
        if self.spares.borrow().contains(&session.id) {
            return;
        }
        let head = Rc::new(session.head());
        self.host.publish(&session_topic(&session.id), &*head);
        self.note_attention(session, &head);
        self.note_activity(session, &head);
        self.note_choices(session, &head);
        self.publish_live();
    }

    fn note_attention(&self, session: &Rc<LiveSession>, head: &Rc<SessionHead>) {
        let next = head.phase;
        let previous = if matches!(next, LiveSessionPhase::Exited { .. }) {
            self.last_phase.borrow_mut().shift_remove(&session.id)
        } else {
            self.last_phase.borrow_mut().insert(session.id.clone(), next)
        };
        let Some(previous) = previous.filter(|previous| !same_kind(*previous, next)) else { return };
        if matches!(next, LiveSessionPhase::Working | LiveSessionPhase::Exited { .. }) {
            self.attention.cancel(&session.id);
        }
        if let Some(request) = attention_request(session, head, previous) {
            self.attention.raise(request);
        }
        self.phase_listeners.emit(&PhaseChange { session: session.clone(), head: head.clone(), previous });
    }

    pub fn on_phase_change(&self, listener: impl Fn(&PhaseChange) + 'static) -> Unsubscribe {
        self.phase_listeners.add(listener)
    }

    pub fn outstanding(&self, session: &Rc<LiveSession>) -> i64 {
        self.owner(session).map_or(0, |owner| owner.outstanding(session))
    }

    fn note_activity(&self, session: &Rc<LiveSession>, head: &SessionHead) {
        if self.times.note(&session.id, head.phase, head.item_count, head.status.turn_started_at) {
            self.changes.touch(&session.id);
        }
    }

    fn note_choices(&self, session: &Rc<LiveSession>, head: &SessionHead) {
        let status = &head.status;
        if status.session_id.is_none() || status.is_starting == Some(true) {
            return;
        }
        self.models.observe(session.agent(), &status.config_options, session);
        if let Some(mode) = &status.permission_mode {
            let _ = self.permission_modes.remember(&memory_key(&session.launch_target, session.agent()), mode);
        }
        if status.model.is_some() || status.effort.is_some() {
            let chosen = AgentConfigMemory { model: status.model.clone(), effort: status.effort.clone() };
            let _ = self.permission_modes.remember_config(session.agent(), chosen);
        }
    }

    fn enforce_session_cap(&self, keep: &Rc<LiveSession>) {
        let over = sessions_over_cap(&self.all_sessions(), keep, self.session_cap, &self.times, |candidate| self.outstanding(candidate) > 0);
        for session in over {
            let text = t!("Too many sessions are open at once, so this idle session was stopped. Continue to pick up the same conversation.");
            session.add_notice(Notice { kind: NoticeKind::Info, text });
            rt::spawn(session.close(SessionClose::default()));
        }
    }

    fn enforce_session_cap_soon(&self, keep: &Rc<LiveSession>) {
        let (engine, keep) = (self.rc(), keep.clone());
        rt::set_timeout(0, move || engine.enforce_session_cap(&keep));
    }

    pub fn publish_live(&self) {
        if self.closed.get() {
            return;
        }
        let sessions = self.all_sessions();
        let ids: IndexSet<String> = sessions.iter().map(|session| session.id.clone()).collect();
        for session in &sessions {
            self.changes.track(&session.id, &session.launch_target.directory);
        }
        self.changes.retain(&ids);
        self.checkpoints.retain(&ids);
        self.attention.retain(&ids);
        self.times.retain(&ids);
        self.previews.retain(&ids);
        for extension in self.extension_list() {
            extension.retain(&ids);
        }
        let extras = self.live_extras.borrow().clone().map(|extras| extras()).unwrap_or_default();
        let state = LiveSessionsState {
            sessions: sessions.iter().map(|session| self.summary(session)).collect(),
            focused_session_id: extras.focused_session_id,
            launch_targets: extras.launch_targets.unwrap_or_default(),
            launch_targets_title: extras.launch_targets_title,
            dormant: extras.dormant.unwrap_or_default(),
            archived: extras.archived,
        };
        self.host.publish(SESSIONS_LIVE_TOPIC, &state);
        self.publish_mood();
    }

    fn publish_mood(&self) {
        if self.closed.get() {
            return;
        }
        let sessions: Vec<_> = self
            .all_sessions()
            .iter()
            .map(|session| (session.id.clone(), session_indicator(session.start_error().as_deref(), session.phase(), &session.model())))
            .collect();
        self.host.publish(SESSIONS_MOOD_TOPIC, &session_mood(&sessions, &self.attention.unseen()));
    }

    fn extension_list(&self) -> Vec<Rc<dyn SessionExtension>> {
        self.extensions.borrow().values().cloned().collect()
    }

    pub fn create_session(&self, input: CreateSession) -> LocalFuture<Result<Rc<LiveSession>>> {
        if self.closed.get() {
            return ready(Err(err!("{}", t!("The app is quitting, so no new session will start."))));
        }
        let definition = match self.agents.get(input.launch.agent) {
            Ok(definition) => definition,
            Err(error) => return ready(Err(error)),
        };
        let (engine, environment) = (self.rc(), self.environment());
        boxed(async move { engine.open_session(input, definition, environment.await) })
    }

    fn open_session(self: &Rc<Self>, input: CreateSession, definition: Rc<dyn AgentDefinition>, environment: Env) -> Result<Rc<LiveSession>> {
        let CreateSession { target, launch, spare } = input;
        let id = new_id();
        let cwd = target.directory.clone();
        let agent = launch.agent;
        let settings = self.host.settings();
        let executable = self.executable_or_setting(agent, &environment);
        self.previews.track(&id, &cwd);
        let merged = Rc::new(merge_contributions(self.contributions(&SessionExtensionContext {
            session_id: Some(id.clone()),
            cwd: Some(cwd.clone()),
            worktree_of: target.worktree_of.clone(),
            worker_of: launch.worker_of.clone(),
        }))?);
        let packs_root = self.packs_root.borrow().clone();
        let packs = merged.plugin_dirs.iter().filter(|path| !is_pack_off(path, packs_root.as_deref(), &settings.packs_off)).cloned().collect();
        let mut env = environment.clone();
        env.extend(merged.environment.clone());
        env.insert("SOGUEM_CLI_APP_HOME".to_owned(), support_directory());
        if environment.get("SOGUEM_CLI_BIN").is_none_or(String::is_empty) {
            let cli = server_cli_path(None);
            if sys::exists(&cli) {
                env.insert("SOGUEM_CLI_BIN".to_owned(), cli);
            }
        }
        env.insert(SERVER_SESSION_ENV.to_owned(), "1".to_owned());
        env.insert(SESSION_GATE_ENV.to_owned(), id.clone());
        env.extend(self.browser_shim.environment(&id)?);

        let started: Rc<OnceCell<Weak<LiveSessionController>>> = Rc::default();
        let controller_of = |started: &Rc<OnceCell<Weak<LiveSessionController>>>| {
            let started = started.clone();
            move || started.get().and_then(Weak::upgrade)
        };
        let command_of = |call: &GateCall| call.input.get("command").and_then(Value::as_str).map(str::to_owned);
        let (gating, asked, passed, mode_of) = (merged.clone(), controller_of(&started), controller_of(&started), controller_of(&started));
        let gate = GateEntry {
            asked: Some(Rc::new(move |call, reason| {
                if let Some(controller) = asked() {
                    controller.note_guard(&call.tool_name, command_of(call).as_deref(), reason);
                }
            })),
            passed: Some(Rc::new(move |call| {
                if let Some(controller) = passed() {
                    controller.note_passed(&call.tool_name, command_of(call).as_deref());
                }
            })),
            mode: Some(Rc::new(move || mode_of()?.session.mode())),
            ..GateEntry::new(move |call| run_gates(&gating.gates, call))
        };
        let wiring = wire_session(SessionWiringInput {
            servers: merged.mcp_servers.clone(),
            endpoints: Some(self.mcp.clone()),
            gate_command: Some(gate_command_for(&env, Some(&self.resolve_executable))),
            ..SessionWiringInput::new(id.clone(), gate)
        });

        let remembered = self.permission_modes.config(agent)?;
        let mode = match &launch.mode {
            Some(mode) => Some(mode.clone()),
            None => self.permission_modes.mode(&memory_key(&target, agent))?,
        };
        let spec = AgentSessionSpec {
            env,
            packs,
            mcp_servers: wiring.spec.mcp_servers.clone(),
            gate_command: wiring.spec.gate_command.clone(),
            gate: Some(wiring.spec.gate.clone()),
            system_prompt_append: Some(merged.system_prompt.join("\n\n")),
            thinking_display: Some(thinking_display(&*definition, &AgentRoots { home: self.home.clone(), cwd: cwd.clone() })),
            skip_permissions: mode.as_deref().is_some_and(|mode| canonical_mode_id(mode) == SESSION_MODE.bypass),
            ..AgentSessionSpec::new(agent, cwd.clone(), executable.clone())
        };
        let preferences = SessionPreferences { mode, model: launch.model.clone().or(remembered.model), effort: remembered.effort };
        let allowing = merged.clone();
        let connection = self.make_connection.as_ref().map(|connect| connect(&spec, launch.open.as_ref().unwrap_or(&SessionOpen::New)));
        let start = AgentSessionStart {
            preferences: Some(preferences),
            auto_allow: Some(Rc::new(move |name, input| allowing.auto_allow.contains(name) || allowing.auto_allow_when.iter().any(|when| when(name, input)))),
            open: launch.open.clone(),
            connection,
            ..AgentSessionStart::new(definition, spec)
        };
        let (checkpoints, capturing, captured_cwd) = (self.checkpoints.clone(), id.clone(), cwd.clone());
        let (runner, before) = (self.runner.clone(), merged.clone());
        let live = LiveSessionController::new(LiveSessionControllerInit {
            claims: self.claims.clone(),
            on_user_turn: Some(Rc::new(move |item_id| {
                rt::spawn(checkpoints.capture(&capturing, &captured_cwd, item_id));
            })),
            runner: Some(self.headless()),
            before_send: Some(Rc::new(move || before.gates.iter().for_each(|gate| gate.turn_started()))),
            cli: Some(Rc::new(move |argv| {
                let options = ProcessRunOptions {
                    current_directory: Some(cwd.clone()),
                    environment: Some(environment.clone()),
                    timeout: Some(CLI_TIMEOUT_SECONDS),
                    ..ProcessRunOptions::default()
                };
                let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
                let running = runner.run(&executable, &argv, options);
                boxed(async move {
                    let result = running.await?;
                    Ok(CliOutput { exit_code: result.exit_code, stdout: result.stdout, stderr: result.stderr })
                })
            })),
            session_servers: Some(wiring.servers.clone()),
            ..LiveSessionControllerInit::new(new_id(), start)
        });
        let _ = started.set(Rc::downgrade(&live));
        let announcing = Rc::downgrade(&live);
        let announced: AnnouncedCheck = Rc::new(move |name| match announcing.upgrade() {
            Some(live) => live.announced(name),
            None => ready(false),
        });
        wiring.bind_announced(announced);
        let exited = live.exited.clone();
        rt::spawn(async move {
            exited.wait().await;
            wiring.release();
        });
        self.carry_into(&live, launch.carried.as_ref(), &launch.earlier);
        let session = LiveSession::new(self.session_init(id, target, live.clone(), &launch, merged.gates.clone()));
        if spare {
            self.spares.borrow_mut().insert(session.id.clone());
            let (engine, id, exited) = (self.clone(), session.id.clone(), live.exited.clone());
            rt::spawn(async move {
                exited.wait().await;
                engine.spares.borrow_mut().shift_remove(&id);
            });
            return Ok(session);
        }
        self.enqueue_project_mcp_approvals(&session);
        self.times.launched(&session.id);
        self.enforce_session_cap_soon(&session);
        Ok(session)
    }

    fn contributions(&self, context: &SessionExtensionContext) -> Vec<SessionContribution> {
        let session_id = context.session_id.as_deref().unwrap_or_default();
        let mut contributions = Vec::new();
        let packs = self.engine_packs.borrow().clone();
        if !packs.is_empty() {
            contributions.push(SessionContribution { plugin_dirs: packs, ..SessionContribution::default() });
        }
        contributions.extend(self.extension_list().iter().map(|extension| extension.contribute(context)));
        contributions.push(SessionContribution { gates: vec![send_gate()], ..SessionContribution::default() });
        contributions.push(SessionContribution {
            mcp_servers: IndexMap::from([(TURN_MCP_SERVER.to_owned(), turn_mcp_server(&[]))]),
            auto_allow: vec![UPDATE_PLAN_FULL_NAME.to_owned(), WRAP_UP_FULL_NAME.to_owned()],
            system_prompt: Some(TURN_SYSTEM_PROMPT.to_owned()),
            ..SessionContribution::default()
        });
        contributions.push(SessionContribution {
            mcp_servers: IndexMap::from([("preview".to_owned(), preview_mcp_server(session_id, &self.previews))]),
            auto_allow: preview_allowed_tools(),
            system_prompt: Some(preview_system_prompt()),
            ..SessionContribution::default()
        });
        contributions
    }

    fn session_init(
        self: &Rc<Self>,
        id: String,
        target: TerminalLaunchTarget,
        controller: Rc<LiveSessionController>,
        launch: &SessionLaunch,
        gates: Vec<Rc<dyn crate::extensions::SessionGate>>,
    ) -> LiveSessionInit {
        let (input, asking, showing) = (self.clone(), self.clone(), self.clone());
        LiveSessionInit {
            id: Some(id),
            worker_of: launch.worker_of.clone(),
            earlier: launch.earlier.clone(),
            publish_interval_ms: self.publish_interval_ms,
            local_tools: Some(self.local_tools.clone()),
            prompt_history: Some(self.prompt_history.clone()),
            on_input_preferences_changed: Some(Rc::new(move || input.publish_input())),
            on_turn_sent: Some(Rc::new(move || gates.iter().for_each(|gate| gate.turn_started()))),
            side_question: Some(Rc::new(move |live, question| asking.side_question(live, &question))),
            show_card: Some(Rc::new(move |live, card, command| _ = rt::spawn(showing.show_card(live, card, command)))),
            models: Some(Rc::new(EngineModels(self.clone()))),
            ..LiveSessionInit::new(target, controller, Rc::new(EngineSink(self.clone())))
        }
    }

    fn carry_into(&self, controller: &Rc<LiveSessionController>, carried: Option<&CarriedConversation>, earlier: &[EarlierSession]) {
        if let Some(carried) = carried {
            controller.carry(carried.clone());
            return;
        }
        for earlier in earlier {
            let read = || self.agents.get(earlier.agent)?.sessions(&self.home).read(&earlier.session_id, &earlier.cwd);
            if let Ok(Some(recorded)) = read() {
                controller.carry_recorded(&recorded);
                continue;
            }
            let text = t!("Couldn't read the conversation from before the model change ({agent}).", agent = agent_label(earlier.agent));
            let content = ConversationContent::Notice { notice: Notice { kind: NoticeKind::Info, text } };
            let item = new_conversation_item(format!("earlier-{}", earlier.session_id), content);
            controller.carry(CarriedConversation { items: vec![Rc::new(item)], ..CarriedConversation::default() });
        }
    }

    pub fn inherit(&self, from: &LiveSession, to: &LiveSession) {
        self.times.inherit(&from.id, &to.id);
        self.checkpoints.inherit(&from.id, &to.id);
    }

    fn enqueue_project_mcp_approvals(&self, session: &Rc<LiveSession>) {
        let roots = AgentRoots { home: self.home.clone(), cwd: session.cwd() };
        for server in pending_project_mcp_servers(&*session.controller.definition, &roots) {
            session.controller.add_pending(PendingInteraction::McpApproval { request_id: mcp_approval_request_id(&server), server });
        }
    }

    pub fn adopt(&self, session: &Rc<LiveSession>) {
        if !self.spares.borrow_mut().shift_remove(&session.id) {
            return;
        }
        self.previews.track(&session.id, &session.launch_target.directory);
        self.enqueue_project_mcp_approvals(session);
        self.times.launched(&session.id);
        self.head_changed(session);
        self.enforce_session_cap_soon(session);
    }

    pub fn spare_signature(&self, target: &TerminalLaunchTarget, agent: AgentKind) -> String {
        let settings = self.host.settings();
        let extensions: Vec<String> = self.extensions.borrow().keys().cloned().collect();
        let packs_root = self.packs_root.borrow().clone().unwrap_or_default();
        json::stringify(&json!([agent, target.directory, executable_setting(&settings, agent), settings.packs_off, packs_root, extensions]))
    }

    pub fn spare_preferences(&self, target: &TerminalLaunchTarget, agent: AgentKind) -> Result<SessionPreferences> {
        let remembered = self.permission_modes.config(agent)?;
        Ok(SessionPreferences { mode: self.permission_modes.mode(&memory_key(target, agent))?, model: remembered.model, effort: remembered.effort })
    }

    pub fn align_spare(&self, session: &Rc<LiveSession>, preferences: &SessionPreferences) {
        let status = session.controller.status();
        let offered = |category: &str, value: &str| {
            config_by_category(Some(&status.config_options), category).is_some_and(|option| option.options.iter().any(|choice| choice.value == value))
        };
        if let Some(model) = &preferences.model
            && status.model.as_ref() != Some(model)
            && offered("model", model)
        {
            session.controller.set_model(model);
        }
        if let Some(effort) = &preferences.effort
            && status.effort.as_ref() != Some(effort)
            && offered("thought_level", effort)
        {
            session.controller.set_effort(effort);
        }
        if let Some(mode) = &preferences.mode
            && status.permission_mode.as_ref() != Some(mode)
            && status.modes.iter().any(|offered| &offered.id == mode)
        {
            session.set_permission_mode(mode);
        }
    }

    fn executable(&self, agent: AgentKind, environment: &Env) -> Option<String> {
        (self.resolve_executable)(executable_setting(&self.host.settings(), agent), path_of(environment))
    }

    fn executable_or_setting(&self, agent: AgentKind, environment: &Env) -> String {
        self.executable(agent, environment).unwrap_or_else(|| executable_setting(&self.host.settings(), agent).to_owned())
    }

    pub async fn default_agent(&self) -> Result<AgentKind> {
        let environment = self.environment().await;
        let kinds: Vec<AgentKind> = self.agents.all().iter().map(|definition| definition.kind()).collect();
        let wanted = self.permission_modes.last_agent()?.filter(|agent| kinds.contains(agent)).unwrap_or(kinds[0]);
        if self.executable(wanted, &environment).is_some() {
            return Ok(wanted);
        }
        Ok(kinds.into_iter().find(|kind| self.executable(*kind, &environment).is_some()).unwrap_or(wanted))
    }

    pub fn resolve_model(&self, value: &str, prefer: AgentKind) -> ModelRef {
        parse_model_key(value).unwrap_or_else(|| ModelRef { agent: self.models.agent_of(value, Some(prefer)).unwrap_or(prefer), model: value.to_owned() })
    }

    fn probe_agent(self: &Rc<Self>, agent: AgentKind) -> LocalFuture<Result<Option<AgentOptions>>> {
        if !self.probes_models {
            return ready(Ok(None));
        }
        let engine = self.clone();
        boxed(async move {
            let environment = engine.environment().await;
            let Some(executable) = engine.executable(agent, &environment) else { return Ok(None) };
            let spec = BareSpec { cwd: support_directory(), env: environment, executable };
            probe_agent_options(BareInput { definition: engine.agents.get(agent)?, spec, connection: None, timeout_ms: None }).await.map(Some)
        })
    }

    pub fn extend(&self, extension: Rc<dyn SessionExtension>) {
        self.extensions.borrow_mut().insert(extension.name().to_owned(), extension);
    }

    pub fn unextend(&self, name: &str) {
        self.extensions.borrow_mut().shift_remove(name);
    }

    pub fn environment(&self) -> LocalFuture<Env> {
        self.shell.environment()
    }

    pub fn claude_path(&self, executable: &str, environment: &Env) -> Option<String> {
        (self.resolve_executable)(executable, path_of(environment))
    }

    async fn stop(&self) {
        self.closed.set(true);
        let sources = self.sources.borrow().clone();
        let mut sessions: Vec<Rc<LiveSession>> = sources.iter().flat_map(|source| source.before_shutdown()).collect();
        self.attention.shutdown();
        self.previews.shutdown();
        self.sleep_watch.stop();
        self.browser_shim.close();
        if let Some(stop) = self.stop_watching_input.take() {
            stop();
        }
        sessions.extend(self.all_sessions());
        rt::within(SHUTDOWN_DISCARD_MS, join_all(sessions.iter().map(|session| session.close_blank()))).await;
        for session in sessions {
            session.terminate_now();
        }
    }

    fn assemble(self: &Rc<Self>, services: &BaseServices) {
        self.shell.invalidate();
        self.engine_packs.replace(engine_pack_directories(&services.packs_root));
        self.packs_root.replace(Some(services.packs_root.clone()));
        self.publish_live();
        self.publish_input();
        self.host.publish(SESSIONS_ATTENTION_TOPIC, &self.attention.state());
        if self.stop_watching_input.borrow().is_none() {
            let engine = self.me.clone();
            let stop = watch_input_preferences(&self.home, move || {
                if let Some(engine) = engine.upgrade() {
                    engine.publish_input();
                }
            });
            self.stop_watching_input.replace(Some(stop));
        }
        self.sleep_watch.start();
        let executables = agent_executables_key(&self.host.settings());
        let previous = self.probed_executables.replace(Some(executables.clone()));
        if self.resumed_at_launch.get() {
            if previous.as_ref() != Some(&executables) {
                rt::spawn(self.models.refresh());
            }
            return;
        }
        self.resumed_at_launch.set(true);
        let engine = self.clone();
        rt::set_timeout(self.model_probe_delay_ms, move || {
            if !engine.closed.get() {
                rt::spawn(engine.models.refresh());
            }
        });
        let engine = self.clone();
        rt::set_timeout(self.resume_delay_ms, move || {
            let resuming = engine.clone();
            engine.host.clients.when_attended(move || {
                rt::spawn(async move { resuming.resume_interrupted_turns().await });
            });
        });
    }
}

impl AppModule for SessionEngine {
    fn name(&self) -> &str {
        SESSION_ENGINE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<SessionEngine>(self.clone()).with::<dyn SessionExtensionHost>(self)
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.assemble(&services);
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.publish_live();
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        boxed(async move {
            self.stop().await;
            Ok(())
        })
    }
}

impl SessionExtensionHost for SessionEngine {
    fn extend(&self, extension: Rc<dyn SessionExtension>) {
        SessionEngine::extend(self, extension);
    }

    fn unextend(&self, name: &str) {
        SessionEngine::unextend(self, name);
    }
}

struct EngineSink(Rc<SessionEngine>);

impl EngineSink {
    fn shown(&self, session: &LiveSession) -> bool {
        !self.0.spares.borrow().contains(&session.id)
    }
}

impl LiveSessionSink for EngineSink {
    fn head(&self, session: &Rc<LiveSession>) {
        self.0.head_changed(session);
    }

    fn items(&self, session: &Rc<LiveSession>, patch: SessionItemsPatch) {
        if self.shown(session) {
            self.0.host.emit(&session_items_topic(&session.id), &patch);
        }
    }

    fn composer(&self, session: &Rc<LiveSession>, injection: ComposerInjection) {
        if self.shown(session) {
            self.0.host.emit(&session_composer_topic(&session.id), &injection);
        }
    }

    fn request(&self, session: &Rc<LiveSession>, request: LiveSessionRequest) {
        if let Some(owner) = self.0.owner(session) {
            owner.request(session, request);
        }
    }
}

struct QuietSink;

impl LiveSessionSink for QuietSink {
    fn head(&self, _session: &Rc<LiveSession>) {}

    fn items(&self, _session: &Rc<LiveSession>, _patch: SessionItemsPatch) {}

    fn composer(&self, _session: &Rc<LiveSession>, _injection: ComposerInjection) {}

    fn request(&self, _session: &Rc<LiveSession>, _request: LiveSessionRequest) {}
}

struct EngineModels(Rc<SessionEngine>);

impl SessionModels for EngineModels {
    fn menu(&self, session: &LiveSession) -> SessionModelMenu {
        let model = session.model();
        session_model_menu(&ModelMenuInput { agents: &self.0.agents, catalog: &self.0.models, agent: session.agent(), status: &model.status })
    }

    fn resolve(&self, value: &str, session: &LiveSession) -> ModelRef {
        self.0.resolve_model(value, session.agent())
    }

    fn chosen(&self, reference: &ModelRef) {
        let _ = self.0.permission_modes.remember_agent(reference.agent);
    }
}

struct SleepTarget {
    session: Rc<LiveSession>,
    clients: Rc<ClientRegistry>,
}

impl SleepWatchTarget for SleepTarget {
    fn id(&self) -> String {
        self.session.id.clone()
    }

    fn turn_started_at(&self) -> Option<i64> {
        let model = self.session.model();
        model.status.is_turn_active.then(|| model.status.turn_started_at.unwrap_or(0))
    }

    fn revision(&self) -> i64 {
        self.session.model().revision
    }

    fn waiting(&self) -> bool {
        let model = self.session.model();
        let running = |content: &ConversationContent| matches!(content, ConversationContent::Tool { call } if call.state == ToolCallState::Running);
        !model.pending.is_empty() || !model.queued.is_empty() || model.items.iter().any(|item| running(&item.content))
    }

    fn continue_after_sleep(&self) {
        let session = self.session.clone();
        self.clients.when_attended(move || session.continue_after_sleep());
    }
}

fn memory_key(target: &TerminalLaunchTarget, agent: AgentKind) -> String {
    PermissionModeMemory::key(&target.directory, target.worktree_of.as_deref(), agent)
}

fn open_external(url: &str) {
    let opening = ShellProcessRunner.run("/usr/bin/open", &[url], ProcessRunOptions::default());
    rt::spawn(async move { _ = opening.await });
}

async fn until_loaded(controller: &Rc<LiveSessionController>) -> Result<()> {
    let deadline = time::now_ms() + TRANSCRIPT_TIMEOUT_MS;
    loop {
        let model = controller.snapshot();
        if model.status.exit_code.is_some() {
            let reason = model.items.iter().rev().find_map(|item| match &item.content {
                ConversationContent::Notice { notice } if notice.kind == NoticeKind::Error => Some(notice.text.clone()),
                _ => None,
            });
            bail!("{}", reason.unwrap_or_else(|| t!("Couldn't read the earlier conversation.")));
        }
        if !model.replaying && model.status.session_id.is_some() && model.status.is_starting != Some(true) {
            return Ok(());
        }
        if time::now_ms() > deadline {
            bail!("{}", t!("Reading the earlier conversation is taking too long."));
        }
        rt::sleep(TRANSCRIPT_POLL_MS).await;
    }
}

fn transcript_of(controller: &Rc<LiveSessionController>, input: &TranscriptInput, cwd: String) -> SessionTranscript {
    let target =
        TerminalLaunchTarget { kind: TerminalLaunchTargetKind::Home, label: input.title.clone().unwrap_or_default(), directory: cwd, worktree_of: None };
    let session = LiveSession::new(LiveSessionInit::new(target, controller.clone(), Rc::new(QuietSink)));
    if let Some(title) = input.title.clone().filter(|title| !title.is_empty()) {
        session.set_custom_title(Some(title));
    }
    SessionTranscript { head: SessionHead { phase: LiveSessionPhase::Exited { code: 0 }, ..session.head() }, items: controller.snapshot().items }
}
