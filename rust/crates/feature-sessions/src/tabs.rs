use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use agent_drivers::{SessionClose, SessionOpen, SessionPreferences};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, Timer, boxed, set_timeout};
use jskit::text::trim;
use jskit::{Error, Result, bail, time};
use server_data::sys;
use server_engine::{ClaudeSessionSoguem, TerminalLaunchTargets};
use server_session::{
    AutomaticPrompt, Branch, BranchCarry, CarriedConversation, CarrySpan, CreateSession, InterruptedTurn, LiveSession, LiveSessionRequest, SessionEngine,
    SessionLaunch,
};
use shared_base::{error_message, t, tc};
use shared_protocol::{ComposerInjection, IntegrationSettings, SessionCloseReply, SessionsArchiveArgs, SessionsSpawnTaskArgs};
use shared_session::{
    AgentKind, ConversationContent, EarlierSession, LEGACY_AGENT_KIND, ModelRef, Notice, NoticeKind, TerminalLaunchTarget, TerminalLaunchTargetKind,
    agent_label, conversation_handoff, has_own_user_turn, is_handoff, switch_notice,
};

use crate::tab_worktrees::confirmation;
use crate::{ArchivedTab, OpenWorkerInput, SessionWorkers, SpawnedTaskStatus, SpawnedTasks, TabRecords, TabWorktrees, WorktreeUser};

#[derive(Default)]
pub struct OpenTabInput {
    pub agent: Option<AgentKind>,
    pub resume_session_id: Option<String>,
    pub fork: Option<SessionOpen>,
    pub initial_prompt: Option<String>,
    pub automatic: Option<String>,
    pub permission_mode: Option<String>,
    pub model: Option<String>,
    pub background: bool,
    pub worker_of: Option<String>,
    pub earlier: Option<Vec<EarlierSession>>,
    pub carried: Option<CarriedConversation>,
}

pub struct SessionTabsInit {
    pub settings: Rc<dyn Fn() -> Rc<IntegrationSettings>>,
    pub engine: Rc<SessionEngine>,
    pub records: Rc<TabRecords>,
    pub worktrees: Rc<TabWorktrees>,
    pub spawned: Rc<SpawnedTasks>,
    pub workers: Rc<SessionWorkers>,
    pub publish: Rc<dyn Fn()>,
    pub prewarm: Option<u64>,
}

#[derive(Clone, Default)]
pub struct Places {
    pub targets: Vec<TerminalLaunchTarget>,
    pub title: String,
}

#[derive(Clone, Copy, Default)]
pub struct CloseTab {
    pub discard_worktree: bool,
    pub succeeded: bool,
}

#[derive(Clone)]
struct StandingRow {
    session_id: String,
    agent: AgentKind,
}

struct SpareTab {
    session: Rc<LiveSession>,
    directory: String,
    agent: AgentKind,
    signature: String,
    preferences: SessionPreferences,
    expiry: Timer,
}

struct SwitchedFrom {
    agent: AgentKind,
    model: Option<String>,
    mode: Option<String>,
    picked: String,
    title: String,
    unsent: Vec<String>,
    earlier: Vec<EarlierSession>,
    resume_session_id: Option<String>,
    carried: Option<CarriedConversation>,
    typed: Option<ComposerInjection>,
}

struct ForkOptions {
    before_item_id: Option<String>,
    replace: bool,
}

const SPARE_IDLE_MS: u64 = 15 * 60_000;
const DISCARD: SessionClose = SessionClose { discard: true };

pub struct SessionTabs {
    init: SessionTabsInit,
    tab: RefCell<Vec<Rc<LiveSession>>>,
    focused: RefCell<Option<String>>,
    places: RefCell<Places>,
    resuming: RefCell<IndexSet<String>>,
    standing: RefCell<IndexMap<String, StandingRow>>,
    spare: RefCell<Option<SpareTab>>,
    spare_timer: Cell<Option<Timer>>,
}

fn notice(kind: NoticeKind, text: String) -> Notice {
    Notice { kind, text }
}

fn home_target(home: &str) -> TerminalLaunchTarget {
    TerminalLaunchTarget { kind: TerminalLaunchTargetKind::Home, label: t!("Home"), directory: home.to_owned(), worktree_of: None }
}

fn discard(session: &Rc<LiveSession>) {
    let closing = session.close(DISCARD);
    rt::spawn(async move {
        let _ = closing.await;
    });
}

impl SessionTabs {
    pub fn new(init: SessionTabsInit) -> Rc<Self> {
        Rc::new(SessionTabs {
            init,
            tab: RefCell::default(),
            focused: RefCell::default(),
            places: RefCell::default(),
            resuming: RefCell::default(),
            standing: RefCell::default(),
            spare: RefCell::default(),
            spare_timer: Cell::new(None),
        })
    }

    fn engine(&self) -> &Rc<SessionEngine> {
        &self.init.engine
    }

    fn records(&self) -> &Rc<TabRecords> {
        &self.init.records
    }

    fn worktrees(&self) -> &Rc<TabWorktrees> {
        &self.init.worktrees
    }

    pub fn sessions(&self) -> Vec<Rc<LiveSession>> {
        self.tab.borrow().clone()
    }

    fn find(&self, matches: impl Fn(&Rc<LiveSession>) -> bool) -> Option<Rc<LiveSession>> {
        self.sessions().into_iter().find(matches)
    }

    fn holds(&self, session: &Rc<LiveSession>) -> bool {
        self.tab.borrow().iter().any(|candidate| Rc::ptr_eq(candidate, session))
    }

    pub fn focused(&self) -> Option<String> {
        self.focused.borrow().clone()
    }

    fn focus(&self, session: &LiveSession) {
        self.focused.replace(Some(session.id.clone()));
    }

    fn standing(&self, id: &str) -> Option<StandingRow> {
        self.standing.borrow().get(id).cloned()
    }

    fn take_standing(&self, id: &str) -> Option<StandingRow> {
        self.standing.borrow_mut().shift_remove(id)
    }

    fn keep_standing(&self, session: &LiveSession, row: Option<StandingRow>) {
        if let Some(row) = row {
            self.standing.borrow_mut().insert(session.id.clone(), row);
        }
    }

    pub fn standing_record(&self, id: &str) -> Option<String> {
        self.standing(id).map(|row| row.session_id)
    }

    pub fn places(&self) -> Places {
        self.places.borrow().clone()
    }

    pub fn refresh_places(&self) {
        let home = &self.engine().home;
        let root = TerminalLaunchTargets::workspace_root(&(self.init.settings)().soguem_repo_path, home);
        self.places.replace(Places { targets: TerminalLaunchTargets::workspace_targets(&root), title: ClaudeSessionSoguem::directory_label(&root, home) });
    }

    fn launch_target(&self, path: &str) -> Option<TerminalLaunchTarget> {
        if !sys::is_absolute(path) {
            return None;
        }
        let directory = sys::resolve(&[path]);
        if !sys::is_directory(&directory) {
            return None;
        }
        self.refresh_places();
        let mut known = self.places().targets;
        known.push(home_target(&self.engine().home));
        let picked = known.into_iter().find(|candidate| candidate.directory == directory);
        Some(picked.unwrap_or_else(|| self.worktrees().all.target_at(&directory)))
    }

    fn picked_target(&self, directory: &str) -> Result<TerminalLaunchTarget> {
        match self.launch_target(directory) {
            Some(picked) => Ok(picked),
            None => bail!("{}", t!("Couldn't find the folder to start in.")),
        }
    }

    pub async fn open_in(self: &Rc<Self>, directory: &str, worktree: bool) -> Result<Rc<LiveSession>> {
        let picked = self.picked_target(directory)?;
        if worktree { self.open_in_worktree(&picked.directory, OpenTabInput::default()).await } else { self.open(&picked, OpenTabInput::default()).await }
    }

    pub async fn continue_in(self: &Rc<Self>, directory: &str) -> Result<Rc<LiveSession>> {
        let picked = self.picked_target(directory)?;
        let running = self.engine().all_sessions().into_iter().filter(|session| session.is_running());
        let excluding: HashSet<String> = running.filter_map(|session| session.session_id()).collect();
        let Some(latest) = self.engine().latest_session_in(&picked.directory, &excluding)? else {
            bail!("{}", t!("There's no conversation to continue in this folder."));
        };
        self.resume_past(&latest.session_id, &picked.directory, Some(&latest.title), None, Some(latest.agent)).await
    }

    async fn open_in_worktree(self: &Rc<Self>, directory: &str, input: OpenTabInput) -> Result<Rc<LiveSession>> {
        let all = &self.worktrees().all;
        let created = all.create(directory).await?;
        match self.open(&all.target_at(&created.cwd), input).await {
            Ok(session) => Ok(session),
            Err(error) => {
                let _ = all.remove(&created.worktree).await;
                Err(error)
            }
        }
    }

    pub async fn open(self: &Rc<Self>, target: &TerminalLaunchTarget, input: OpenTabInput) -> Result<Rc<LiveSession>> {
        let engine = self.engine().clone();
        let resolved = if sys::exists(&target.directory) { target.clone() } else { home_target(&engine.home) };
        let preferred = match input.agent {
            Some(agent) => agent,
            None => engine.default_agent().await?,
        };
        let model = input.model.as_deref().map(|model| engine.resolve_model(model, preferred));
        let agent = input.agent.or(model.as_ref().map(|model| model.agent)).unwrap_or(preferred);
        let resumed = input.resume_session_id.as_deref();
        let parent_ref = input.worker_of.clone().or_else(|| self.records().parent_of(resumed?));
        let parent =
            parent_ref.as_ref().and_then(|reference| self.find(|candidate| candidate.id == *reference || candidate.session_id().as_ref() == Some(reference)));
        let worker_of = parent.as_ref().map(|parent| parent.id.clone()).or_else(|| parent_ref.clone());
        let earlier = input.earlier.or_else(|| self.records().earlier_of(resumed?)).filter(|earlier| !earlier.is_empty());
        let plain = input.resume_session_id.is_none()
            && input.fork.is_none()
            && input.model.is_none()
            && input.permission_mode.is_none()
            && worker_of.is_none()
            && !input.background
            && input.carried.is_none()
            && earlier.is_none();
        let claimed = if plain { self.claim_spare(&resolved, agent)? } else { None };
        if let Some(claimed) = claimed {
            self.tab.borrow_mut().push(claimed.clone());
            self.focus(&claimed);
            engine.adopt(&claimed);
            if let Some(prompt) = input.initial_prompt.filter(|prompt| !trim(prompt).is_empty()) {
                match &input.automatic {
                    None => claimed.send(&prompt, Vec::new()),
                    Some(display) => {
                        claimed.wake_automatically(&prompt, display);
                    }
                }
            }
            (self.init.publish)();
            self.park_spare(&resolved, agent);
            return Ok(claimed);
        }
        let fresh = input.resume_session_id.is_none() && input.fork.is_none() && !input.background;
        let resume = input.resume_session_id.clone().map(|session_id| SessionOpen::Resume { session_id, replay: true });
        let session = engine
            .create_session(CreateSession {
                target: resolved.clone(),
                launch: SessionLaunch {
                    agent,
                    open: input.fork.or(resume),
                    mode: input.permission_mode,
                    model: model.map(|model| model.model),
                    worker_of,
                    earlier: earlier.unwrap_or_default(),
                    carried: input.carried,
                },
                spare: false,
            })
            .await?;
        self.tab.borrow_mut().push(session.clone());
        if !input.background {
            self.focus(&session);
        }
        if let (Some(_), Some(reference)) = (&input.resume_session_id, parent_ref) {
            let parent_session_id = parent.and_then(|parent| parent.session_id()).unwrap_or(reference);
            self.init.workers.relink(&session, &parent_session_id);
        }
        session.start(input.initial_prompt.as_deref(), input.automatic.as_deref(), None);
        (self.init.publish)();
        if fresh {
            self.park_spare(&resolved, agent);
        }
        Ok(session)
    }

    pub async fn open_worker(self: &Rc<Self>, input: OpenWorkerInput) -> Result<Rc<LiveSession>> {
        let target = &input.parent.launch_target;
        let options = OpenTabInput {
            agent: Some(input.agent),
            permission_mode: Some(input.permission_mode),
            background: true,
            worker_of: Some(input.parent.id.clone()),
            model: input.model,
            ..OpenTabInput::default()
        };
        let session = if input.worktree {
            self.open_in_worktree(target.worktree_of.as_deref().unwrap_or(&target.directory), options).await?
        } else {
            self.worktrees().while_opening(&target.directory, self.open(target, options)).await?
        };
        session.rename(Some(&input.title));
        Ok(session)
    }

    fn claim_spare(&self, target: &TerminalLaunchTarget, agent: AgentKind) -> Result<Option<Rc<LiveSession>>> {
        let engine = self.engine();
        let matches = |spare: &SpareTab| spare.directory == target.directory && spare.agent == agent;
        let spare = {
            let mut held = self.spare.borrow_mut();
            if !held.as_ref().is_some_and(matches) {
                return Ok(None);
            }
            held.take()
        };
        let Some(spare) = spare else { return Ok(None) };
        spare.expiry.clear();
        let usable = (self.init.settings)().session_prewarm && spare.session.is_running();
        if !usable || spare.signature != engine.spare_signature(target, agent) {
            discard(&spare.session);
            return Ok(None);
        }
        let preferences = engine.spare_preferences(target, agent)?;
        if preferences != spare.preferences {
            let snapshot = spare.session.controller.snapshot();
            if snapshot.status.session_id.is_none() || snapshot.status.is_starting == Some(true) {
                discard(&spare.session);
                return Ok(None);
            }
            engine.align_spare(&spare.session, &preferences);
        }
        Ok(Some(spare.session))
    }

    fn clear_spare_timer(&self) {
        if let Some(timer) = self.spare_timer.take() {
            timer.clear();
        }
    }

    fn park_spare(self: &Rc<Self>, target: &TerminalLaunchTarget, agent: AgentKind) {
        let Some(delay) = self.init.prewarm.filter(|_| target.worktree_of.is_none()) else { return };
        self.clear_spare_timer();
        let (weak, target) = (Rc::downgrade(self), target.clone());
        self.spare_timer.set(Some(set_timeout(delay, move || {
            rt::spawn(async move {
                if let Some(tabs) = weak.upgrade() {
                    tabs.warm_spare(&target, agent).await;
                }
            });
        })));
    }

    async fn warm_spare(self: &Rc<Self>, target: &TerminalLaunchTarget, agent: AgentKind) {
        if !(self.init.settings)().session_prewarm || !sys::exists(&target.directory) {
            self.drop_spare();
            return;
        }
        let engine = self.engine();
        let signature = engine.spare_signature(target, agent);
        let preferences = match engine.spare_preferences(target, agent) {
            Ok(preferences) => preferences,
            Err(error) => {
                jskit::console_error!("[sessions] 예비 세션 준비 실패: {error}");
                return;
            }
        };
        let current = self
            .spare
            .borrow()
            .as_ref()
            .is_some_and(|spare| spare.directory == target.directory && spare.agent == agent && spare.signature == signature && spare.session.is_running());
        if current {
            return;
        }
        self.drop_spare();
        let launch = SessionLaunch { agent, open: None, mode: None, model: None, worker_of: None, earlier: Vec::new(), carried: None };
        let Ok(session) = engine.create_session(CreateSession { target: target.clone(), launch, spare: true }).await else { return };
        session.start(None, None, None);
        let (weak, own) = (Rc::downgrade(self), session.id.clone());
        let expiry = set_timeout(SPARE_IDLE_MS, move || {
            let Some(tabs) = weak.upgrade() else { return };
            let current = tabs.spare.borrow().as_ref().is_some_and(|spare| spare.session.id == own);
            if current {
                tabs.drop_spare();
            }
        });
        self.spare.replace(Some(SpareTab { session, directory: target.directory.clone(), agent, signature, preferences, expiry }));
    }

    pub fn drop_spare(&self) {
        if let Some(spare) = self.take_spare() {
            discard(&spare.session);
        }
    }

    pub fn hand_over_spare(&self) -> Vec<Rc<LiveSession>> {
        self.take_spare().map(|spare| spare.session).into_iter().collect()
    }

    fn take_spare(&self) -> Option<SpareTab> {
        self.clear_spare_timer();
        let spare = self.spare.take()?;
        spare.expiry.clear();
        Some(spare)
    }

    pub async fn open_spawned(self: &Rc<Self>, input: SessionsSpawnTaskArgs) -> Result<Rc<LiveSession>> {
        let spawned = &self.init.spawned;
        let record = spawned.get(&input.task_id);
        if record.as_ref().is_some_and(|record| record.status == SpawnedTaskStatus::Dismissed) {
            bail!("{}", t!("The session withdrew this task."));
        }
        if !spawned.claim(&input.task_id) {
            bail!("{}", t!("This task has already started."));
        }
        let task_id = input.task_id;
        let (title, prompt, place) = match record {
            Some(record) => (record.title, record.prompt, record.worktree_of.or(record.cwd)),
            None => (input.title, input.prompt, None),
        };
        let directory = place.or(input.cwd).unwrap_or_else(|| self.engine().home.clone());
        let all = &self.worktrees().all;
        let picked = self.launch_target(&directory).unwrap_or_else(|| all.target_at(&directory));
        let target = match all.create(&picked.directory).await {
            Ok(created) => all.target_at(&created.cwd),
            Err(_) => picked,
        };
        match self.open(&target, OpenTabInput { initial_prompt: Some(prompt), ..OpenTabInput::default() }).await {
            Ok(session) => {
                session.rename(Some(&title));
                Ok(session)
            }
            Err(error) => {
                spawned.release(&task_id);
                Err(error)
            }
        }
    }

    pub async fn resume_past(
        self: &Rc<Self>,
        session_id: &str,
        cwd: &str,
        title: Option<&str>,
        automatic: Option<AutomaticPrompt>,
        agent: Option<AgentKind>,
    ) -> Result<Rc<LiveSession>> {
        if let Some(existing) = self.find(|candidate| candidate.session_id().as_deref() == Some(session_id) && candidate.is_running()) {
            self.focus(&existing);
            (self.init.publish)();
            return Ok(existing);
        }
        let known = self.records().dormant_of(session_id).and_then(|record| record.agent);
        self.records().reopened(session_id);
        let (initial_prompt, display) = automatic.map(|automatic| (automatic.prompt, automatic.display)).unzip();
        let input = OpenTabInput {
            resume_session_id: Some(session_id.to_owned()),
            agent: Some(agent.or(known).unwrap_or(LEGACY_AGENT_KIND)),
            initial_prompt,
            automatic: display,
            ..OpenTabInput::default()
        };
        let resumed = self
            .worktrees()
            .while_opening(cwd, async {
                let target = self.worktrees().all.target_at(cwd);
                self.open(&target, input).await
            })
            .await?;
        if let Some(title) = title.filter(|title| !title.is_empty()) {
            resumed.set_custom_title(Some(title.to_owned()));
        }
        Ok(resumed)
    }

    pub fn handle_request(self: &Rc<Self>, request: LiveSessionRequest, session: &Rc<LiveSession>) -> Result<()> {
        let (this, session) = (self.clone(), session.clone());
        match request {
            LiveSessionRequest::NewSession => {
                rt::spawn(async move { this.clear(&session).await });
            }
            LiveSessionRequest::Resume { entry } => {
                let existing = self.find(|candidate| candidate.model().status.session_id.as_ref() == Some(&entry.session_id) && candidate.is_running());
                if let Some(existing) = existing {
                    self.focus(&existing);
                    (self.init.publish)();
                    return Ok(());
                }
                if !self.resuming.borrow_mut().insert(entry.session_id.clone()) {
                    return Ok(());
                }
                rt::spawn(async move {
                    let target = &session.launch_target;
                    let input = OpenTabInput { resume_session_id: Some(entry.session_id.clone()), agent: Some(entry.agent), ..OpenTabInput::default() };
                    let resumed = rt::caught(this.worktrees().while_opening(&target.directory, this.open(target, input))).await.flatten();
                    this.resuming.borrow_mut().shift_remove(&entry.session_id);
                    if let Ok(resumed) = resumed {
                        resumed.set_custom_title(Some(entry.title).filter(|title| !title.is_empty()).or_else(|| session.custom_title()));
                    }
                });
            }
            LiveSessionRequest::Archive => self.archive(Some(&session.id), None, false)?,
            LiveSessionRequest::SwitchAgent { reference, carry } => {
                rt::spawn(async move { this.switch_agent(&session, reference, carry).await });
            }
            LiveSessionRequest::Fork { before_item_id } => {
                rt::spawn(async move { this.fork(&session, ForkOptions { before_item_id, replace: false }).await });
            }
            LiveSessionRequest::Rewind { item_id } => {
                rt::spawn(async move { this.fork(&session, ForkOptions { before_item_id: Some(item_id), replace: true }).await });
            }
            LiveSessionRequest::ChangeCwd { directory } => {
                rt::spawn(async move { this.change_cwd(&session, &directory).await });
            }
            LiveSessionRequest::Reload => {
                rt::spawn(async move { this.reload_session(&session).await });
            }
            LiveSessionRequest::Close => {
                if self.worktrees().all.owning(&session.launch_target.directory).is_none() {
                    self.close(&session.id, CloseTab::default())?;
                } else {
                    rt::spawn(async move {
                        let _ = this.close_by_request(&session).await;
                    });
                }
            }
            LiveSessionRequest::Renamed { .. } => {}
        }
        Ok(())
    }

    async fn clear(self: &Rc<Self>, session: &Rc<LiveSession>) {
        if !session.has_conversation() {
            return;
        }
        let target = &session.launch_target;
        let clearing = async {
            let model = session.model().status.model.clone();
            let opened = self.open(target, OpenTabInput { agent: Some(session.agent()), model, ..OpenTabInput::default() }).await?;
            opened.add_notice(notice(NoticeKind::Info, t!("Cleared the conversation. Reopen the earlier one with /resume.")));
            self.close(&session.id, CloseTab::default())
        };
        if let Err(error) = self.worktrees().while_opening(&target.directory, clearing).await {
            session.add_notice(notice(NoticeKind::Error, t!("Couldn't clear the conversation · {error}", error = error_message(error))));
        }
    }

    async fn switch_agent(self: &Rc<Self>, session: &Rc<LiveSession>, reference: ModelRef, carry: Option<ComposerInjection>) {
        let typed = carry.filter(|carry| {
            !carry.draft.is_empty()
                || carry.files.as_ref().is_some_and(|files| !files.is_empty())
                || carry.snippets.as_ref().is_some_and(|snippets| !snippets.is_empty())
        });
        if let Err(error) = self.switched(session, reference, typed).await {
            session.add_notice(notice(NoticeKind::Error, t!("Couldn't start a session with that model · {error}", error = error_message(error))));
        }
    }

    async fn switched(self: &Rc<Self>, session: &Rc<LiveSession>, reference: ModelRef, typed: Option<ComposerInjection>) -> Result<()> {
        let now = session.controller.snapshot();
        if now.status.is_turn_active {
            let text = t!("You can switch to this model once the reply finishes. Stop it with esc, then choose again.");
            session.add_notice(notice(NoticeKind::Info, text));
            return Ok(());
        }
        let target = &session.launch_target;
        let directory = target.directory.as_str();
        if !now.items.iter().any(|item| item.is_user()) {
            let blank = async {
                let input = OpenTabInput { agent: Some(reference.agent), model: Some(reference.model.clone()), ..OpenTabInput::default() };
                let opened = self.open(target, input).await?;
                if let Some(title) = session.custom_title() {
                    opened.set_custom_title(Some(title));
                }
                if let Some(typed) = typed {
                    opened.inject_composer(typed);
                }
                self.close(&session.id, CloseTab::default())
            };
            return self.worktrees().while_opening(directory, blank).await;
        }
        let session_id = session.session_id();
        let own_session_id = session_id.clone().filter(|_| session.has_own_conversation());
        let own = session.has_own_conversation();
        let mut earlier = session.earlier.to_vec();
        earlier.extend(own_session_id.clone().map(|session_id| EarlierSession { session_id, agent: session.agent(), cwd: directory.to_owned() }));
        let conversation = session.conversation();
        let handoff = if own { conversation_handoff(&conversation.items, None) } else { None };
        let mode = now.status.permission_mode.clone();
        let title = session.custom_title().unwrap_or_else(|| session.title());
        let row = self.standing(&session.id).or_else(|| {
            let session_id = session_id.filter(|session_id| self.records().is_saved(session_id))?;
            Some(StandingRow { session_id, agent: session.agent() })
        });
        let choices = self.engine().models.models(reference.agent);
        let picked = choices.iter().find(|choice| choice.value == reference.model).map(|choice| choice.name.clone());
        let picked = picked.unwrap_or_else(|| agent_label(reference.agent));
        let switching = async {
            let input = OpenTabInput {
                agent: Some(reference.agent),
                model: Some(reference.model.clone()),
                carried: Some(conversation.clone()),
                earlier: Some(earlier).filter(|earlier| !earlier.is_empty()),
                permission_mode: mode.clone(),
                worker_of: session.worker_of(),
                ..OpenTabInput::default()
            };
            let opened = self.open(target, input).await?;
            let unsent = session.take_context();
            if let Some(handoff) = &handoff {
                opened.append_context(&handoff.prompt);
            }
            for line in unsent.iter().filter(|line| handoff.is_none() || !is_handoff(line)) {
                opened.append_context(line);
            }
            opened.add_notice(notice(NoticeKind::Info, switch_notice(&picked, handoff.as_ref())));
            opened.set_custom_title(Some(title.clone()));
            if let Some(typed) = &typed {
                opened.inject_composer(typed.clone());
            }
            self.engine().inherit(session, &opened);
            self.init.workers.succeed(session, &opened);
            self.take_standing(&session.id);
            self.keep_standing(&opened, row);
            self.close(&session.id, CloseTab { succeeded: true, ..CloseTab::default() })?;
            let back = SwitchedFrom {
                agent: session.agent(),
                model: now.status.model.clone(),
                mode,
                picked,
                title,
                unsent,
                earlier: session.earlier.to_vec(),
                carried: own_session_id.is_none().then_some(conversation),
                resume_session_id: own_session_id,
                typed,
            };
            let this = self.clone();
            rt::spawn(async move {
                opened.controller.exited.wait().await;
                if opened.controller.snapshot().status.session_id.is_none() && this.holds(&opened) {
                    this.revert_switch(&opened, back).await;
                }
            });
            Ok(())
        };
        self.worktrees().while_opening(directory, switching).await
    }

    async fn revert_switch(self: &Rc<Self>, failed: &Rc<LiveSession>, back: SwitchedFrom) {
        let reason = failed.start_error().or_else(|| {
            failed.controller.snapshot().items.iter().rev().find_map(|item| match &item.content {
                ConversationContent::Notice { notice } if notice.kind == NoticeKind::Error && !item.is_carried() => Some(notice.text.clone()),
                _ => None,
            })
        });
        let target = &failed.launch_target;
        let reverting = async {
            let resumes = back.resume_session_id.is_some();
            let input = OpenTabInput {
                agent: Some(back.agent),
                model: back.model,
                permission_mode: back.mode,
                worker_of: failed.worker_of(),
                resume_session_id: back.resume_session_id,
                carried: back.carried,
                earlier: Some(back.earlier).filter(|earlier| !earlier.is_empty()),
                ..OpenTabInput::default()
            };
            let restored = self.open(target, input).await?;
            for line in &back.unsent {
                restored.append_context(line);
            }
            let text = match reason {
                None => t!("Couldn't start a session with {picked}, so you're back in the previous session.", picked = back.picked),
                Some(reason) => {
                    t!("Couldn't start a session with {picked}, so you're back in the previous session · {reason}", picked = back.picked, reason = reason)
                }
            };
            restored.add_notice(notice(NoticeKind::Error, text));
            restored.set_custom_title(Some(back.title));
            if let Some(typed) = back.typed {
                restored.inject_composer(typed);
            }
            self.engine().inherit(failed, &restored);
            self.init.workers.succeed(failed, &restored);
            let row = self.take_standing(&failed.id);
            self.keep_standing(&restored, row.filter(|_| !resumes));
            self.close(&failed.id, CloseTab { succeeded: true, ..CloseTab::default() })
        };
        let _: Result<()> = self.worktrees().while_opening(&target.directory, reverting).await;
    }

    async fn fork(self: &Rc<Self>, session: &Rc<LiveSession>, options: ForkOptions) {
        let replace = options.replace;
        if let Err(error) = self.forked(session, options).await {
            let error = error_message(error);
            let text = if replace {
                t!("Couldn't rewind the conversation · {error}", error = error)
            } else {
                t!("Couldn't fork the conversation · {error}", error = error)
            };
            session.add_notice(notice(NoticeKind::Error, text));
        }
    }

    async fn forked(self: &Rc<Self>, session: &Rc<LiveSession>, options: ForkOptions) -> Result<()> {
        let snapshot = session.controller.snapshot();
        let before_item_id = options.before_item_id.as_deref();
        session.controller.branch_plan(before_item_id)?;
        let rewound = before_item_id.and_then(|id| snapshot.items.iter().find(|item| item.id == id));
        if options.replace && snapshot.status.is_turn_active {
            session.interrupt();
        }
        let target = &session.launch_target;
        let branching = async {
            let branch = session.controller.branch(before_item_id).await?;
            let (fork, handoff, carry) = match branch {
                Branch::Empty => (None, None, None),
                Branch::Native { open, carried } => (Some(open), None, Some(carried)),
                Branch::Handoff { handoff, carried } => (None, Some(handoff), Some(carried)),
            };
            let earlier = carry.as_ref().map(|carry| self.earlier_of_branch(session, carry)).unwrap_or_default();
            let carried = carry.filter(|carry| !carry.items.is_empty()).map(|carry| CarriedConversation { items: carry.items, ..session.conversation() });
            let input = OpenTabInput {
                agent: Some(session.agent()),
                fork,
                carried,
                earlier: Some(earlier).filter(|earlier| !earlier.is_empty()),
                ..OpenTabInput::default()
            };
            let opened = self.open(target, input).await?;
            if let Some(handoff) = handoff {
                opened.adopt_handoff(&handoff);
            }
            if !options.replace {
                opened.set_custom_title(Some(t!("{title} (fork)", title = session.title())));
                return Ok(());
            }
            opened.set_custom_title(Some(session.custom_title().unwrap_or_else(|| session.title())));
            if let Some(rewound) = rewound
                && let ConversationContent::User { text } = &rewound.content
            {
                opened.inject_composer(ComposerInjection {
                    draft: text.clone(),
                    files: rewound.files.clone(),
                    snippets: rewound.snippets.clone(),
                    ..ComposerInjection::default()
                });
            }
            self.close(&session.id, CloseTab::default())
        };
        self.worktrees().while_opening(&target.directory, branching).await
    }

    fn earlier_of_branch(&self, session: &Rc<LiveSession>, carried: &BranchCarry) -> Vec<EarlierSession> {
        let mut earlier = session.earlier.to_vec();
        match (carried.span, session.session_id()) {
            (CarrySpan::Part, _) => Vec::new(),
            (CarrySpan::All, Some(session_id)) => {
                earlier.push(EarlierSession { session_id, agent: session.agent(), cwd: session.launch_target.directory.clone() });
                earlier
            }
            _ => earlier,
        }
    }

    async fn change_cwd(self: &Rc<Self>, session: &Rc<LiveSession>, directory: &str) {
        let target = self.launch_target(directory).unwrap_or_else(|| self.worktrees().all.target_at(directory));
        let replaces = !session.has_conversation();
        let moving = async {
            let model = session.model().status.model.clone();
            let opened = self.open(&target, OpenTabInput { agent: Some(session.agent()), model, ..OpenTabInput::default() }).await?;
            if !replaces {
                if let Some(handoff) = conversation_handoff(&session.model().items, None) {
                    opened.adopt_handoff(&handoff);
                }
                opened.set_custom_title(Some(session.title()));
                return Ok(());
            }
            if let Some(title) = session.custom_title() {
                opened.set_custom_title(Some(title));
            }
            self.close(&session.id, CloseTab::default())
        };
        let moved: Result<()> = moving.await;
        if let Err(error) = moved {
            session.add_notice(notice(NoticeKind::Error, t!("Couldn't change the folder · {error}", error = error_message(error))));
        }
    }

    async fn reload_session(self: &Rc<Self>, session: &Rc<LiveSession>) {
        let own = session.has_own_conversation();
        let resume_session_id = session.session_id().filter(|_| own);
        let carried = (!own).then(|| session.conversation()).filter(|carried| carried.items.iter().any(|item| item.is_carried()));
        let awaiting = carried.is_some();
        let target = &session.launch_target;
        let reloading = async {
            let title = session.custom_title();
            let worker_of = self.init.workers.parent_session_of(&session.id).or_else(|| session.worker_of());
            let context = if awaiting { session.take_context() } else { Vec::new() };
            let row = self.take_standing(&session.id).filter(|_| awaiting);
            self.close(&session.id, CloseTab { succeeded: awaiting, ..CloseTab::default() })?;
            let input = OpenTabInput {
                agent: Some(session.agent()),
                worker_of,
                resume_session_id,
                earlier: Some(session.earlier.to_vec()).filter(|earlier| !earlier.is_empty()),
                carried,
                ..OpenTabInput::default()
            };
            let reopened = self.open(target, input).await?;
            for line in &context {
                reopened.append_context(line);
            }
            self.keep_standing(&reopened, row);
            if let Some(title) = title {
                reopened.set_custom_title(Some(title));
            }
            reopened.add_notice(notice(NoticeKind::Info, t!("Reloaded plugins and settings.")));
            Ok(())
        };
        let reloaded: Result<()> = self.worktrees().while_opening(&target.directory, reloading).await;
        if let Err(error) = reloaded {
            session.add_notice(notice(NoticeKind::Error, tc!("sessions", "Couldn't reload · {error}", error = error_message(error))));
        }
    }

    async fn close_by_request(&self, session: &Rc<LiveSession>) -> Result<()> {
        let Some(unsaved) = self.unsaved_of(session).await else { return self.close(&session.id, CloseTab::default()) };
        session.add_notice(notice(
            NoticeKind::Info,
            t!("{unsaved} Ended the session but kept the tab. Closing the tab asks whether to delete the worktree.", unsaved = unsaved),
        ));
        session.close(SessionClose::default()).await;
        Ok(())
    }

    async fn unsaved_of(&self, session: &Rc<LiveSession>) -> Option<String> {
        self.worktrees().unsaved_if_last(&session.launch_target.directory, &WorktreeUser::tab(session)).await
    }

    pub async fn close_confirmation(&self, session: &Rc<LiveSession>) -> Option<String> {
        let unsaved = self.unsaved_of(session).await?;
        Some(t!("{unsaved} Closing deletes them along with the worktree.", unsaved = unsaved))
    }

    fn release_after(&self, session: &Rc<LiveSession>, options: SessionClose, discard_worktree: bool) {
        let closing = session.close(options);
        let (worktrees, directory) = (self.worktrees().clone(), session.launch_target.directory.clone());
        rt::spawn(async move {
            let _ = rt::caught(closing).await;
            worktrees.release(&directory, discard_worktree).await;
        });
    }

    fn take_tab(&self, id: &str) -> Option<Rc<LiveSession>> {
        let mut tab = self.tab.borrow_mut();
        let index = tab.iter().position(|session| session.id == id)?;
        Some(tab.remove(index))
    }

    pub fn lose(&self, id: &str) {
        drop(self.take_tab(id));
    }

    pub fn close(&self, id: &str, options: CloseTab) -> Result<()> {
        let Some(session) = self.take_tab(id) else { return Ok(()) };
        if !options.succeeded {
            self.records().forget(session.model().status.session_id.as_deref())?;
            self.records().forget(self.standing_record(id).as_deref())?;
        }
        self.take_standing(id);
        self.release_after(&session, DISCARD, options.discard_worktree);
        (self.init.publish)();
        Ok(())
    }

    pub async fn dismiss_dormant(&self, session_id: &str, discard_worktree: bool) -> Result<SessionCloseReply> {
        let cwd = self.records().dormant_of(session_id).and_then(|record| record.cwd);
        if let Some(cwd) = cwd.as_deref().filter(|_| !discard_worktree)
            && let Some(unsaved) = self.worktrees().unsaved_if_last(cwd, &WorktreeUser::record(session_id)).await
        {
            return Ok(confirmation(t!("{unsaved} Dismissing deletes them along with the worktree.", unsaved = unsaved)));
        }
        self.records().forget(Some(session_id))?;
        (self.init.publish)();
        if let Some(cwd) = cwd {
            self.release_later(cwd, discard_worktree);
        }
        Ok(None)
    }

    fn release_later(&self, directory: String, discard_worktree: bool) {
        let worktrees = self.worktrees().clone();
        rt::spawn(async move { worktrees.release(&directory, discard_worktree).await });
    }

    pub async fn request_archive(&self, input: SessionsArchiveArgs) -> Result<SessionCloseReply> {
        let discard_worktree = input.discard_worktree == Some(true);
        let (id, session_id) = (input.id.as_deref(), input.session_id.as_deref());
        let session = id.and_then(|id| self.find(|candidate| candidate.id == id));
        let cwd = match &session {
            Some(session) => Some(session.launch_target.directory.clone()),
            None => session_id.and_then(|session_id| self.records().dormant_of(session_id)?.cwd),
        };
        if let Some(cwd) = cwd.filter(|_| !discard_worktree) {
            let user = match (&session, session_id) {
                (Some(session), _) => WorktreeUser::tab(session),
                (None, Some(session_id)) => WorktreeUser::record(session_id),
                (None, None) => WorktreeUser::default(),
            };
            if let Some(unsaved) = self.worktrees().unsaved_if_last(&cwd, &user).await {
                return Ok(confirmation(t!("{unsaved} Archiving deletes them along with the worktree.", unsaved = unsaved)));
            }
        }
        self.archive(id, session_id, discard_worktree)?;
        Ok(None)
    }

    pub fn archive(&self, id: Option<&str>, session_id: Option<&str>, discard_worktree: bool) -> Result<()> {
        let session = id.and_then(|id| self.find(|candidate| candidate.id == id));
        let standing = session.as_ref().and_then(|session| self.standing(&session.id));
        let archived_id =
            standing.as_ref().map(|row| row.session_id.clone()).or_else(|| session.as_ref()?.session_id()).or_else(|| session_id.map(str::to_owned));
        let Some(archived_id) = archived_id else { bail!("{}", t!("Couldn't find the session to archive.")) };
        let live = session.as_ref().map_or_else(ArchivedTab::default, |session| ArchivedTab {
            cwd: Some(session.launch_target.directory.clone()),
            title: Some(session.title()),
            agent: Some(standing.as_ref().map_or_else(|| session.agent(), |row| row.agent)),
        });
        let record = self.records().archive(&archived_id, live)?;
        if let Some(session) = &session {
            self.take_standing(&session.id);
            self.take_tab(&session.id);
            self.release_after(session, SessionClose::default(), discard_worktree);
        } else if let Some(cwd) = record.cwd {
            self.release_later(cwd, discard_worktree);
        }
        (self.init.publish)();
        Ok(())
    }

    pub fn save_records(&self) -> Result<()> {
        for session in self.sessions() {
            let model = session.model();
            let Some(session_id) = model.status.session_id.as_deref().filter(|_| has_own_user_turn(&model.items)) else { continue };
            if let Some(standing) = self.take_standing(&session.id) {
                self.records().supersede(&standing.session_id, session_id)?;
            }
            self.records().save(
                session_id,
                &session.launch_target.directory,
                &session.title(),
                session.agent(),
                self.init.workers.parent_session_of(&session.id).as_deref(),
                Some(&session.earlier),
            )?;
        }
        Ok(())
    }

    pub fn mark_interrupted(&self) -> Result<()> {
        self.save_records()?;
        for session in self.sessions() {
            let Some(session_id) = session.session_id().filter(|_| session.controller.snapshot().status.is_turn_active) else { continue };
            self.records().mark_interrupted(&session_id, &session.launch_target.directory, &session.title(), session.agent())?;
        }
        Ok(())
    }

    pub fn interrupted_turns(self: &Rc<Self>) -> Vec<InterruptedTurn> {
        let turns = self.records().dormant_rows().into_iter().filter_map(|record| {
            let at = time::parse(record.interrupted_at.as_deref()?).unwrap_or(0);
            let cwd = record.cwd?;
            let (tabs, records, id) = (self.clone(), self.records().clone(), record.id.clone());
            let (session_id, title, agent) = (record.id, record.title, record.agent.unwrap_or(LEGACY_AGENT_KIND));
            Some(InterruptedTurn {
                at,
                resume: Rc::new(move |automatic| {
                    let (tabs, session_id, cwd, title) = (tabs.clone(), session_id.clone(), cwd.clone(), title.clone());
                    boxed(async move {
                        tabs.resume_past(&session_id, &cwd, title.as_deref(), Some(automatic), Some(agent)).await?;
                        Ok::<_, Error>(())
                    })
                }),
                dismiss: Rc::new(move || {
                    let _ = records.clear_interrupted(&id);
                }),
            })
        });
        turns.collect()
    }
}
