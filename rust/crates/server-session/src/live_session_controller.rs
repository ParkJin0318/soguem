use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use agent_drivers::{
    AgentCliContext, AgentConnection, AgentDefinition, AgentError, AgentErrorCode, AgentInspectTopic, AgentKind, AgentMcpControl, AgentRunPlan,
    AgentRunRequest, AgentRunner, AgentSession, AgentSessionInit, AgentSessionSpec, AutoAllow, BackgroundTaskState, FileRewind, ForkPoint, ImageAttachment,
    InspectSection, ListedSession, LiveSessionStartError, McpAction, McpServerState, McpSignIn, PermissionDecision, PromptInput, PromptOrigin, PromptOutcome,
    PromptSettle, ReloadOutcome, SessionAbilities, SessionClaims, SessionClose, SessionEvent, SessionInteraction, SessionMode, SessionOpen, SessionPreferences,
    SessionServerSwitch, SessionUpdate, SteerOutcome, TaskOutput, ThinkingDisplay, agent_error_code, config_by_category, connection_error_text,
    stop_background_display, stop_background_prompt, version_section,
};
use futures::channel::oneshot;
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use jskit::time::now_ms;
use jskit::{Result, text, value};
use serde_json::Value;
use shared_base::{new_id, t};
use shared_session::{
    CommandCard, ConversationEvent, ConversationItem, ConversationModel, ConversationReducer, ImageStore, LiveSessionStatus, Notice, NoticeKind,
    PendingInteraction, QueuedMessage, SessionReady, SessionReadyModes, ToolCall, compose_attachments, denial_feedback_prompt, has_exited, has_own_user_turn,
    merged_queued, new_conversation_model, new_queued_message, side_question_prompt, split_attachments,
};

use crate::detached::detached;
use crate::features::{
    Branch, BranchPlan, Fidelity, FidelityContext, SessionFeature, branch_carry, branch_plan, feature_fidelity, human_turn_point, is_app_tracked_task,
    output_file_tail, output_tail,
};

#[derive(Default)]
struct Observer {
    dirty: Cell<bool>,
    finished: Cell<bool>,
    waiter: RefCell<Option<oneshot::Sender<Option<ConversationModel>>>>,
}

pub struct Snapshots {
    controller: Rc<LiveSessionController>,
    observer: Rc<Observer>,
}

impl Snapshots {
    pub fn next(&self) -> LocalFuture<Option<ConversationModel>> {
        if self.observer.dirty.replace(false) {
            return ready(Some(self.controller.snapshot()));
        }
        if self.observer.finished.get() {
            return ready(None);
        }
        let (sender, receiver) = oneshot::channel();
        self.observer.waiter.replace(Some(sender));
        boxed(async move { receiver.await.ok().flatten() })
    }
}

impl Drop for Snapshots {
    fn drop(&mut self) {
        self.observer.finished.set(true);
        self.controller.observers.borrow_mut().retain(|observer| !Rc::ptr_eq(observer, &self.observer));
        if let Some(waiter) = self.observer.waiter.take() {
            let _ = waiter.send(None);
        }
    }
}

pub struct AgentSessionStart {
    pub agent: Rc<dyn AgentDefinition>,
    pub spec: AgentSessionSpec,
    pub open: Option<SessionOpen>,
    pub preferences: Option<SessionPreferences>,
    pub auto_allow: Option<AutoAllow>,
    pub connection: Option<Rc<dyn AgentConnection>>,
}

impl AgentSessionStart {
    pub fn new(agent: Rc<dyn AgentDefinition>, spec: AgentSessionSpec) -> Self {
        AgentSessionStart { agent, spec, open: None, preferences: None, auto_allow: None, connection: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliOutput {
    pub exit_code: i64,
    pub stdout: String,
    pub stderr: String,
}

pub type SessionCli = Rc<dyn Fn(Vec<String>) -> LocalFuture<Result<CliOutput>>>;

pub struct LiveSessionControllerInit {
    pub id: String,
    pub start: AgentSessionStart,
    pub claims: Option<Rc<SessionClaims>>,
    pub on_user_turn: Option<Rc<dyn Fn(&str)>>,
    pub runner: Option<Rc<dyn AgentRunner>>,
    pub before_send: Option<Rc<dyn Fn()>>,
    pub cli: Option<SessionCli>,
    pub session_servers: Option<Rc<dyn SessionServerSwitch>>,
}

impl LiveSessionControllerInit {
    pub fn new(id: impl Into<String>, start: AgentSessionStart) -> Self {
        LiveSessionControllerInit { id: id.into(), start, claims: None, on_user_turn: None, runner: None, before_send: None, cli: None, session_servers: None }
    }
}

#[derive(Clone, Default)]
pub struct CarriedConversation {
    pub items: Vec<Rc<ConversationItem>>,
    pub images: Option<ImageStore>,
    pub app_turns: Vec<String>,
}

const SIDE_QUESTION_TIMEOUT_SECONDS: f64 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpReach {
    Live,
    NextSession,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct McpSignInWatch {
    pub poll_ms: u64,
    pub watch_ms: i64,
}

impl Default for McpSignInWatch {
    fn default() -> Self {
        McpSignInWatch { poll_ms: 2_000, watch_ms: 10 * 60_000 }
    }
}

#[derive(Default)]
struct Outgoing {
    text: String,
    images: Vec<ImageAttachment>,
    display: Option<String>,
    origin: Option<PromptOrigin>,
    settles: Vec<PromptSettle>,
    shown: bool,
}

impl Outgoing {
    fn input(&self) -> PromptInput {
        prompt_input(&self.text, &self.images, Some(self.origin.clone().unwrap_or(PromptOrigin::Human)))
    }

    fn settle(self, outcome: PromptOutcome) {
        settle_each(self.settles, outcome);
    }
}

fn settle_each(settles: Vec<PromptSettle>, outcome: PromptOutcome) {
    for settle in settles {
        settle(outcome);
    }
}

struct PeerMessage {
    text: String,
    origin: PromptOrigin,
    display: String,
}

struct Unqueued {
    message: Rc<QueuedMessage>,
    settles: Vec<PromptSettle>,
}

pub type PendingObserver = Rc<dyn Fn(&[Rc<PendingInteraction>])>;
pub type TurnEndObserver = Rc<dyn Fn(&LiveSessionStatus)>;

pub struct LiveSessionController {
    pub id: String,
    pub agent: AgentKind,
    pub definition: Rc<dyn AgentDefinition>,
    pub session: Rc<AgentSession>,
    pub exited: Deferred<()>,
    open: SessionOpen,
    pub spec: AgentSessionSpec,
    model: RefCell<ConversationModel>,
    observers: RefCell<Vec<Rc<Observer>>>,
    started: Cell<bool>,
    ended: Cell<bool>,
    refreshing_subagents: Cell<bool>,
    on_user_turn: Option<Rc<dyn Fn(&str)>>,
    on_pending_change: RefCell<Option<PendingObserver>>,
    on_turn_end: RefCell<Option<TurnEndObserver>>,
    queued_settles: RefCell<IndexMap<String, Vec<PromptSettle>>>,
    peer_queue: RefCell<std::collections::VecDeque<PeerMessage>>,
    app_turns: RefCell<IndexSet<String>>,
    runner: Option<Rc<dyn AgentRunner>>,
    before_send: Option<Rc<dyn Fn()>>,
    cli: Option<SessionCli>,
    session_servers: Option<Rc<dyn SessionServerSwitch>>,
    mcp_sign_ins: RefCell<HashMap<String, u64>>,
}

impl LiveSessionController {
    pub fn new(init: LiveSessionControllerInit) -> Rc<Self> {
        let AgentSessionStart { agent: definition, spec, open, preferences, auto_allow, connection } = init.start;
        let open = open.unwrap_or(SessionOpen::New);
        let agent = definition.kind();
        let session = AgentSession::new(AgentSessionInit {
            open: Some(open.clone()),
            preferences,
            auto_allow,
            connection,
            claims: init.claims,
            ..AgentSessionInit::new(init.id.clone(), definition.clone(), spec.clone())
        });
        let mut model = new_conversation_model();
        model.status.agent = Some(agent);
        model.status.cwd = Some(spec.cwd.clone());
        if let SessionOpen::Resume { session_id, .. } = &open {
            model.status.session_id = Some(session_id.clone());
        }
        let controller = Rc::new(LiveSessionController {
            id: init.id,
            agent,
            definition,
            exited: session.exited.clone(),
            session,
            open,
            spec,
            model: RefCell::new(model),
            observers: RefCell::default(),
            started: Cell::default(),
            ended: Cell::default(),
            refreshing_subagents: Cell::default(),
            on_user_turn: init.on_user_turn,
            on_pending_change: RefCell::default(),
            on_turn_end: RefCell::default(),
            queued_settles: RefCell::default(),
            peer_queue: RefCell::default(),
            app_turns: RefCell::default(),
            runner: init.runner,
            before_send: init.before_send,
            cli: init.cli,
            session_servers: init.session_servers,
            mcp_sign_ins: RefCell::default(),
        });
        let weak = Rc::downgrade(&controller);
        controller.session.listen(move |event| {
            if let Some(controller) = weak.upgrade() {
                controller.receive(event);
            }
        });
        controller
    }

    pub fn pid(&self) -> Option<u32> {
        self.session.pid()
    }

    pub fn stderr_tail(&self) -> String {
        self.session.stderr_tail()
    }

    pub fn session_id(&self) -> Option<String> {
        self.session.session_id()
    }

    pub fn abilities(&self) -> SessionAbilities {
        self.session.abilities()
    }

    pub fn set_observers(&self, on_pending_change: Option<PendingObserver>, on_turn_end: Option<TurnEndObserver>) {
        self.on_pending_change.replace(on_pending_change);
        self.on_turn_end.replace(on_turn_end);
    }

    pub fn snapshot(&self) -> ConversationModel {
        self.model.borrow().clone()
    }

    pub fn status(&self) -> LiveSessionStatus {
        self.model.borrow().status.clone()
    }

    fn has_exited(&self) -> bool {
        has_exited(&self.model.borrow().status)
    }

    fn turn_active(&self) -> bool {
        self.model.borrow().status.is_turn_active
    }

    pub fn snapshots(self: &Rc<Self>) -> Snapshots {
        let observer = Rc::new(Observer { dirty: Cell::new(true), finished: Cell::new(self.has_exited()), waiter: RefCell::default() });
        self.observers.borrow_mut().push(observer.clone());
        Snapshots { controller: self.clone(), observer }
    }

    fn notify_observers(&self) {
        let observers = self.observers.borrow().clone();
        for observer in observers {
            let delivered = observer.waiter.take().is_some_and(|waiter| waiter.send(Some(self.snapshot())).is_ok());
            if !delivered {
                observer.dirty.set(true);
            }
        }
    }

    fn finish_observers(&self) {
        for observer in self.observers.take() {
            observer.finished.set(true);
            if let Some(waiter) = observer.waiter.take() {
                let _ = waiter.send(None);
            }
        }
    }

    fn apply(&self, event: ConversationEvent) {
        if self.ended.get() && !matches!(event, ConversationEvent::ProcessExited { .. }) {
            return;
        }
        let changed = {
            let mut model = self.model.borrow_mut();
            let before: Vec<String> = model.pending.iter().map(|pending| pending.request_id().to_owned()).collect();
            ConversationReducer::apply(event, &mut model, now_ms());
            let same = model.pending.len() == before.len() && model.pending.iter().zip(&before).all(|(pending, before)| pending.request_id() == before);
            (!same).then(|| model.pending.clone())
        };
        if let Some(pending) = changed {
            let observer = self.on_pending_change.borrow().clone();
            if let Some(observer) = observer {
                observer(&pending);
            }
        }
        self.notify_observers();
    }

    pub fn start(self: &Rc<Self>, initial_prompt: Option<&str>, automatic: Option<&str>, settle: Option<PromptSettle>) -> Result<()> {
        if self.started.get() {
            return Ok(());
        }
        let settle = Cell::new(settle);
        let started = self.session.start_with(|| {
            self.started.set(true);
            self.model.borrow_mut().status.is_starting = Some(true);
            let settle = settle.take();
            match (initial_prompt.filter(|prompt| !text::trim(prompt).is_empty()), automatic) {
                (Some(prompt), None) => self.send(prompt, Vec::new(), None, settle),
                (Some(prompt), Some(display)) => self.deliver(
                    Outgoing {
                        text: prompt.to_owned(),
                        display: Some(display.to_owned()),
                        origin: Some(PromptOrigin::AutoContinuation),
                        settles: settle.into_iter().collect(),
                        ..Default::default()
                    },
                    false,
                ),
                (None, _) => drop_settle(settle),
            }
        });
        started.inspect_err(|error| {
            if error.find::<LiveSessionStartError>().is_none() {
                drop_settle(settle.take());
            }
        })
    }

    pub fn replay_recorded(&self, updates: &[SessionUpdate]) {
        self.apply(ConversationEvent::Replay { active: true });
        for update in updates {
            self.apply_update(update);
        }
        self.apply(ConversationEvent::Replay { active: false });
    }

    pub fn carry(&self, conversation: CarriedConversation) {
        if self.started.get() || conversation.items.is_empty() {
            return;
        }
        self.app_turns.borrow_mut().extend(conversation.app_turns);
        self.apply(ConversationEvent::Carried { items: conversation.items, images: conversation.images });
    }

    pub fn conversation(&self) -> CarriedConversation {
        let model = self.model.borrow();
        CarriedConversation { items: model.items.clone(), images: Some(model.images.clone()), app_turns: self.app_turns.borrow().iter().cloned().collect() }
    }

    fn hides(&self, update: &SessionUpdate) -> bool {
        matches!(update, SessionUpdate::Thought { .. }) && self.spec.thinking_display == Some(ThinkingDisplay::Omitted)
    }

    pub fn carry_recorded(&self, updates: &[SessionUpdate]) {
        let recorded = ConversationReducer::replay(updates.iter().filter(|update| !self.hides(update)).cloned());
        self.carry(CarriedConversation { items: recorded.items, images: Some(recorded.images), app_turns: Vec::new() });
    }

    fn apply_update(&self, update: &SessionUpdate) {
        if !self.hides(update) {
            self.apply(ConversationEvent::Update { update: update.clone() });
        }
    }

    fn receive(self: &Rc<Self>, event: &SessionEvent) {
        match event {
            SessionEvent::Replay { active } => self.apply(ConversationEvent::Replay { active: *active }),
            SessionEvent::Opened { opened } => {
                let modes = opened.modes.as_ref().map(|modes| SessionReadyModes { current: modes.current.clone(), modes: modes.modes.clone() });
                self.apply(ConversationEvent::SessionReady {
                    ready: SessionReady { session_id: opened.session_id.clone(), agent: self.agent, modes, config_options: opened.config_options.clone() },
                });
            }
            SessionEvent::Ready => {
                if self.open != SessionOpen::New {
                    rt::spawn(self.refresh_subagents());
                }
            }
            SessionEvent::Failed { message, .. } => self.add_notice(Notice { kind: NoticeKind::Error, text: message.clone() }),
            SessionEvent::Update { update } => self.apply_update(update),
            SessionEvent::BackgroundTask { update } => self.apply(ConversationEvent::BackgroundTask { update: update.clone() }),
            SessionEvent::McpServers { servers } => self.apply(ConversationEvent::McpServers { servers: servers.clone() }),
            SessionEvent::TurnStarted => {
                if !self.ended.get() && !self.has_exited() {
                    self.apply(ConversationEvent::TurnStarted);
                }
            }
            SessionEvent::TurnEnded { stop_reason, usage, duration_ms } => {
                self.close_turn(ConversationEvent::TurnEnded { stop_reason: stop_reason.clone(), usage: *usage, duration_ms: *duration_ms })
            }
            SessionEvent::TurnFailed { message } => self.close_turn(ConversationEvent::TurnFailed { message: message.clone() }),
            SessionEvent::Permission { request_id, request } => {
                self.apply(ConversationEvent::Permission { request_id: request_id.clone(), request: request.clone() });
            }
            SessionEvent::Elicitation { request_id, elicitation } => {
                self.apply(ConversationEvent::Elicitation { request_id: request_id.clone(), elicitation: elicitation.clone() });
            }
            SessionEvent::Withdrawn { request_id, interaction: SessionInteraction::Permission } => self.respond(request_id, PermissionDecision::Cancelled),
            SessionEvent::Withdrawn { request_id, .. } => self.answer(request_id, cancelled_answer()),
            SessionEvent::Exited { code, .. } => self.process_exited(i64::from(*code)),
            SessionEvent::TurnOpened { .. } | SessionEvent::Answered { .. } => {}
        }
    }

    pub fn announced(&self, name: &str) -> LocalFuture<bool> {
        self.session.announced(name)
    }

    pub fn announced_within(&self, name: &str, timeout_ms: u64) -> LocalFuture<bool> {
        self.session.announced_within(name, timeout_ms)
    }

    pub fn note_guard(&self, tool_name: &str, command: Option<&str>, reason: &str) {
        self.session.note_guard(tool_name, command, reason);
    }

    pub fn note_passed(&self, tool_name: &str, command: Option<&str>) {
        self.session.note_passed(tool_name, command);
    }

    fn process_exited(&self, code: i64) {
        if self.ended.get() {
            return;
        }
        let queued = self.queued_settles.take();
        for settles in queued.into_values() {
            settle_each(settles, PromptOutcome::Dropped);
        }
        self.apply(ConversationEvent::ProcessExited { code });
        self.ended.set(true);
        self.finish_observers();
    }

    pub fn send(self: &Rc<Self>, text: &str, images: Vec<ImageAttachment>, display: Option<&str>, settle: Option<PromptSettle>) {
        let trimmed = text.trim();
        if (trimmed.is_empty() && images.is_empty()) || self.has_exited() {
            drop_settle(settle);
            return;
        }
        if self.turn_active() {
            let message = QueuedMessage { images, ..new_queued_message(trimmed) };
            if let Some(settle) = settle {
                self.queued_settles.borrow_mut().insert(message.id.clone(), vec![settle]);
            }
            self.apply(ConversationEvent::Queue { message: Rc::new(message) });
            return;
        }
        self.deliver(
            Outgoing { text: trimmed.to_owned(), images, display: display.map(str::to_owned), settles: settle.into_iter().collect(), ..Default::default() },
            false,
        );
    }

    pub fn send_now(self: &Rc<Self>, text: &str, images: Vec<ImageAttachment>, display: Option<&str>) {
        let trimmed = text.trim();
        if (trimmed.is_empty() && images.is_empty()) || self.has_exited() {
            return;
        }
        self.deliver(Outgoing { text: trimmed.to_owned(), images, display: display.map(str::to_owned), ..Default::default() }, true);
    }

    pub fn send_from(self: &Rc<Self>, text: &str, origin: PromptOrigin, display: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() || self.has_exited() {
            return false;
        }
        let message = PeerMessage { text: trimmed.to_owned(), origin, display: display.to_owned() };
        if self.turn_active() {
            self.peer_queue.borrow_mut().push_back(message);
        } else {
            self.deliver_peer(message);
        }
        true
    }

    fn deliver_peer(self: &Rc<Self>, PeerMessage { text, origin, display }: PeerMessage) {
        self.deliver(Outgoing { text, display: Some(display), origin: Some(origin), ..Default::default() }, false);
    }

    pub fn is_app_turn(&self, item_id: &str) -> bool {
        self.app_turns.borrow().contains(item_id)
    }

    fn deliver(self: &Rc<Self>, outgoing: Outgoing, now: bool) {
        if !self.session.is_ready() {
            self.show(&outgoing);
            self.hand_over(outgoing);
            return;
        }
        if now && self.session.abilities().steering && self.session.open_prompts() > 0 {
            self.steer(outgoing);
            return;
        }
        self.dispatch(outgoing);
    }

    fn hand_over(&self, outgoing: Outgoing) {
        let input = outgoing.input();
        let settles = outgoing.settles;
        self.session.dispatch(input, Some(Box::new(move |outcome| settle_each(settles, outcome))));
    }

    fn steer(self: &Rc<Self>, outgoing: Outgoing) {
        if !self.session.is_open() || self.has_exited() {
            outgoing.settle(PromptOutcome::Dropped);
            return;
        }
        self.show(&outgoing);
        let steering = self.session.steer(outgoing.input());
        let controller = self.clone();
        rt::spawn(async move {
            match rt::caught(steering).await {
                Ok(SteerOutcome::Injected) => outgoing.settle(PromptOutcome::Accepted),
                Ok(SteerOutcome::Idle) => controller.dispatch(Outgoing { shown: true, ..outgoing }),
                Err(_) => outgoing.settle(PromptOutcome::Dropped),
            }
        });
    }

    fn show(&self, outgoing: &Outgoing) {
        let id = format!("local-{}", new_id());
        if outgoing.origin.is_some() {
            self.app_turns.borrow_mut().insert(id.clone());
        }
        if let Some(on_user_turn) = &self.on_user_turn {
            on_user_turn(&id);
        }
        self.apply(ConversationEvent::LocalUser {
            id,
            text: outgoing.display.as_ref().unwrap_or(&outgoing.text).clone(),
            image_count: Some(outgoing.images.len() as i64),
            images: Some(outgoing.images.clone()),
        });
    }

    fn dispatch(&self, outgoing: Outgoing) {
        if !self.session.is_open() || self.has_exited() {
            outgoing.settle(PromptOutcome::Dropped);
            return;
        }
        if !outgoing.shown {
            self.show(&outgoing);
        }
        self.hand_over(outgoing);
    }

    fn close_turn(self: &Rc<Self>, event: ConversationEvent) {
        self.apply(event);
        let observer = self.on_turn_end.borrow().clone();
        if let Some(observer) = observer {
            observer(&self.status());
        }
        self.flush_queue();
        rt::spawn(self.refresh_subagents());
    }

    fn children(&self, tool_use_id: &str) -> Vec<Rc<ConversationItem>> {
        let model = self.model.borrow();
        model.items.iter().filter(|item| item.parent_tool_use_id.as_deref() == Some(tool_use_id)).cloned().collect()
    }

    pub fn subagent_items(self: &Rc<Self>, tool_use_id: &str) -> LocalFuture<Vec<Rc<ConversationItem>>> {
        let existing = self.children(tool_use_id);
        if !existing.is_empty() {
            return ready(existing);
        }
        let refreshing = self.refresh_subagents();
        let (controller, tool_use_id) = (self.clone(), tool_use_id.to_owned());
        boxed(async move {
            refreshing.await;
            controller.children(&tool_use_id)
        })
    }

    pub fn refresh_subagents(self: &Rc<Self>) -> LocalFuture<()> {
        let Some(subagents) = self.session.subagents() else { return ready(()) };
        if !self.session.is_open() || self.refreshing_subagents.get() || self.has_exited() {
            return ready(());
        }
        let calls: Vec<String> = {
            let model = self.model.borrow();
            let own = model.items.iter().filter(|item| item.parent_tool_use_id.is_none() && !item.is_carried());
            own.filter(|item| item.call().is_some_and(|call| call.name == subagents.tool())).map(|item| item.id.clone()).collect()
        };
        if calls.is_empty() {
            return ready(());
        }
        self.refreshing_subagents.set(true);
        let reading = subagents.transcripts();
        let controller = self.clone();
        detached(async move {
            let transcripts = reading.await.unwrap_or_default();
            if !controller.has_exited() {
                for (parent_tool_use_id, updates) in calls.into_iter().zip(transcripts) {
                    if !updates.is_empty() {
                        controller.apply(ConversationEvent::SubagentReplay { parent_tool_use_id, updates });
                    }
                }
            }
            controller.refreshing_subagents.set(false);
        })
    }

    pub fn send_queued_now(self: &Rc<Self>, id: &str) {
        let Some(Unqueued { message, settles }) = self.unqueue(id) else { return };
        self.deliver(Outgoing { text: message.text.clone(), images: message.images.clone(), settles, ..Default::default() }, true);
    }

    pub fn take_queued(&self, id: &str) -> Option<Rc<QueuedMessage>> {
        let Unqueued { message, settles } = self.unqueue(id)?;
        settle_each(settles, PromptOutcome::Dropped);
        Some(message)
    }

    fn unqueue(&self, id: &str) -> Option<Unqueued> {
        let message = self.model.borrow().queued.iter().find(|queued| queued.id == id).cloned()?;
        let settles = self.queued_settles.borrow_mut().shift_remove(id).unwrap_or_default();
        self.apply(ConversationEvent::Unqueue { id: id.to_owned() });
        Some(Unqueued { message, settles })
    }

    fn flush_queue(self: &Rc<Self>) {
        let peer = self.peer_queue.borrow_mut().pop_front();
        let idle = !self.turn_active() && !self.has_exited();
        if let Some(peer) = peer.filter(|_| idle) {
            self.deliver_peer(peer);
            return;
        }
        let queued: Vec<String> = self.model.borrow().queued.iter().map(|message| message.id.clone()).collect();
        if queued.is_empty() || !idle {
            return;
        }
        let taken: Vec<Unqueued> = queued.iter().filter_map(|id| self.unqueue(id)).collect();
        let (messages, settles): (Vec<_>, Vec<_>) = taken.into_iter().map(|each| (each.message, each.settles)).unzip();
        let merged = merged_queued(&messages);
        self.deliver(Outgoing { text: merged.text, images: merged.images, settles: settles.into_iter().flatten().collect(), ..Default::default() }, false);
    }

    fn pending(&self, request_id: &str) -> Option<Rc<PendingInteraction>> {
        self.model.borrow().pending.iter().find(|pending| pending.request_id() == request_id).cloned()
    }

    pub fn respond(self: &Rc<Self>, request_id: &str, decision: PermissionDecision) {
        if !self.pending(request_id).is_some_and(|pending| pending.permission().is_some()) {
            return;
        }
        let feedback = match &decision {
            PermissionDecision::Selected { feedback: Some(feedback), .. } => text::trim(feedback).to_owned(),
            _ => String::new(),
        };
        let carried = !feedback.is_empty() && self.session.abilities().deny_feedback;
        let sent = match decision {
            PermissionDecision::Selected { option_id, .. } if !carried => PermissionDecision::Selected { option_id, feedback: None },
            decision => decision,
        };
        self.session.respond(request_id, sent);
        self.resolve_pending(request_id);
        if !feedback.is_empty() && !carried {
            self.about_to_send();
            self.send_now(&denial_feedback_prompt(&feedback), Vec::new(), Some(&feedback));
        }
    }

    fn about_to_send(&self) {
        if let Some(before_send) = &self.before_send {
            before_send();
        }
    }

    pub fn answer(&self, request_id: &str, response: Value) {
        if !self.pending(request_id).is_some_and(|pending| matches!(*pending, PendingInteraction::Elicitation { .. })) {
            return;
        }
        self.session.answer(request_id, response);
        self.resolve_pending(request_id);
    }

    pub fn interrupt(&self) {
        if !self.turn_active() || !self.session.is_open() {
            return;
        }
        let pending = self.model.borrow().pending.clone();
        for pending in pending {
            self.session.respond(pending.request_id(), PermissionDecision::Cancelled);
            self.session.answer(pending.request_id(), cancelled_answer());
            self.resolve_pending(pending.request_id());
        }
        self.session.cancel();
    }

    fn set_config(self: &Rc<Self>, config_id: &str, value: &str, failed: impl FnOnce(String) -> String + 'static) {
        let setting = self.session.set_config(config_id, value);
        let controller = self.clone();
        rt::spawn(async move {
            if let Err(error) = setting.await {
                controller.add_notice(Notice { kind: NoticeKind::Error, text: failed(connection_error_text(&error)) });
            }
        });
    }

    fn config_id(&self, category: &str) -> Option<String> {
        config_by_category(Some(&self.model.borrow().status.config_options), category).map(|option| option.id.clone())
    }

    fn info(&self, text: String) {
        self.add_notice(Notice { kind: NoticeKind::Info, text });
    }

    pub fn set_model(self: &Rc<Self>, value: &str) {
        match self.config_id("model") {
            Some(id) => self.set_config(&id, value, |error| t!("Couldn't change the model · {error}", error = error)),
            None => self.info(t!("This agent can't change the model.")),
        }
    }

    pub fn set_effort(self: &Rc<Self>, value: &str) {
        match self.config_id("thought_level") {
            Some(id) => self.set_config(&id, value, |error| t!("Couldn't change the effort · {error}", error = error)),
            None => self.info(t!("This agent can't change the effort.")),
        }
    }

    pub fn set_option(self: &Rc<Self>, config_id: &str, value: &str) {
        let name = {
            let model = self.model.borrow();
            let option = model.status.config_options.iter().find(|candidate| candidate.id == config_id);
            option.filter(|option| option.options.iter().any(|choice| choice.value == value)).map(|option| option.name.clone())
        };
        match name {
            Some(name) => self.set_config(config_id, value, move |error| t!("Couldn't change the {name} setting · {error}", name = name, error = error)),
            None => self.info(t!("This agent doesn't have that setting.")),
        }
    }

    pub fn set_permission_mode(self: &Rc<Self>, mode_id: &str) {
        let config_id = self.config_id("mode").unwrap_or_else(|| "mode".to_owned());
        self.set_config(&config_id, mode_id, |error| t!("Couldn't change the mode · {error}", error = error));
    }

    pub fn modes(&self) -> Rc<Vec<SessionMode>> {
        self.model.borrow().status.modes.clone()
    }

    pub fn list_sessions(&self, cwd: &str) -> LocalFuture<Vec<ListedSession>> {
        if self.has_exited() { ready(Vec::new()) } else { self.session.list_sessions(cwd) }
    }

    pub fn fidelity(&self, feature: SessionFeature) -> Fidelity {
        feature_fidelity(
            feature,
            &FidelityContext {
                running: self.session.is_running() && !self.has_exited(),
                abilities: self.session.abilities(),
                runner: self.runner.is_some(),
                cli: self.cli.is_some(),
            },
        )
    }

    fn native(&self, feature: SessionFeature) -> bool {
        self.fidelity(feature) == Fidelity::Native
    }

    pub fn fork(&self, point: Option<ForkPoint>) -> LocalFuture<Result<SessionOpen>> {
        self.session.fork(point)
    }

    fn items(&self) -> Vec<Rc<ConversationItem>> {
        self.model.borrow().items.clone()
    }

    pub fn branch_plan(&self, before_item_id: Option<&str>) -> Result<BranchPlan> {
        branch_plan(&self.items(), self.native(SessionFeature::Branch), before_item_id)
    }

    pub fn branch(&self, before_item_id: Option<&str>) -> LocalFuture<Result<Branch>> {
        let plan = match self.branch_plan(before_item_id) {
            Ok(plan) => plan,
            Err(error) => return ready(Err(error)),
        };
        let carried = branch_carry(&self.items(), &plan, before_item_id);
        match plan {
            BranchPlan::Empty => ready(Ok(Branch::Empty)),
            BranchPlan::Handoff { handoff } => ready(Ok(Branch::Handoff { handoff, carried })),
            BranchPlan::Native { point } => {
                let forking = self.session.fork(point);
                boxed(async move { Ok(Branch::Native { open: forking.await?, carried }) })
            }
        }
    }

    pub fn side_question(&self, question: &str) -> LocalFuture<Result<String>> {
        if self.native(SessionFeature::SideQuestion) {
            let asking = self.session.side_question(question);
            return boxed(async move { Ok(asking.await?.unwrap_or_default()) });
        }
        let Some(runner) = &self.runner else { return ready(Err(AgentError::unsupported(t!("This session can't take side questions.")))) };
        let (prompt, model) = {
            let model = self.model.borrow();
            (side_question_prompt(&model.items, question), model.status.model.clone().unwrap_or_default())
        };
        let running = runner.run(AgentRunRequest {
            run_id: format!("aside-{}", new_id()),
            executable: self.spec.executable.clone(),
            cwd: Some(self.spec.cwd.clone()),
            timeout: SIDE_QUESTION_TIMEOUT_SECONDS,
            plan: AgentRunPlan { agent: Some(self.agent), prompt, model, builtin_tools: Some(Vec::new()), ..Default::default() },
            ..Default::default()
        });
        boxed(async move {
            let result = running.await?;
            match result.failure {
                Some(failure) => Err(AgentError::new(AgentErrorCode::Rejected, failure)),
                None => Ok(result.text),
            }
        })
    }

    pub fn stop_task(&self, task_id: &str) -> LocalFuture<Result<()>> {
        self.session.stop_task(task_id)
    }

    pub fn stop_background(self: &Rc<Self>, task_id: &str) {
        let task = self.model.borrow().background.iter().find(|task| task.id == task_id).cloned();
        let Some(task) = task.filter(|task| task.state == BackgroundTaskState::Running) else { return };
        let controller = self.clone();
        let (id, title) = (task.id, task.title);
        let ask = {
            let id = id.clone();
            move || {
                controller.about_to_send();
                let (prompt, display) = (stop_background_prompt(&id, &title), stop_background_display(&title));
                if controller.turn_active() {
                    controller.send_now(&prompt, Vec::new(), Some(&display));
                } else {
                    controller.send(&prompt, Vec::new(), Some(&display), None);
                }
            }
        };
        if !self.native(SessionFeature::StopTask) {
            ask();
            return;
        }
        let stopping = self.session.stop_task(&id);
        let controller = self.clone();
        rt::spawn(async move {
            let Err(error) = stopping.await else { return };
            if matches!(agent_error_code(&error), Some(AgentErrorCode::NotFound | AgentErrorCode::Unsupported)) {
                ask();
            } else {
                controller.add_notice(Notice {
                    kind: NoticeKind::Error,
                    text: t!("Couldn't stop the background task · {error}", error = connection_error_text(&error)),
                });
            }
        });
    }

    pub fn task_output(&self, task_id: &str) -> LocalFuture<Result<Option<TaskOutput>>> {
        self.session.task_output(task_id)
    }

    pub fn background_output(self: &Rc<Self>, task_id: &str) -> LocalFuture<TaskOutput> {
        let task = self.model.borrow().background.iter().find(|task| task.id == task_id).cloned();
        let Some(task) = task else { return ready(TaskOutput { text: String::new(), truncated: false }) };
        let asking = (!is_app_tracked_task(&task.id)).then(|| self.session.task_output(&task.id));
        let controller = self.clone();
        boxed(async move {
            if let Some(asking) = asking
                && let Ok(Some(asked)) = asking.await
                && !asked.text.is_empty()
            {
                return output_tail(&asked.text, asked.truncated);
            }
            if let Some(file) = task.output_file.as_deref().and_then(output_file_tail) {
                return file;
            }
            let model = controller.model.borrow();
            let item = task.tool_use_id.as_ref().and_then(|id| model.items.iter().find(|item| item.id == *id));
            output_tail(item.and_then(|item| item.call()).and_then(|call| call.result.as_deref()).unwrap_or_default(), false)
        })
    }

    pub fn rewind_files(&self, point: ForkPoint, dry_run: bool) -> LocalFuture<Result<FileRewind>> {
        self.session.rewind_files(point, dry_run)
    }

    pub fn agent_rewind(&self, item_id: &str, dry_run: bool) -> LocalFuture<Result<Option<FileRewind>>> {
        if !self.native(SessionFeature::FileRewind) {
            return ready(Ok(None));
        }
        let Some(point) = human_turn_point(&self.model.borrow().items, item_id) else { return ready(Ok(None)) };
        let rewinding = self.session.rewind_files(point, dry_run);
        boxed(async move { rewinding.await.map(Some) })
    }

    pub fn reload(&self) -> LocalFuture<Result<Option<ReloadOutcome>>> {
        if !self.native(SessionFeature::Reload) {
            return ready(Ok(None));
        }
        let reloading = self.session.reload();
        boxed(async move { reloading.await.map(Some) })
    }

    pub fn send_to_background(&self, tool_use_id: Option<&str>) -> LocalFuture<Result<()>> {
        self.session.send_to_background(tool_use_id)
    }

    pub fn rename(&self, title: &str) -> LocalFuture<bool> {
        if !self.native(SessionFeature::Rename) {
            return ready(false);
        }
        let renaming = self.session.rename(title);
        boxed(async move { renaming.await.is_ok() })
    }

    pub fn inspect(&self, topic: AgentInspectTopic) -> LocalFuture<Result<Vec<InspectSection>>> {
        let inspecting = self.session.inspect(topic);
        let session = self.session.clone();
        boxed(async move {
            let mut sections = inspecting.await;
            if topic == AgentInspectTopic::Status {
                sections.extend(session.version().map(|version| version_section(&version)));
            }
            Ok(sections)
        })
    }

    pub fn mcp(&self) -> Option<Rc<dyn AgentMcpControl>> {
        self.session.mcp()
    }

    pub fn mcp_servers(self: &Rc<Self>) -> LocalFuture<Option<Vec<McpServerState>>> {
        let listing = self.list_mcp_servers();
        let controller = self.clone();
        boxed(async move {
            let mut servers = listing.await?;
            let Some(switched) = &controller.session_servers else { return Some(servers) };
            let names = switched.names();
            for server in &mut servers {
                if names.contains(&server.name) && !switched.enabled(&server.name) {
                    server.status = "disabled".to_owned();
                }
            }
            if controller.session.is_running() {
                let missing = names.into_iter().filter(|name| !servers.iter().any(|server| server.name == *name));
                let added: Vec<McpServerState> = missing
                    .map(|name| {
                        let status = match (switched.enabled(&name), switched.reached(&name)) {
                            (false, _) => "disabled",
                            (true, true) => "connected",
                            (true, false) => "pending",
                        };
                        McpServerState { name, status: status.to_owned(), detail: None }
                    })
                    .collect();
                servers.extend(added);
            }
            Some(servers)
        })
    }

    fn list_mcp_servers(self: &Rc<Self>) -> LocalFuture<Option<Vec<McpServerState>>> {
        let asking = self.session.mcp().map(|control| control.status());
        let controller = self.clone();
        let elsewhere = move || -> LocalFuture<Option<Vec<McpServerState>>> {
            let live = controller.model.borrow().status.mcp_servers.clone();
            if let Some(live) = live {
                return ready(Some(live.to_vec()));
            }
            let spec = &controller.spec;
            let context = AgentCliContext { executable: spec.executable.clone(), env: spec.env.clone(), cwd: spec.cwd.clone() };
            match controller.definition.mcp().list(&context) {
                Some(listing) => boxed(async move { Some(listing.await.unwrap_or_default()) }),
                None => ready(None),
            }
        };
        let Some(asking) = asking else { return elsewhere() };
        boxed(async move {
            match asking.await {
                Ok(servers) => Some(servers),
                Err(_) => elsewhere().await,
            }
        })
    }

    fn switch_session_server(&self, action: McpAction, server: &str) -> bool {
        match &self.session_servers {
            Some(servers) if action != McpAction::Reconnect && self.session.is_running() => servers.set(server, action == McpAction::Enable),
            _ => false,
        }
    }

    pub fn mcp_reach(&self, action: McpAction, server: &str) -> McpReach {
        if self.session.mcp().is_some() {
            return McpReach::Live;
        }
        let switched = self.session_servers.as_ref().is_some_and(|servers| servers.names().iter().any(|name| name == server));
        if action != McpAction::Reconnect && self.session.is_running() && switched {
            return McpReach::Live;
        }
        if self.cli.is_some() && self.definition.mcp().action(action, server).is_some() { McpReach::NextSession } else { McpReach::None }
    }

    pub fn mcp_act(self: &Rc<Self>, action: McpAction, server: &str, live_only: bool) -> LocalFuture<Result<McpReach>> {
        if let Some(control) = self.session.mcp() {
            let acting = control.act(action, server);
            let (controller, server) = (self.clone(), server.to_owned());
            return boxed(async move {
                if let Err(error) = acting.await {
                    return if controller.switch_session_server(action, &server) { Ok(McpReach::Live) } else { Err(error) };
                }
                if let Some(servers) = controller.session_servers.as_ref().filter(|_| action == McpAction::Enable) {
                    servers.set(&server, true);
                }
                Ok(McpReach::Live)
            });
        }
        if self.switch_session_server(action, server) {
            return ready(Ok(McpReach::Live));
        }
        if live_only {
            return ready(Ok(McpReach::None));
        }
        let way = self.definition.mcp().action(action, server);
        let (Some(argv), Some(cli)) = (way, &self.cli) else { return ready(Err(AgentError::unsupported(t!("This agent can't do that.")))) };
        let running = cli(argv);
        boxed(async move {
            let result = running.await?;
            if result.exit_code == 0 {
                return Ok(McpReach::NextSession);
            }
            let said = if result.stderr.is_empty() { &result.stdout } else { &result.stderr };
            Err(AgentError::new(AgentErrorCode::Rejected, text::trim(said).rsplit('\n').next().unwrap_or_default()))
        })
    }

    pub fn mcp_can_sign_in(&self) -> bool {
        self.session.mcp().is_some_and(|control| control.can_sign_in())
    }

    pub fn mcp_sign_in(self: &Rc<Self>, server: &str) -> LocalFuture<Result<McpSignIn>> {
        self.mcp_sign_in_watched(server, McpSignInWatch::default())
    }

    pub fn mcp_sign_in_watched(self: &Rc<Self>, server: &str, watch: McpSignInWatch) -> LocalFuture<Result<McpSignIn>> {
        let Some(signing) = self.session.mcp().and_then(|control| control.sign_in(server)) else {
            return ready(Err(AgentError::unsupported(t!("You can't sign in to that server from this session."))));
        };
        let (controller, server) = (self.clone(), server.to_owned());
        boxed(async move {
            let opened = signing.await?;
            if opened.reconnects {
                controller.watch_mcp_sign_in(server, watch);
            }
            Ok(opened)
        })
    }

    fn sign_in_turn(&self, server: &str) -> Option<u64> {
        self.mcp_sign_ins.borrow().get(server).copied()
    }

    fn watch_mcp_sign_in(self: &Rc<Self>, server: String, watch: McpSignInWatch) {
        let turn = self.sign_in_turn(&server).unwrap_or(0) + 1;
        self.mcp_sign_ins.borrow_mut().insert(server.clone(), turn);
        let deadline = now_ms() + watch.watch_ms;
        let controller = self.clone();
        rt::spawn(async move {
            while now_ms() < deadline {
                rt::sleep(watch.poll_ms).await;
                let control = controller.session.mcp().filter(|_| !controller.ended.get() && controller.sign_in_turn(&server) == Some(turn));
                let Some(control) = control else { break };
                let Ok(servers) = control.status().await else { continue };
                let status = servers.iter().find(|candidate| candidate.name == server).map(|found| found.status.clone());
                if matches!(status.as_deref(), Some("needs-auth" | "pending")) {
                    continue;
                }
                controller.apply(ConversationEvent::McpServers { servers });
                match status.as_deref() {
                    Some("connected") => controller.info(t!("MCP server {server} · Signed in and attached to this session.", server = &server)),
                    Some("failed") => controller.add_notice(Notice {
                        kind: NoticeKind::Error,
                        text: t!("MCP server {server} · Signed in but couldn't attach · /mcp", server = &server),
                    }),
                    _ => {}
                }
                break;
            }
            if controller.sign_in_turn(&server) == Some(turn) {
                controller.mcp_sign_ins.borrow_mut().remove(&server);
            }
        });
    }

    pub fn add_notice(&self, notice: Notice) {
        self.apply(ConversationEvent::LocalNotice { notice });
    }

    pub fn add_local_tool(&self, call: ToolCall) {
        self.apply(ConversationEvent::LocalTool { call: Rc::new(call) });
    }

    pub fn show_card(&self, id: &str, card: CommandCard) {
        self.apply(ConversationEvent::LocalCard { id: id.to_owned(), card });
    }

    pub fn add_pending(&self, pending: PendingInteraction) {
        self.apply(ConversationEvent::Pending { pending: Rc::new(pending) });
    }

    pub fn resolve_pending(&self, request_id: &str) {
        self.apply(ConversationEvent::Resolved { request_id: request_id.to_owned() });
    }

    fn blank(&self) -> bool {
        !self.session.turn_active() && !has_own_user_turn(&self.model.borrow().items)
    }

    pub fn close(&self, options: SessionClose) -> LocalFuture<()> {
        if !self.session.is_running() {
            return ready(());
        }
        let options = SessionClose { discard: options.discard && self.blank() };
        if !self.turn_active() {
            return self.session.shutdown(options);
        }
        self.interrupt();
        let session = self.session.clone();
        detached(async move {
            rt::sleep(300).await;
            session.shutdown(options).await;
        })
    }

    pub fn terminate_now(&self) {
        self.session.terminate_now();
    }

    pub fn close_blank(&self) -> LocalFuture<()> {
        if self.session.is_running() && self.blank() { self.session.close_conversation(SessionClose { discard: true }) } else { ready(()) }
    }
}

fn drop_settle(settle: Option<PromptSettle>) {
    if let Some(settle) = settle {
        settle(PromptOutcome::Dropped);
    }
}

fn cancelled_answer() -> Value {
    value!({ "action": "cancel" })
}

fn without_blank_start(text: &str) -> &str {
    let blank = &text[..text.len() - text::trim_start(text).len()];
    blank.rfind('\n').map_or(text, |end| &text[end + 1..])
}

pub fn prompt_input(text: &str, images: &[ImageAttachment], origin: Option<PromptOrigin>) -> PromptInput {
    let split = split_attachments(text);
    PromptInput {
        text: compose_attachments(without_blank_start(&split.text), &[], &split.snippets),
        images: images.to_vec(),
        files: split.files.into_iter().map(|file| agent_drivers::PromptFile { path: file.path, directory: file.directory }).collect(),
        origin,
    }
}
