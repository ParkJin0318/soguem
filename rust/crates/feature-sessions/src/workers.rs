use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::Result;
use jskit::rt::{self, LocalFuture, boxed};
use jskit::text::trim;
use server_host::ClientRegistry;
use server_session::{ConsultInput, LiveSession, SessionEngine};
use shared_base::error_message;
use shared_protocol::SessionHead;
use shared_session::{
    AgentKind, CONSULT_SYSTEM_PROMPT, CONSULT_TIMEOUT, ConsultQuestion, ConversationContent, ConversationItem, DelegatedTask, FinishedWorker, LiveSessionPhase,
    NoticeKind, SESSION_MODE, SessionSender, StartedWorker, WorkerIsolation, WorkerOutcome, agent_label, canonical_mode_id, delegate_started_text,
    worker_result_body, worker_result_display, worker_result_prompt, worker_task_display, worker_task_prompt,
};

use crate::{PeerWorkers, WorkerReply, WorkerTools};

pub struct OpenWorkerInput {
    pub parent: Rc<LiveSession>,
    pub title: String,
    pub agent: AgentKind,
    pub model: Option<String>,
    pub permission_mode: String,
    pub worktree: bool,
}

pub struct SessionWorkersInit {
    pub engine: Rc<SessionEngine>,
    pub clients: Rc<ClientRegistry>,
    pub open: Rc<dyn Fn(OpenWorkerInput) -> LocalFuture<Result<Rc<LiveSession>>>>,
    pub limit: Rc<dyn Fn() -> i64>,
    pub publish: Rc<dyn Fn()>,
}

struct WorkerEntry {
    worker: Rc<LiveSession>,
    parent_id: RefCell<String>,
    parent_session_id: RefCell<Option<String>>,
    awaiting: Cell<bool>,
    muted: Cell<bool>,
}

impl WorkerEntry {
    fn parent_id(&self) -> String {
        self.parent_id.borrow().clone()
    }

    fn parent_session_id(&self) -> Option<String> {
        self.parent_session_id.borrow().clone()
    }
}

const MODEL_HINT_LIMIT: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerTurnResult {
    pub outcome: WorkerOutcome,
    pub text: String,
}

pub fn worker_turn_result(items: &[Rc<ConversationItem>]) -> WorkerTurnResult {
    let mut replies = Vec::new();
    let mut errors = Vec::new();
    let mut interrupted = false;
    for item in items.iter().rev().filter(|item| item.parent_tool_use_id.is_none()) {
        match &item.content {
            ConversationContent::User { .. } => break,
            ConversationContent::Assistant { text, .. } => {
                let text = trim(text);
                replies.extend((!text.is_empty()).then(|| text.to_owned()));
            }
            ConversationContent::Notice { notice } => match notice.kind {
                NoticeKind::Interrupted => interrupted = true,
                NoticeKind::Error => errors.push(format!("[Error] {}", notice.text)),
                _ => {}
            },
            _ => {}
        }
    }
    let outcome = match (errors.is_empty(), interrupted) {
        (false, _) => WorkerOutcome::Failed,
        (true, true) => WorkerOutcome::Stopped,
        (true, false) => WorkerOutcome::Finished,
    };
    let text = replies.into_iter().rev().chain(errors.into_iter().rev()).collect::<Vec<_>>().join("\n\n");
    WorkerTurnResult { outcome, text }
}

pub struct SessionWorkers {
    init: SessionWorkersInit,
    entries: RefCell<IndexMap<String, Rc<WorkerEntry>>>,
    opening: RefCell<IndexMap<String, i64>>,
}

struct OpeningWorker<'a> {
    parent_id: &'a str,
    opening: &'a RefCell<IndexMap<String, i64>>,
}

impl<'a> OpeningWorker<'a> {
    fn begin(parent_id: &'a str, opening: &'a RefCell<IndexMap<String, i64>>) -> Self {
        *opening.borrow_mut().entry(parent_id.to_owned()).or_insert(0) += 1;
        OpeningWorker { parent_id, opening }
    }
}

impl Drop for OpeningWorker<'_> {
    fn drop(&mut self) {
        let mut opening = self.opening.borrow_mut();
        let left = opening.get(self.parent_id).copied().unwrap_or(1) - 1;
        if left > 0 {
            opening.insert(self.parent_id.to_owned(), left);
        } else {
            opening.shift_remove(self.parent_id);
        }
    }
}

impl SessionWorkers {
    pub fn new(init: SessionWorkersInit) -> Rc<Self> {
        let engine = init.engine.clone();
        let workers = Rc::new(SessionWorkers { init, entries: RefCell::default(), opening: RefCell::default() });
        let weak = Rc::downgrade(&workers);
        engine.on_phase_change(move |change| {
            if let Some(workers) = weak.upgrade() {
                workers.phase_changed(&change.session, &change.head, change.previous);
            }
        });
        workers
    }

    fn all(&self) -> Vec<Rc<WorkerEntry>> {
        self.entries.borrow().values().cloned().collect()
    }

    fn entry(&self, worker_id: &str) -> Option<Rc<WorkerEntry>> {
        self.entries.borrow().get(worker_id).cloned()
    }

    fn session(&self, id: Option<&str>) -> Option<Rc<LiveSession>> {
        self.init.engine.session(id?)
    }

    pub fn outstanding(&self, session: &Rc<LiveSession>) -> i64 {
        let opening = self.opening.borrow().get(&session.id).copied().unwrap_or(0);
        let running = self.all().iter().filter(|entry| entry.awaiting.get() && self.owns(session, entry) && entry.worker.is_running()).count();
        opening + running as i64
    }

    fn owns(&self, session: &Rc<LiveSession>, entry: &WorkerEntry) -> bool {
        let parent_id = entry.parent_id();
        if parent_id == session.id {
            return true;
        }
        let Some(parent_session_id) = entry.parent_session_id() else { return false };
        session.session_id() == Some(parent_session_id) && !self.session(Some(&parent_id)).is_some_and(|parent| parent.is_running())
    }

    fn parent_of(&self, entry: &WorkerEntry) -> Option<Rc<LiveSession>> {
        let engine = &self.init.engine;
        if let Some(direct) = engine.session(&entry.parent_id()).filter(|direct| direct.is_running()) {
            return Some(direct);
        }
        let parent_session_id = entry.parent_session_id()?;
        let reopened = engine
            .all_sessions()
            .into_iter()
            .find(|session| session.is_running() && session.id != entry.worker.id && session.session_id().as_ref() == Some(&parent_session_id))?;
        entry.parent_id.replace(reopened.id.clone());
        entry.worker.worker_of.replace(Some(reopened.id.clone()));
        Some(reopened)
    }

    async fn start_worker(self: Rc<Self>, parent_id: Option<String>, task: DelegatedTask) -> WorkerReply {
        let Some(parent) = self.session(parent_id.as_deref()).filter(|parent| parent.is_running()) else {
            return WorkerReply::refused("This session is not open in the app, so it cannot start a worker.");
        };
        if parent.worker_of().is_some() {
            return WorkerReply::refused("A worker session cannot delegate further. Do the task yourself and report back.");
        }
        if !parent.accepts_peers() {
            return WorkerReply::refused(
                "This folder's settings refuse messages between sessions (crossSessionInbound: refuse), so a worker cannot be started here.",
            );
        }
        let limit = (self.init.limit)();
        if self.outstanding(&parent) >= limit {
            return WorkerReply::refused(format!(
                "You already have {limit} workers running (the limit). Wait for a result or stop one with stop_worker before starting another."
            ));
        }
        let agent = match self.agent_for(task.agent, task.model.as_deref(), parent.agent()) {
            Ok(agent) => agent,
            Err(error) => return WorkerReply::refused(error_message(error)),
        };
        let label = agent_label(agent);
        let from = SessionSender { id: parent.id.clone(), title: parent.title() };
        let opened = {
            let _opening = OpeningWorker::begin(&parent.id, &self.opening);
            (self.init.open)(OpenWorkerInput {
                parent: parent.clone(),
                title: task.title,
                agent,
                model: task.model,
                permission_mode: inherited_mode(&parent),
                worktree: task.isolation == Some(WorkerIsolation::Worktree),
            })
            .await
        };
        let worker = match opened {
            Ok(worker) => worker,
            Err(error) => return WorkerReply::refused(format!("Could not start the {label} worker: {}", error_message(error))),
        };
        if let Some(error) = worker.start_error() {
            return WorkerReply::refused(format!("Could not start the {label} worker: {error}"));
        }
        self.entries.borrow_mut().insert(
            worker.id.clone(),
            Rc::new(WorkerEntry {
                worker: worker.clone(),
                parent_id: RefCell::new(parent.id.clone()),
                parent_session_id: RefCell::new(parent.session_id()),
                awaiting: Cell::new(true),
                muted: Cell::new(false),
            }),
        );
        (self.init.publish)();
        let attended = self.init.clients.attended() > 0;
        let started = delegate_started_text(&StartedWorker { id: worker.id.clone(), agent, directory: worker.launch_target.directory.clone() });
        self.init.clients.when_attended(move || {
            worker.wake_automatically(&worker_task_prompt(&from, &task.prompt), &worker_task_display(&from.title, &task.prompt));
        });
        WorkerReply::done(if attended {
            started
        } else {
            format!("{started} Queued: the soguem app is closed; the worker starts its task when the app is opened again.")
        })
    }

    fn agent_for(&self, agent: Option<AgentKind>, model: Option<&str>, own: AgentKind) -> Result<AgentKind> {
        match (agent, model) {
            (Some(agent), _) => Ok(agent),
            (None, None) => Ok(own),
            (None, Some(model)) => Ok(self.init.engine.resolve_model(model, own).agent),
        }
    }

    pub fn relink(&self, worker: &Rc<LiveSession>, parent_session_id: &str) {
        let parent =
            self.init.engine.all_sessions().into_iter().find(|session| session.id != worker.id && session.session_id().as_deref() == Some(parent_session_id));
        let parent_id = parent.as_ref().map(|parent| parent.id.clone()).or_else(|| worker.worker_of()).unwrap_or_default();
        self.entries.borrow_mut().insert(
            worker.id.clone(),
            Rc::new(WorkerEntry {
                worker: worker.clone(),
                parent_id: RefCell::new(parent_id),
                parent_session_id: RefCell::new(Some(parent_session_id.to_owned())),
                awaiting: Cell::new(false),
                muted: Cell::new(false),
            }),
        );
        if let Some(parent) = parent {
            worker.worker_of.replace(Some(parent.id.clone()));
        }
    }

    pub fn succeed(&self, from: &Rc<LiveSession>, to: &Rc<LiveSession>) {
        for entry in self.all() {
            if !self.owns(from, &entry) {
                continue;
            }
            entry.parent_id.replace(to.id.clone());
            entry.parent_session_id.replace(to.session_id());
            entry.worker.worker_of.replace(Some(to.id.clone()));
        }
        let mut entries = self.entries.borrow_mut();
        let Some(own) = entries.shift_remove(&from.id) else { return };
        let succeeded = WorkerEntry {
            worker: to.clone(),
            parent_id: own.parent_id.clone(),
            parent_session_id: own.parent_session_id.clone(),
            awaiting: own.awaiting.clone(),
            muted: own.muted.clone(),
        };
        entries.insert(to.id.clone(), Rc::new(succeeded));
    }

    pub fn parent_session_of(&self, worker_id: &str) -> Option<String> {
        let entry = self.entry(worker_id)?;
        self.session(Some(&entry.parent_id())).and_then(|parent| parent.session_id()).or_else(|| entry.parent_session_id())
    }

    fn phase_changed(self: &Rc<Self>, session: &Rc<LiveSession>, head: &SessionHead, previous: LiveSessionPhase) {
        let Some(entry) = self.entry(&session.id) else { return };
        if matches!(head.phase, LiveSessionPhase::Exited { .. }) {
            if entry.awaiting.get() {
                let WorkerTurnResult { text, .. } = worker_turn_result(&session.model().items);
                let start_error = session.start_error().unwrap_or_default();
                let parts: Vec<_> = [text, start_error].into_iter().filter(|part| !trim(part).is_empty()).collect();
                self.deliver(&entry, session, WorkerOutcome::Ended, &parts.join("\n\n"), true);
            }
            return;
        }
        if head.phase != LiveSessionPhase::Ready || previous == LiveSessionPhase::Ready || !head.queued.is_empty() {
            return;
        }
        if entry.muted.replace(false) || !turn_is_ours(session) {
            return;
        }
        let WorkerTurnResult { outcome, text } = worker_turn_result(&session.model().items);
        self.deliver(&entry, session, outcome, &text, true);
    }

    fn deliver(self: &Rc<Self>, entry: &Rc<WorkerEntry>, worker: &Rc<LiveSession>, outcome: WorkerOutcome, text: &str, republish: bool) {
        entry.awaiting.set(false);
        let parent = self.parent_of(entry);
        if republish {
            (self.init.publish)();
        }
        if parent.is_none() {
            return;
        }
        let body = worker_result_body(text, &worker.id, outcome);
        let from = SessionSender { id: worker.id.clone(), title: worker.title() };
        let finished = FinishedWorker { id: from.id.clone(), title: from.title.clone(), agent: worker.agent() };
        let prompt = worker_result_prompt(&finished, outcome, &body);
        let display = worker_result_display(&from.title, outcome, &body);
        let (this, entry) = (self.clone(), entry.clone());
        let send = move || {
            if let Some(parent) = this.parent_of(&entry) {
                parent.receive_worker_result(&from, &prompt, &display);
            }
        };
        if self.init.clients.attended() == 0 { self.init.clients.when_attended(send) } else { send() }
    }

    async fn ask(self: Rc<Self>, self_id: Option<String>, question: ConsultQuestion, timeout_seconds: Option<i64>) -> WorkerReply {
        let Some(own) = self.session(self_id.as_deref()) else {
            return WorkerReply::refused("This session is not open in the app, so it cannot consult another agent.");
        };
        let agent = match self.agent_for(question.agent, question.model.as_deref(), own.agent()) {
            Ok(agent) => agent,
            Err(error) => return WorkerReply::refused(error_message(error)),
        };
        let label = agent_label(agent);
        let asked = self.init.engine.consult(ConsultInput {
            agent,
            model: question.model,
            prompt: question.prompt,
            system_prompt: CONSULT_SYSTEM_PROMPT.to_owned(),
            timeout_seconds: timeout_seconds.unwrap_or(CONSULT_TIMEOUT.default).clamp(CONSULT_TIMEOUT.min, CONSULT_TIMEOUT.max) as f64,
        });
        let result = match asked.await {
            Ok(result) => result,
            Err(error) => return WorkerReply::refused(format!("{label} did not answer: {}", error_message(error))),
        };
        let answer = trim(&result.text);
        if let Some(failure) = &result.failure {
            let said = if answer.is_empty() { String::new() } else { format!("\n\n{answer}") };
            return WorkerReply::refused(format!("{label} did not answer: {failure}{said}"));
        }
        if answer.is_empty() {
            return WorkerReply::refused(format!("{label} ended without a text answer."));
        }
        WorkerReply::done(format!("Answer from {label}:\n\n{answer}"))
    }
}

impl PeerWorkers for SessionWorkers {
    fn relation(&self, session_id: &str, viewer_id: Option<&str>) -> String {
        let Some(entry) = self.entry(session_id) else { return String::new() };
        if self.session(viewer_id).is_some_and(|viewer| self.owns(&viewer, &entry)) {
            return if entry.awaiting.get() { "your worker (result pending)" } else { "your worker" }.to_owned();
        }
        format!("worker of {}", entry.parent_id())
    }

    fn messaged(&self, from_id: Option<&str>, to_id: &str) {
        let (Some(entry), Some(from)) = (self.entry(to_id), self.session(from_id)) else { return };
        if !self.owns(&from, &entry) {
            return;
        }
        entry.muted.set(false);
        if !entry.awaiting.replace(true) {
            (self.init.publish)();
        }
    }
}

impl WorkerTools for Rc<SessionWorkers> {
    fn delegate(&self, self_id: Option<String>, task: DelegatedTask) -> LocalFuture<WorkerReply> {
        let started = rt::start(self.clone().start_worker(self_id, task));
        boxed(async move { started.wait().await })
    }

    fn stop(&self, self_id: Option<&str>, worker_id: &str) -> WorkerReply {
        let owned = self.session(self_id).zip(self.entry(worker_id)).filter(|(parent, entry)| self.owns(parent, entry));
        let Some((_, entry)) = owned else {
            return WorkerReply::refused(format!("No worker of yours with id {worker_id}. Call list_sessions — your workers are marked \"your worker\"."));
        };
        entry.awaiting.set(false);
        let worker = &entry.worker;
        let working = worker.is_running() && worker.controller.snapshot().status.is_turn_active;
        if working {
            entry.muted.set(true);
            worker.interrupt();
        }
        (self.init.publish)();
        WorkerReply::done(if working {
            "Stopped. The worker session stays open for the user."
        } else {
            "The worker was not running a turn. You no longer wait for its result."
        })
    }

    fn consult(&self, self_id: Option<String>, question: ConsultQuestion, timeout_seconds: Option<i64>) -> LocalFuture<WorkerReply> {
        boxed(self.clone().ask(self_id, question, timeout_seconds))
    }

    fn model_hint(&self) -> String {
        let engine = &self.init.engine;
        let lines: Vec<_> = engine
            .agents
            .all()
            .iter()
            .filter_map(|definition| {
                let kind = definition.kind();
                let models: Vec<_> = engine.models.models(kind).iter().take(MODEL_HINT_LIMIT).map(|choice| choice.value.clone()).collect();
                (!models.is_empty()).then(|| format!("{kind}: {}", models.join(", ")))
            })
            .collect();
        if lines.is_empty() { String::new() } else { format!("Known models — {}.", lines.join("; ")) }
    }

    fn retain(&self, ids: &IndexSet<String>) {
        let gone: Vec<_> = self.entries.borrow().iter().filter(|(id, _)| !ids.contains(*id)).map(|(id, entry)| (id.clone(), entry.clone())).collect();
        for (id, entry) in gone {
            self.entries.borrow_mut().shift_remove(&id);
            if !entry.awaiting.get() {
                continue;
            }
            let WorkerTurnResult { text, .. } = worker_turn_result(&entry.worker.controller.snapshot().items);
            let closed = "(The worker session was closed before it finished.)".to_owned();
            let parts: Vec<_> = [closed, text].into_iter().filter(|part| !part.is_empty()).collect();
            self.deliver(&entry, &entry.worker, WorkerOutcome::Ended, &parts.join("\n\n"), false);
        }
    }
}

fn turn_is_ours(session: &LiveSession) -> bool {
    let model = session.model();
    let last = model.items.iter().rfind(|item| item.parent_tool_use_id.is_none() && item.is_user());
    last.is_some_and(|last| session.controller.is_app_turn(&last.id))
}

fn inherited_mode(parent: &LiveSession) -> String {
    let model = parent.model();
    let Some(mode) = &model.status.permission_mode else { return SESSION_MODE.default.to_owned() };
    let canonical = canonical_mode_id(mode);
    if canonical == SESSION_MODE.plan { SESSION_MODE.default } else { canonical }.to_owned()
}
