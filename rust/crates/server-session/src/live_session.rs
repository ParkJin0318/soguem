use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent_drivers::{
    AgentKind, AgentRoots, FileRewind, ImageAttachment, McpAction, PermissionDecision, PromptOrigin, PromptOutcome, PromptSettle, SessionClose,
    SessionConfigOption, TaskOutput,
};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture, boxed};
use jskit::time::now_ms;
use jskit::{Result, bail, re, regex::RegexExt, text, value};
use server_data::sys;
use shared_base::{error_message, new_id, t, tc};
use shared_protocol::{
    ComposerInjection, McpApprovalChoice, PromptHistoryItem, PromptHistoryScope, SessionAnswer, SessionHead, SessionItemsPatch, SessionItemsSnapshot,
    SessionPermissionAnswer, WireImage, WireQueuedMessage,
};
use shared_session::{
    AttachedFile, AttachedSnippet, BackgroundTask, CommandCatalog, CommandEntry, ConversationContent, ConversationExportInput, ConversationHandoff,
    ConversationItem, ConversationModel, EarlierSession, ElicitationAction, ElicitationMode, LiveSessionPhase, ModelRef, NativeCommand, Notice, NoticeKind,
    PendingInteraction, RewindChange, RewindPoint, RewindPreview, RewindStat, RewindStatus, SESSION_MODE, SLEEP_CONTINUATION, SessionCardName,
    SessionExtraOption, SessionHistoryEntry, SessionModelMenu, SessionSender, SideExchange, TerminalLaunchTarget, ToolCallState, ToolKind, USER_SHELL_TOOL,
    allow, background_task_list, choose, clone_model, code_rewind_context, compose_attachments, conversation_markdown, deny, display_title, elicitation_answer,
    elicitation_content, export_file_name, handoff_notice, has_exited, has_own_user_turn, last_reply_text, new_tool_call, peer_message_display,
    peer_message_prompt, phase, shown_background_tasks, side_thread_question, split_attachments,
};

use crate::detached::detached;
use crate::{
    BranchPlan, Capped, CarriedConversation, ExternalEditorTools, Fidelity, LiveSessionController, LocalCommandTools, McpReach, PromptHistory,
    PromptHistoryEntry, SessionFeature, SessionFeed, accepts_peer_messages, compact_language_context, detect_conversation_language, edit_externally,
    keybindings_file, record_mcp_approval, run_user_shell, session_extra_options, shell_context, toggle_vim_mode, wire_queued,
};

#[derive(Clone, Debug, PartialEq)]
pub enum LiveSessionRequest {
    NewSession,
    Resume { entry: SessionHistoryEntry },
    Close,
    Renamed { title: String },
    Archive,
    SwitchAgent { reference: ModelRef, carry: Option<ComposerInjection> },
    Fork { before_item_id: Option<String> },
    Rewind { item_id: String },
    ChangeCwd { directory: String },
    Reload,
}

pub trait SessionModels {
    fn menu(&self, session: &LiveSession) -> SessionModelMenu;
    fn resolve(&self, value: &str, session: &LiveSession) -> ModelRef;
    fn chosen(&self, reference: &ModelRef);
}

pub trait LiveSessionSink {
    fn head(&self, session: &Rc<LiveSession>);
    fn items(&self, session: &Rc<LiveSession>, patch: SessionItemsPatch);
    fn composer(&self, session: &Rc<LiveSession>, injection: ComposerInjection);
    fn request(&self, session: &Rc<LiveSession>, request: LiveSessionRequest);
}

pub type AskSideQuestion = Rc<dyn Fn(&Rc<LiveSession>, String) -> LocalFuture<Result<String>>>;
pub type ShowSessionCard = Rc<dyn Fn(&Rc<LiveSession>, SessionCardName, &str)>;

pub struct LiveSessionInit {
    pub id: Option<String>,
    pub target: TerminalLaunchTarget,
    pub controller: Rc<LiveSessionController>,
    pub sink: Rc<dyn LiveSessionSink>,
    pub worker_of: Option<String>,
    pub earlier: Vec<EarlierSession>,
    pub publish_interval_ms: Option<u64>,
    pub local_tools: Option<LocalCommandTools>,
    pub prompt_history: Option<Rc<PromptHistory>>,
    pub on_input_preferences_changed: Option<Rc<dyn Fn()>>,
    pub on_turn_sent: Option<Rc<dyn Fn()>>,
    pub models: Option<Rc<dyn SessionModels>>,
    pub side_question: Option<AskSideQuestion>,
    pub show_card: Option<ShowSessionCard>,
}

impl LiveSessionInit {
    pub fn new(target: TerminalLaunchTarget, controller: Rc<LiveSessionController>, sink: Rc<dyn LiveSessionSink>) -> Self {
        LiveSessionInit {
            id: None,
            target,
            controller,
            sink,
            worker_of: None,
            earlier: Vec::new(),
            publish_interval_ms: None,
            local_tools: None,
            prompt_history: None,
            on_input_preferences_changed: None,
            on_turn_sent: None,
            models: None,
            side_question: None,
            show_card: None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SubmitOptions {
    pub now: bool,
    pub display: Option<String>,
    pub pastes: Option<IndexMap<String, String>>,
    pub files: Vec<String>,
    pub snippets: Vec<AttachedSnippet>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentRewindPreview {
    pub changes: Vec<RewindChange>,
    pub stat: Option<RewindStat>,
}

const SENT_PASTES_LIMIT: usize = 8;
pub const PUBLISH_INTERVAL_MS: u64 = 33;

type ConfigOptions = Rc<Vec<SessionConfigOption>>;

struct ModelMenuMemo {
    key: String,
    source: ConfigOptions,
    menu: SessionModelMenu,
}

struct ExtraOptionsMemo {
    source: ConfigOptions,
    options: Vec<SessionExtraOption>,
}

pub struct LiveSession {
    pub id: String,
    pub launch_target: TerminalLaunchTarget,
    pub controller: Rc<LiveSessionController>,
    pub worker_of: RefCell<Option<String>>,
    pub earlier: Vec<EarlierSession>,
    model: RefCell<Rc<ConversationModel>>,
    pid: Cell<Option<u32>>,
    start_error: RefCell<Option<String>>,
    custom_title: RefCell<Option<String>>,
    mode_before_plan: RefCell<Option<String>>,
    feed: RefCell<SessionFeed>,
    sent_pastes: RefCell<IndexMap<String, IndexMap<i64, String>>>,
    sink: Rc<dyn LiveSessionSink>,
    publish_interval_ms: u64,
    prompt_history_file: Option<Rc<PromptHistory>>,
    local_tools: Option<LocalCommandTools>,
    on_input_preferences_changed: Option<Rc<dyn Fn()>>,
    on_turn_sent: Option<Rc<dyn Fn()>>,
    models: Option<Rc<dyn SessionModels>>,
    ask_side_question: Option<AskSideQuestion>,
    show_card: Option<ShowSessionCard>,
    asides: RefCell<Vec<SideExchange>>,
    model_menu_memo: RefCell<Option<ModelMenuMemo>>,
    extra_options_memo: RefCell<Option<ExtraOptionsMemo>>,
    catalog_revision: Cell<u64>,
    pumping: Cell<bool>,
    later_context: RefCell<Vec<String>>,
    compacted_count: Cell<usize>,
    extra_directories: RefCell<IndexSet<String>>,
}

fn info(text: String) -> Notice {
    Notice { kind: NoticeKind::Info, text }
}

fn failure(text: String) -> Notice {
    Notice { kind: NoticeKind::Error, text }
}

fn call_hook(hook: &Option<Rc<dyn Fn()>>) {
    if let Some(hook) = hook {
        hook();
    }
}

fn home_expanded(path: &str, home: &str) -> String {
    if home.is_empty() {
        return path.to_owned();
    }
    match path.strip_prefix("~/") {
        Some(rest) => sys::join(&[home, rest]),
        None if path == "~" => home.to_owned(),
        None => path.to_owned(),
    }
}

impl LiveSession {
    pub fn new(init: LiveSessionInit) -> Rc<Self> {
        let model = clone_model(&init.controller.snapshot());
        let feed = SessionFeed::new(model.items.clone());
        Rc::new(LiveSession {
            id: init.id.unwrap_or_else(new_id),
            launch_target: init.target,
            controller: init.controller,
            worker_of: RefCell::new(init.worker_of),
            earlier: init.earlier,
            model: RefCell::new(Rc::new(model)),
            pid: Cell::default(),
            start_error: RefCell::default(),
            custom_title: RefCell::default(),
            mode_before_plan: RefCell::default(),
            feed: RefCell::new(feed),
            sent_pastes: RefCell::default(),
            sink: init.sink,
            publish_interval_ms: init.publish_interval_ms.unwrap_or(PUBLISH_INTERVAL_MS),
            prompt_history_file: init.prompt_history,
            local_tools: init.local_tools,
            on_input_preferences_changed: init.on_input_preferences_changed,
            on_turn_sent: init.on_turn_sent,
            models: init.models,
            ask_side_question: init.side_question,
            show_card: init.show_card,
            asides: RefCell::default(),
            model_menu_memo: RefCell::default(),
            extra_options_memo: RefCell::default(),
            catalog_revision: Cell::default(),
            pumping: Cell::default(),
            later_context: RefCell::default(),
            compacted_count: Cell::default(),
            extra_directories: RefCell::default(),
        })
    }

    pub fn model(&self) -> Rc<ConversationModel> {
        self.model.borrow().clone()
    }

    pub fn agent(&self) -> AgentKind {
        self.controller.agent
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid.get()
    }

    pub fn worker_of(&self) -> Option<String> {
        self.worker_of.borrow().clone()
    }

    pub fn start_error(&self) -> Option<String> {
        self.start_error.borrow().clone()
    }

    pub fn custom_title(&self) -> Option<String> {
        self.custom_title.borrow().clone()
    }

    pub fn set_custom_title(self: &Rc<Self>, title: Option<String>) {
        if *self.custom_title.borrow() == title {
            return;
        }
        self.custom_title.replace(title);
        self.sink.head(self);
    }

    pub fn phase(&self) -> LiveSessionPhase {
        phase(&self.model())
    }

    pub fn cwd(&self) -> String {
        self.model().status.cwd.clone().unwrap_or_else(|| self.launch_target.directory.clone())
    }

    pub fn is_running(&self) -> bool {
        !has_exited(&self.model().status) && self.start_error.borrow().is_none()
    }

    pub fn session_id(&self) -> Option<String> {
        self.model().status.session_id.clone().or_else(|| self.controller.session_id())
    }

    pub fn title(&self) -> String {
        self.title_or(&self.launch_target.label)
    }

    pub fn title_or(&self, fallback: &str) -> String {
        self.custom_title().unwrap_or_else(|| display_title(&self.model(), fallback))
    }

    pub fn start(self: &Rc<Self>, initial_prompt: Option<&str>, automatic_display: Option<&str>, settle: Option<PromptSettle>) {
        let held = Rc::new(RefCell::new(settle));
        let forwarded = held.borrow().is_some().then(|| {
            let held = held.clone();
            Box::new(move |outcome| {
                let settle = held.take();
                if let Some(settle) = settle {
                    settle(outcome);
                }
            }) as PromptSettle
        });
        if let Err(error) = self.controller.start(initial_prompt, automatic_display, forwarded) {
            let settle = held.take();
            if let Some(settle) = settle {
                settle(PromptOutcome::Dropped);
            }
            self.start_error.replace(Some(t!("Couldn't start the session: {error}", error = error_message(&error))));
            self.sink.head(self);
            return;
        }
        if initial_prompt.is_some_and(|prompt| !text::trim(prompt).is_empty()) {
            call_hook(&self.on_turn_sent);
        }
        self.pid.set(self.controller.pid());
        self.sink.head(self);
        self.pump();
    }

    fn pump(self: &Rc<Self>) {
        let session = self.clone();
        let snapshots = self.controller.snapshots();
        let mut next = snapshots.next();
        self.pumping.set(true);
        rt::spawn(async move {
            while let Some(snapshot) = next.await {
                let _ = rt::attempt(|| session.accept(snapshot));
                rt::sleep(session.publish_interval_ms).await;
                next = snapshots.next();
            }
            let stderr = session.controller.stderr_tail();
            let tail = stderr.trim();
            if session.model().status.exit_code.is_some_and(|code| code != 0) && !tail.is_empty() {
                let skipped = tail.chars().count().saturating_sub(600);
                session.start_error.replace(Some(tail.chars().skip(skipped).collect()));
            }
            session.sink.head(&session);
        });
    }

    fn accept(self: &Rc<Self>, snapshot: ConversationModel) {
        let previous = self.model();
        if snapshot.revision == previous.revision {
            return;
        }
        let snapshot = Rc::new(snapshot);
        self.model.replace(snapshot.clone());
        let compacted = |item: &&Rc<ConversationItem>| matches!(&item.content, ConversationContent::Notice { notice } if notice.kind == NoticeKind::Compacted);
        let now_compacted = snapshot.items.iter().filter(compacted).count();
        let replayed = snapshot.replaying || previous.replaying;
        let stopped = previous.status.is_compacting == Some(true) && snapshot.status.is_compacting != Some(true);
        let finished_compacting = !replayed && (stopped || now_compacted > self.compacted_count.get());
        self.compacted_count.set(now_compacted);
        if finished_compacting && let Some(language) = detect_conversation_language(&snapshot.items) {
            self.append_context(&compact_language_context(&language));
        }
        let patch = self.feed.borrow_mut().accept(&snapshot);
        if let Some(patch) = patch {
            self.sink.items(self, patch);
        }
        self.sink.head(self);
    }

    pub fn head(&self) -> SessionHead {
        let model = self.model();
        let queued = self.feed.borrow_mut().queued(&model.queued);
        let items_seq = self.feed.borrow().seq();
        let asides = self.asides.borrow().clone();
        SessionHead {
            id: self.id.clone(),
            title: self.title(),
            phase: phase(&model),
            agent: self.agent(),
            capabilities: self.controller.definition.capabilities(),
            models: self.model_menu(),
            extra_options: self.extra_options(),
            start_error: self.start_error(),
            items_seq,
            item_count: model.items.len() as i64,
            commands: self.commands(),
            pending: model.pending.clone(),
            tasks: model.tasks.clone(),
            status: model.status.clone(),
            background: self.background(),
            background_tasks: background_task_list(&model),
            queued,
            revision: model.revision,
            asides: Some(asides).filter(|asides| !asides.is_empty()),
        }
    }

    pub fn subagent_items(&self, tool_use_id: &str) -> LocalFuture<Vec<Rc<ConversationItem>>> {
        self.controller.subagent_items(tool_use_id)
    }

    fn background(&self) -> Vec<BackgroundTask> {
        let source = self.model().background.clone();
        if source.is_empty() { Vec::new() } else { shown_background_tasks(&source, now_ms()) }
    }

    pub fn background_output(&self, task_id: &str) -> LocalFuture<TaskOutput> {
        self.controller.background_output(task_id)
    }

    pub fn stop_background(&self, task_id: &str) {
        self.controller.stop_background(task_id);
    }

    pub fn has_conversation(&self) -> bool {
        let model = self.model();
        model.status.is_turn_active || !model.queued.is_empty() || model.items.iter().any(|item| item.is_user())
    }

    pub fn has_own_conversation(&self) -> bool {
        has_own_user_turn(&self.controller.snapshot().items)
    }

    pub fn conversation(&self) -> CarriedConversation {
        self.controller.conversation()
    }

    fn model_menu(&self) -> SessionModelMenu {
        let Some(models) = &self.models else { return SessionModelMenu::default() };
        let model = self.model();
        let key = format!("{}|{}", self.catalog_revision.get(), model.status.model.as_deref().unwrap_or_default());
        let source = &model.status.config_options;
        if let Some(memo) = &*self.model_menu_memo.borrow()
            && memo.key == key
            && Rc::ptr_eq(&memo.source, source)
        {
            return memo.menu.clone();
        }
        let menu = models.menu(self);
        self.model_menu_memo.replace(Some(ModelMenuMemo { key, source: source.clone(), menu: menu.clone() }));
        menu
    }

    fn extra_options(&self) -> Vec<SessionExtraOption> {
        let model = self.model();
        let source = &model.status.config_options;
        if let Some(memo) = &*self.extra_options_memo.borrow()
            && Rc::ptr_eq(&memo.source, source)
        {
            return memo.options.clone();
        }
        let options = session_extra_options(&model.status);
        self.extra_options_memo.replace(Some(ExtraOptionsMemo { source: source.clone(), options: options.clone() }));
        options
    }

    pub fn models_changed(self: &Rc<Self>) {
        self.catalog_revision.update(|revision| revision + 1);
        self.sink.head(self);
    }

    fn commands(&self) -> Vec<CommandEntry> {
        self.feed.borrow_mut().commands(&self.model().status)
    }

    pub fn image(&self, image_id: &str) -> Option<WireImage> {
        let images = self.model().images.clone();
        let stored = images.borrow().get(image_id).cloned()?;
        Some(WireImage { id: image_id.to_owned(), media_type: stored.media_type.clone(), data: stored.data.clone() })
    }

    pub fn items_snapshot(self: &Rc<Self>) -> SessionItemsSnapshot {
        self.items_snapshot_at(now_ms())
    }

    pub fn items_snapshot_at(self: &Rc<Self>, now: i64) -> SessionItemsSnapshot {
        if self.pumping.get() {
            self.accept(self.controller.snapshot());
        }
        let view = self.feed.borrow_mut().view(now);
        if let Some(held) = view.held {
            let session = self.clone();
            rt::set_timeout(50, move || session.sink.composer(&session, held));
        }
        SessionItemsSnapshot { seq: view.seq, items: view.items }
    }

    pub fn inject_composer(self: &Rc<Self>, input: ComposerInjection) {
        self.inject_composer_at(input, now_ms());
    }

    pub fn inject_composer_at(self: &Rc<Self>, input: ComposerInjection, now: i64) {
        let split = split_attachments(&input.draft);
        let mut injection = input;
        if !split.files.is_empty() || !split.snippets.is_empty() {
            injection.draft = split.text;
            injection.files.get_or_insert_default().extend(split.files);
            injection.snippets.get_or_insert_default().extend(split.snippets);
        }
        if injection.pastes.is_none() {
            injection.pastes = self.sent_pastes.borrow().get(text::trim(&injection.draft)).cloned();
        }
        let live = self.feed.borrow_mut().hold(&injection, now);
        if live {
            self.sink.composer(self, injection);
        }
    }

    fn remember_pastes(&self, display: &str, pastes: &IndexMap<String, String>) {
        let mut kept: IndexMap<i64, String> = pastes
            .iter()
            .filter(|(key, _)| display.contains(&format!("[Pasted text #{key}")))
            .filter_map(|(key, body)| Some((key.parse().ok()?, body.clone())))
            .collect();
        if kept.is_empty() {
            return;
        }
        kept.sort_unstable_keys();
        let key = text::trim(display);
        let mut sent = self.sent_pastes.borrow_mut();
        sent.shift_remove(key);
        sent.insert(key.to_owned(), kept);
        while sent.len() > SENT_PASTES_LIMIT {
            sent.shift_remove_index(0);
        }
    }

    pub fn rename(self: &Rc<Self>, title: Option<&str>) {
        let title = title.map(text::trim).filter(|title| !title.is_empty()).map(str::to_owned);
        self.set_custom_title(title.clone());
        let Some(title) = title else { return };
        self.sink.request(self, LiveSessionRequest::Renamed { title: title.clone() });
        let renaming = self.controller.rename(&title);
        rt::spawn(async move { _ = renaming.await });
    }

    fn is_agent_command(&self, text: &str) -> bool {
        let Some(rest) = text.strip_prefix('/') else { return false };
        let end = rest.find(|letter| letter == '/' || text::is_space(letter)).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        !name.is_empty() && !after.starts_with('/') && self.model().status.commands.iter().any(|command| command.name == name)
    }

    fn with_context(&self, text: &str) -> String {
        if self.later_context.borrow().is_empty() || self.is_agent_command(text) {
            return text.to_owned();
        }
        let context = self.later_context.take().join("\n");
        if text.is_empty() { context } else { format!("{context}\n\n{text}") }
    }

    pub fn send(&self, text: &str, images: Vec<ImageAttachment>) {
        call_hook(&self.on_turn_sent);
        let body = self.with_context(text);
        self.controller.send(&body, images, (body != text).then_some(text), None);
    }

    fn agent_roots(&self, home: &str) -> AgentRoots {
        AgentRoots { home: home.to_owned(), cwd: self.cwd() }
    }

    pub fn receive_peer(&self, from: &SessionSender, message: &str) -> bool {
        if !self.accepts_peers() {
            self.add_notice(info(t!(
                "Refused a message from another session ({title}) because of the setting crossSessionInbound: refuse.",
                title = &from.title
            )));
            return false;
        }
        call_hook(&self.on_turn_sent);
        self.controller.send_from(
            &self.with_context(&peer_message_prompt(from, message)),
            PromptOrigin::Peer { from: from.id.clone(), name: Some(from.title.clone()) },
            &peer_message_display(&from.title, message),
        )
    }

    pub fn receive_worker_result(&self, from: &SessionSender, prompt: &str, display: &str) -> bool {
        call_hook(&self.on_turn_sent);
        let origin = PromptOrigin::Peer { from: from.id.clone(), name: Some(from.title.clone()) };
        self.controller.send_from(&self.with_context(prompt), origin, display)
    }

    pub fn accepts_peers(&self) -> bool {
        let Some(tools) = &self.local_tools else { return true };
        accepts_peer_messages(&*self.controller.definition, &self.agent_roots(&tools.home))
    }

    pub fn continue_after_sleep(&self) {
        self.controller.interrupt();
        call_hook(&self.on_turn_sent);
        self.controller.send_from(SLEEP_CONTINUATION.prompt, PromptOrigin::AutoContinuation, &SLEEP_CONTINUATION.display());
    }

    pub fn wake_automatically(&self, text: &str, display: &str) -> bool {
        call_hook(&self.on_turn_sent);
        self.controller.send_from(text, PromptOrigin::AutoContinuation, display)
    }

    pub fn append_context(&self, text: &str) {
        self.later_context.borrow_mut().push(text.to_owned());
    }

    pub fn take_context(&self) -> Vec<String> {
        self.later_context.take()
    }

    pub fn send_as(&self, text: &str, display: &str) -> LocalFuture<PromptOutcome> {
        call_hook(&self.on_turn_sent);
        let settled = rt::Deferred::new();
        let settle = settled.clone();
        self.controller.send(
            &self.with_context(text),
            Vec::new(),
            Some(display),
            Some(Box::new(move |outcome| {
                settle.resolve(outcome);
            })),
        );
        boxed(async move { settled.wait().await })
    }

    pub fn submit(self: &Rc<Self>, text: &str, images: Vec<ImageAttachment>, options: SubmitOptions) -> Option<NativeCommand> {
        let SubmitOptions { now, display, pastes, files, snippets } = options;
        self.record_prompt(display.as_deref().unwrap_or(text), pastes.as_ref());
        if let (Some(display), Some(pastes)) = (&display, &pastes) {
            self.remember_pastes(display, pastes);
        }
        let files = self.attached_files(files);
        let attached = !images.is_empty() || !files.is_empty() || !snippets.is_empty();
        let command = CommandCatalog::native(text).filter(|command| !attached || matches!(command, NativeCommand::Plan { .. }));
        let compose = |body: &str| compose_attachments(body, &files, &snippets);
        let Some(command) = command else {
            let unknown = if attached { None } else { CommandCatalog::unknown(text, &self.commands()) };
            if let Some(unknown) = unknown {
                let text = match unknown.closest {
                    None => t!("This command isn't available here: /{name}", name = unknown.name),
                    Some(closest) => {
                        t!("This command isn't available here: /{name} · there is a /{closest} command", name = unknown.name, closest = closest)
                    }
                };
                self.add_notice(Notice { kind: NoticeKind::Warning, text });
            }
            let composed = compose(text);
            let shown = display.as_deref().map(compose);
            let body = self.with_context(&composed);
            call_hook(&self.on_turn_sent);
            let shown = shown.or_else(|| (body != composed).then_some(composed));
            if now {
                self.controller.send_now(&body, images, shown.as_deref());
            } else {
                self.controller.send(&body, images, shown.as_deref(), None);
            }
            return None;
        };
        match command {
            NativeCommand::Shell { command } => self.shell(command),
            NativeCommand::Copy { back, .. } => {
                let Some(text) = last_reply_text(&self.model().items, back.unwrap_or(1) as usize) else {
                    self.add_notice(info(match back {
                        None => t!("No reply to copy."),
                        Some(back) => t!("There is no reply {back} back from the latest.", back = back),
                    }));
                    return None;
                };
                return Some(NativeCommand::Copy { text: Some(text), back: None });
            }
            NativeCommand::Vim => self.toggle_vim(),
            NativeCommand::Keybindings { .. } => match keybindings_file(&self.local_tools.as_ref()?.home) {
                Ok(path) => return Some(NativeCommand::Keybindings { path: Some(path) }),
                Err(error) => {
                    self.add_notice(failure(t!("Couldn't create the keybindings file · {error}", error = error_message(&error))));
                }
            },
            NativeCommand::SetModel { model } => self.set_model(&model, None),
            NativeCommand::SetEffort { level } => self.set_effort(&level),
            NativeCommand::Rename { title } => self.rename(Some(&title)),
            NativeCommand::Plan { prompt } => self.plan(&if attached { compose(&prompt) } else { prompt }, images),
            NativeCommand::Clear => {
                if self.controller.status().is_turn_active {
                    self.add_notice(info(t!("You can clear the conversation once the reply finishes. Stop it with esc, then try again.")));
                } else {
                    self.sink.request(self, LiveSessionRequest::NewSession);
                }
            }
            NativeCommand::Fork => self.fork(None),
            NativeCommand::SideQuestion { ref question } => {
                drop(self.ask_aside(question));
                return Some(command);
            }
            NativeCommand::Card { card, command } => match &self.show_card {
                None => self.add_notice(info(t!("That command isn't available in this session."))),
                Some(show_card) => show_card(self, card, &command),
            },
            NativeCommand::Unavailable { name } => self.add_notice(info(t!("The /{name} command isn't available in the app.", name = name))),
            NativeCommand::Option { category, value } => return self.choose_option(category, value),
            NativeCommand::Fast { on } => self.toggle_fast_mode(on),
            NativeCommand::Export { path } => self.export_conversation(&path),
            NativeCommand::AddDir { ref path } => {
                if path.is_empty() {
                    return Some(command);
                }
                self.add_directory(path);
            }
            NativeCommand::ReloadPlugins => self.reload_plugins(),
            NativeCommand::Doctor => self.run_doctor(),
            NativeCommand::Close => self.sink.request(self, LiveSessionRequest::Close),
            NativeCommand::Diff
            | NativeCommand::Tasks
            | NativeCommand::Rewind
            | NativeCommand::CompactConfirm
            | NativeCommand::Panel { .. }
            | NativeCommand::ModelPicker
            | NativeCommand::EffortPicker
            | NativeCommand::ModePicker
            | NativeCommand::Settings { .. }
            | NativeCommand::Resume { .. } => return Some(command),
        }
        None
    }

    fn reload_plugins(self: &Rc<Self>) {
        let session = self.clone();
        let reloading = self.controller.reload();
        rt::spawn(async move {
            match reloading.await {
                Ok(Some(outcome)) => session.add_notice(info(outcome.summary)),
                Ok(None) => {
                    session.add_notice(info(t!("Reloading plugins and settings…")));
                    session.sink.request(&session, LiveSessionRequest::Reload);
                }
                Err(error) => session.add_notice(failure(t!("Couldn't reload · {error}", error = error_message(&error)))),
            }
        });
    }

    fn shell(self: &Rc<Self>, command: String) {
        if command.is_empty() {
            return;
        }
        if self.controller.status().is_turn_active {
            self.add_notice(info(t!("You can run shell commands once the reply finishes.")));
            return;
        }
        let Some(tools) = self.local_tools.clone() else {
            self.add_notice(failure(t!("Shell commands can't run in this session.")));
            return;
        };
        let (session, cwd) = (self.clone(), self.cwd());
        rt::spawn(async move {
            let run = run_user_shell(&tools, &command, &cwd).await;
            let output: Vec<&str> = [run.stdout.as_str(), run.stderr.as_str()].into_iter().filter(|part| !part.is_empty()).collect();
            let mut call = new_tool_call(format!("shell-{}", new_id()), USER_SHELL_TOOL);
            call.kind = Some(ToolKind::Execute);
            call.input = value!({ "command": command });
            call.state = if run.exit_code == 0 { ToolCallState::Succeeded } else { ToolCallState::Failed };
            call.result = Some(output.join("\n"));
            session.controller.add_local_tool(call);
            session.append_context(&shell_context(&command, &run));
        });
    }

    fn choose_option(&self, category: String, value: Option<String>) -> Option<NativeCommand> {
        let options = self.model().status.config_options.clone();
        let Some(option) = options.iter().find(|option| option.category.as_ref() == Some(&category) && option.options.len() >= 2) else {
            self.add_notice(info(t!("This agent's sessions don't have that setting.")));
            return None;
        };
        let Some(value) = value else { return Some(NativeCommand::Option { category, value: None }) };
        let wanted = value.to_lowercase();
        let Some(choice) = option.options.iter().find(|choice| choice.value.to_lowercase() == wanted || choice.name.to_lowercase() == wanted) else {
            let values: Vec<&str> = option.options.iter().map(|choice| choice.value.as_str()).collect();
            self.add_notice(info(t!("That's not one of the choices · {values}", values = values.join(", "))));
            return None;
        };
        self.set_option(&option.id, &choice.value);
        self.add_notice(info(t!("{name} · {name2}. Applies to this session only.", name = &option.name, name2 = &choice.name)));
        None
    }

    fn toggle_vim(&self) {
        let Some(tools) = &self.local_tools else { return };
        match toggle_vim_mode(&tools.home, &self.cwd()) {
            Ok(on) => {
                call_hook(&self.on_input_preferences_changed);
                self.add_notice(info(if on { t!("Turned on vim mode in the input.") } else { t!("Turned off vim mode in the input.") }));
            }
            Err(error) => self.add_notice(failure(t!("Couldn't change vim mode · {error}", error = error_message(&error)))),
        }
    }

    fn attached_files(&self, paths: Vec<String>) -> Vec<AttachedFile> {
        let mut files = Vec::new();
        for path in paths.into_iter().collect::<IndexSet<_>>() {
            let found = if sys::is_absolute(&path) { sys::stat(&path).ok() } else { None };
            match found {
                Some(found) => files.push(AttachedFile { path, directory: found.is_dir() }),
                None => self.add_notice(failure(t!("Couldn't find an attached file, so it was left out · {path}", path = path))),
            }
        }
        files
    }

    pub fn edit_externally(self: &Rc<Self>, text: &str) -> LocalFuture<Result<()>> {
        let Some(tools) = self.local_tools.clone() else {
            let error = jskit::Error::msg(t!("An external editor can't be opened in this session."));
            return rt::ready(Err(error));
        };
        let (session, text) = (self.clone(), text.to_owned());
        let environment = (tools.environment)();
        detached(async move {
            let environment = environment.await;
            let resolve = {
                let environment = environment.clone();
                move |name: &str| tools.resolve.as_ref().and_then(|resolve| resolve(name, &environment))
            };
            let editor =
                ExternalEditorTools { runner: tools.runner.clone(), environment, resolve: Rc::new(resolve), open_terminal: tools.open_terminal.clone() };
            edit_externally(&text, &editor, move |edited| {
                session.inject_composer(ComposerInjection { draft: edited.to_owned(), ..Default::default() });
            })
            .await
        })
    }

    pub fn prompt_history(&self, scope: PromptHistoryScope) -> Vec<PromptHistoryItem> {
        let Some(file) = &self.prompt_history_file else { return Vec::new() };
        let recalled = match scope {
            PromptHistoryScope::Everywhere => file.everywhere(),
            PromptHistoryScope::Project => file.recent(&self.cwd()),
        };
        recalled.into_iter().map(|prompt| PromptHistoryItem { display: prompt.display, pastes: prompt.pastes }).collect()
    }

    fn record_prompt(&self, text: &str, pastes: Option<&IndexMap<String, String>>) {
        let display = text::trim(text);
        let Some(file) = self.prompt_history_file.as_ref().filter(|_| !display.is_empty()) else { return };
        let pastes = pastes.map(|pastes| {
            let mut numbered: IndexMap<i64, String> = pastes.iter().filter_map(|(key, body)| Some((key.parse().ok()?, body.clone()))).collect();
            numbered.sort_unstable_keys();
            numbered
        });
        let entry = PromptHistoryEntry { display: display.to_owned(), project: self.cwd(), session_id: self.session_id(), timestamp: now_ms(), pastes };
        let _ = file.append(&entry);
    }

    pub fn edit_queued(self: &Rc<Self>, id: &str) -> Option<WireQueuedMessage> {
        let wire = wire_queued(&*self.controller.take_queued(id)?);
        self.inject_composer(ComposerInjection {
            draft: wire.text.clone(),
            prepend: Some(true),
            images: Some(wire.images.clone()).filter(|images| !images.is_empty()),
            files: wire.files.clone(),
            snippets: wire.snippets.clone(),
            ..Default::default()
        });
        Some(wire)
    }

    pub fn set_effort(&self, level: &str) {
        self.controller.set_effort(level);
    }

    pub fn set_model(self: &Rc<Self>, value: &str, carry: Option<ComposerInjection>) {
        let reference = match &self.models {
            Some(models) => {
                let reference = models.resolve(value, self);
                models.chosen(&reference);
                reference
            }
            None => ModelRef { agent: self.agent(), model: value.to_owned() },
        };
        if reference.agent == self.agent() {
            self.controller.set_model(&reference.model);
            return;
        }
        self.sink.request(self, LiveSessionRequest::SwitchAgent { reference, carry });
    }

    pub fn set_option(&self, config_id: &str, value: &str) {
        self.controller.set_option(config_id, value);
    }

    pub fn request_resume(self: &Rc<Self>, entry: SessionHistoryEntry) {
        self.sink.request(self, LiveSessionRequest::Resume { entry });
    }

    pub fn ask_aside(self: &Rc<Self>, raw_question: &str) -> LocalFuture<()> {
        let question = raw_question.trim();
        if question.is_empty() {
            return rt::ready(());
        }
        let id = format!("aside-{}", new_id());
        let previous = self.asides.borrow().clone();
        self.asides.borrow_mut().push(SideExchange { id: id.clone(), question: question.to_owned(), answer: None, failed: None, asked_at: now_ms() });
        self.sink.head(self);
        let Some(ask) = &self.ask_side_question else {
            self.settle_aside(&id, Err(t!("Side questions aren't available in this session.")));
            return rt::ready(());
        };
        let asking = ask(self, side_thread_question(&previous, question));
        let session = self.clone();
        detached(async move {
            let outcome = match asking.await {
                Ok(answer) if answer.trim().is_empty() => Err(t!("No answer came back.")),
                Ok(answer) => Ok(answer.trim().to_owned()),
                Err(error) => Err(error_message(&error)),
            };
            session.settle_aside(&id, outcome);
        })
    }

    fn settle_aside(self: &Rc<Self>, id: &str, outcome: std::result::Result<String, String>) {
        if let Some(exchange) = self.asides.borrow_mut().iter_mut().find(|exchange| exchange.id == id) {
            match outcome {
                Ok(answer) => exchange.answer = Some(answer),
                Err(failed) => exchange.failed = Some(failed),
            }
        }
        self.sink.head(self);
    }

    pub fn clear_asides(self: &Rc<Self>) {
        self.asides.borrow_mut().retain(|exchange| exchange.answer.is_none() && exchange.failed.is_none());
        self.sink.head(self);
    }

    pub fn add_directory(&self, raw_path: &str) {
        let trimmed = text::trim(raw_path);
        if trimmed.is_empty() {
            return;
        }
        let home = self.local_tools.as_ref().map(|tools| tools.home.as_str()).unwrap_or_default();
        let target = sys::resolve(&[&self.cwd(), &home_expanded(trimmed, home)]);
        if !sys::is_directory(&target) {
            self.add_notice(failure(t!("Couldn't find the folder to add · {target}", target = target)));
            return;
        }
        self.extra_directories.borrow_mut().insert(target.clone());
        self.append_context(&format!("<system-reminder>The user added an additional working directory for this session: {target}</system-reminder>"));
        self.add_notice(info(t!("Added a working folder · {target}", target = target)));
    }

    pub fn request_change_cwd(self: &Rc<Self>, directory: &str) {
        self.sink.request(self, LiveSessionRequest::ChangeCwd { directory: directory.to_owned() });
    }

    fn run_doctor(self: &Rc<Self>) {
        let Some(tools) = self.local_tools.clone().filter(|_| self.controller.definition.extras().is_some()) else {
            self.add_notice(info(t!("Diagnostics can't run in this session.")));
            return;
        };
        let session = self.clone();
        let environment = (tools.environment)();
        rt::spawn(async move {
            let environment = environment.await;
            let definition = &session.controller.definition;
            let kind = definition.kind().as_str();
            let executable = tools.resolve.as_ref().and_then(|resolve| resolve(kind, &environment)).unwrap_or_else(|| kind.to_owned());
            let Some(command) = definition.extras().map(|extras| extras.doctor_command(&executable)) else { return };
            let quoted = std::iter::once(&command.executable).chain(&command.args).map(|part| format!("'{}'", part.replace('\'', r"'\''")));
            let line = quoted.collect::<Vec<_>>().join(" ");
            session.add_notice(match (tools.open_terminal)(&line).await {
                Ok(()) => info(t!("Opened diagnostics in Terminal · {label}", label = command.label)),
                Err(error) => failure(t!("Couldn't open diagnostics · {error}", error = error_message(&error))),
            });
        });
    }

    pub fn resolve_mcp_approval(self: &Rc<Self>, request_id: &str, choice: McpApprovalChoice) -> Result<()> {
        let pending = self.controller.snapshot().pending;
        let Some(server) = pending.iter().find_map(|candidate| match &**candidate {
            PendingInteraction::McpApproval { request_id: id, server } if id == request_id => Some(server.clone()),
            _ => None,
        }) else {
            return Ok(());
        };
        if let Some(tools) = &self.local_tools {
            record_mcp_approval(&*self.controller.definition, &self.agent_roots(&tools.home), &server, choice)?;
        }
        let mut servers = vec![server.clone()];
        if choice == McpApprovalChoice::UseAll {
            servers.clear();
            for candidate in self.controller.snapshot().pending {
                if let PendingInteraction::McpApproval { request_id, server } = &*candidate {
                    servers.push(server.clone());
                    self.controller.resolve_pending(request_id);
                }
            }
        } else {
            self.controller.resolve_pending(request_id);
        }
        let text = match choice {
            McpApprovalChoice::UseAll => t!("Allowed all project MCP servers in this folder."),
            McpApprovalChoice::Use => t!("Allowed the project MCP server \"{server}\".", server = server),
            McpApprovalChoice::Reject => t!("Denied the project MCP server \"{server}\".", server = server),
        };
        let action = if choice == McpApprovalChoice::Reject { McpAction::Disable } else { McpAction::Enable };
        let session = self.clone();
        rt::spawn(async move {
            let live = session.apply_mcp_approval(&servers, action).await;
            let when = if live { t!("Applied to this session too.") } else { t!("Applies from the next session.") };
            session.add_notice(info(format!("{text} {when}")));
        });
        Ok(())
    }

    async fn apply_mcp_approval(&self, servers: &[String], action: McpAction) -> bool {
        for server in servers {
            if !matches!(self.controller.mcp_act(action, server, true).await, Ok(McpReach::Live)) {
                return false;
            }
        }
        !servers.is_empty()
    }

    pub fn toggle_fast_mode(&self, on: Option<bool>) {
        let options = self.extra_options();
        let fast = |text: &str| text.to_lowercase().contains("fast");
        let found = options.iter().find(|option| fast(&option.id) || fast(&option.label) || option.label.contains("빠른"));
        let Some(option) = found.filter(|option| option.choices.len() >= 2) else {
            self.add_notice(info(t!("This agent or model doesn't support fast mode.")));
            return;
        };
        let on_index = option.choices.iter().position(|choice| re!(r"(?i)^(on|true|enabled|1|fast)$").test(&choice.value)).unwrap_or(1);
        let off_index = usize::from(on_index == 0);
        let turn_on = on.unwrap_or(option.current != option.choices[on_index].value);
        let target = &option.choices[if turn_on { on_index } else { off_index }];
        if target.value == option.current {
            self.add_notice(info(t!("Fast mode is already {label}.", label = &target.label)));
            return;
        }
        self.set_option(&option.id, &target.value);
        self.add_notice(info(t!("Changed fast mode to {label}.", label = &target.label)));
    }

    fn export_conversation(&self, raw_path: &str) {
        let items = self.controller.snapshot().items;
        let Some(tools) = self.local_tools.as_ref().filter(|_| items.iter().any(|item| item.is_user())) else {
            self.add_notice(info(t!("No conversation to export.")));
            return;
        };
        self.add_notice(match self.write_export(raw_path, &tools.home, &items) {
            Ok(path) => info(t!("Exported the conversation · {path}", path = path)),
            Err(error) => failure(t!("Couldn't export the conversation · {error}", error = error_message(&error))),
        });
    }

    fn write_export(&self, raw_path: &str, home: &str, items: &[Rc<ConversationItem>]) -> Result<String> {
        let now = now_ms();
        let (title, cwd) = (self.title(), self.cwd());
        let custom = text::trim(raw_path);
        let path = if custom.is_empty() {
            let directory = sys::join(&[home, "Downloads"]);
            sys::mkdir_all(&directory)?;
            sys::join(&[&directory, &export_file_name(&title, now)])
        } else {
            let expanded = match custom.strip_prefix("~/") {
                Some(rest) => sys::join(&[home, rest]),
                None if custom == "~" => home.to_owned(),
                None => custom.to_owned(),
            };
            let path = if sys::is_absolute(&expanded) { expanded } else { sys::resolve(&[&cwd, &expanded]) };
            sys::mkdir_all(&sys::dirname(&path))?;
            path
        };
        sys::write_file(&path, conversation_markdown(&ConversationExportInput { title: &title, cwd: Some(&cwd), exported_at: now, items }))?;
        Ok(path)
    }

    pub fn fork(self: &Rc<Self>, before_item_id: Option<&str>) {
        if !self.has_conversation() {
            self.add_notice(info(t!("No conversation to fork.")));
            return;
        }
        self.sink.request(self, LiveSessionRequest::Fork { before_item_id: before_item_id.map(str::to_owned) });
    }

    pub fn rewind_points(&self, coded: &IndexSet<String>) -> Vec<RewindPoint> {
        let agent_rewinds = self.controller.fidelity(SessionFeature::FileRewind) == Fidelity::Native;
        let mut points = Vec::new();
        for item in &self.controller.snapshot().items {
            let ConversationContent::User { text } = &item.content else { continue };
            if item.parent_tool_use_id.is_some() || self.controller.is_app_turn(&item.id) {
                continue;
            }
            let first = text::trim(text).split('\n').next().unwrap_or_default();
            let label = if !first.is_empty() {
                text::slice(first, 0, 200).to_owned()
            } else if item.files.as_ref().is_some_and(|files| !files.is_empty()) {
                text::slice(&t!("Attached files"), 0, 200).to_owned()
            } else if item.image_count > 0 {
                text::slice(&t!("Image"), 0, 200).to_owned()
            } else {
                continue;
            };
            let code = coded.contains(&item.id) || (!item.is_carried() && agent_rewinds);
            points.push(RewindPoint { item_id: item.id.clone(), text: label, at: item.started_at, code });
        }
        points.reverse();
        points
    }

    fn agent_changes(&self, rewind: &FileRewind) -> Vec<RewindChange> {
        let mut roots = vec![self.cwd()];
        roots.extend(sys::real_path(&self.cwd()).ok());
        let listed = |list: &Option<Vec<String>>, file: &String| list.as_ref().is_some_and(|list| list.contains(file));
        let changes = rewind.files.iter().map(|file| {
            let inside = roots.iter().find_map(|root| file.strip_prefix(root.as_str())?.strip_prefix('/'));
            let status = if listed(&rewind.removed, file) {
                RewindStatus::Added
            } else if listed(&rewind.restored, file) {
                RewindStatus::Deleted
            } else {
                RewindStatus::Modified
            };
            RewindChange { path: inside.unwrap_or(file).to_owned(), status }
        });
        changes.collect()
    }

    pub fn agent_rewind_preview(self: &Rc<Self>, item_id: &str) -> LocalFuture<Option<AgentRewindPreview>> {
        let session = self.clone();
        let previewing = self.controller.agent_rewind(item_id, true);
        boxed(async move {
            let preview = previewing.await.ok().flatten().filter(|preview| preview.can_rewind)?;
            let counted = preview.insertions.is_some() || preview.deletions.is_some();
            let stat = counted.then(|| RewindStat { insertions: preview.insertions.unwrap_or_default(), deletions: preview.deletions.unwrap_or_default() });
            Some(AgentRewindPreview { changes: session.agent_changes(&preview), stat })
        })
    }

    pub fn agent_rewind(self: &Rc<Self>, item_id: &str) -> LocalFuture<Result<Vec<RewindChange>>> {
        let session = self.clone();
        let rewinding = self.controller.agent_rewind(item_id, false);
        boxed(async move {
            let Some(result) = rewinding.await? else { bail!("{}", t!("There's no code state to restore at this point.")) };
            if !result.can_rewind {
                bail!("{}", result.error.unwrap_or_else(|| t!("There's no code state to restore at this point.")));
            }
            Ok(session.agent_changes(&result))
        })
    }

    pub fn rewind_preview(&self, item_id: &str, changes: Option<Vec<RewindChange>>, stat: Option<RewindStat>) -> Result<RewindPreview> {
        let items = self.controller.snapshot().items;
        let mut rest = items.iter().filter(|item| item.parent_tool_use_id.is_none()).skip_while(|item| item.id != item_id).peekable();
        if rest.peek().is_none() {
            bail!("{}", tc!("live-session", "Couldn't find the point to rewind to."));
        }
        let turns = rest.filter(|item| item.is_user()).count() as i64;
        let plan = self.controller.branch_plan(Some(item_id))?;
        let stat = stat.filter(|_| changes.is_some());
        Ok(RewindPreview { turns, changes, stat, native: !matches!(plan, BranchPlan::Handoff { .. }) })
    }

    pub fn rewind_conversation(self: &Rc<Self>, item_id: &str) {
        self.sink.request(self, LiveSessionRequest::Rewind { item_id: item_id.to_owned() });
    }

    pub fn code_rewound(&self, changes: &[RewindChange]) {
        self.add_notice(info(if changes.is_empty() {
            t!("The code already matches that point.")
        } else {
            t!("Restored the code to that point · {changesCount, plural, one {# file} other {# files}}", changesCount = changes.len())
        }));
        if !changes.is_empty() {
            self.append_context(&code_rewind_context(changes.len()));
        }
    }

    pub fn adopt_handoff(&self, handoff: &ConversationHandoff) {
        self.append_context(&handoff.prompt);
        self.add_notice(info(handoff_notice(handoff)));
    }

    pub fn resumable_history(self: &Rc<Self>, excluding: IndexSet<String>) -> LocalFuture<Vec<SessionHistoryEntry>> {
        let session = self.clone();
        let listing = self.controller.list_sessions(&self.cwd());
        boxed(async move {
            let (listed, own) = (listing.await, session.session_id());
            let others = listed.into_iter().filter(|entry| !excluding.contains(&entry.session_id) && own.as_ref() != Some(&entry.session_id));
            others
                .map(|entry| SessionHistoryEntry {
                    session_id: entry.session_id,
                    title: entry.title.unwrap_or_default(),
                    cwd: entry.cwd.unwrap_or_else(|| session.cwd()),
                    agent: session.agent(),
                    updated_at: entry.updated_at,
                })
                .collect()
        })
    }

    pub fn add_notice(&self, notice: Notice) {
        self.controller.add_notice(notice);
    }

    fn pending(&self, request_id: &str) -> Option<Rc<PendingInteraction>> {
        self.controller.snapshot().pending.into_iter().find(|pending| pending.request_id() == request_id)
    }

    pub fn respond(&self, request_id: &str, answer: SessionPermissionAnswer) {
        let Some(pending) = self.pending(request_id) else { return };
        let Some(pending) = pending.permission() else { return };
        let decision = match &answer {
            SessionPermissionAnswer::Allow => allow(pending),
            SessionPermissionAnswer::Deny { .. } => Some(deny(pending)),
            SessionPermissionAnswer::Option { option_id } => choose(pending, option_id),
        };
        let Some(mut decision) = decision else { return };
        if let SessionPermissionAnswer::Deny { feedback: Some(given) } = &answer
            && let PermissionDecision::Selected { feedback, .. } = &mut decision
            && !text::trim(given).is_empty()
        {
            *feedback = Some(text::trim(given).to_owned());
        }
        self.controller.respond(request_id, decision);
    }

    pub fn answer(&self, request_id: &str, answer: SessionAnswer) -> Result<()> {
        let Some(pending) = self.pending(request_id) else { return Ok(()) };
        let PendingInteraction::Elicitation { elicitation, fields, .. } = &*pending else { return Ok(()) };
        if answer.action != ElicitationAction::Accept || elicitation.mode == ElicitationMode::Url {
            self.controller.answer(request_id, elicitation_answer(answer.action, None));
            return Ok(());
        }
        match elicitation_content(fields, &answer.values.unwrap_or_default()) {
            Err(invalid) => bail!("{}", t!("Fill in the \"{invalid}\" field.", invalid = invalid)),
            Ok(content) => self.controller.answer(request_id, elicitation_answer(ElicitationAction::Accept, Some(content))),
        }
        Ok(())
    }

    pub fn interrupt(&self) {
        self.controller.interrupt();
    }

    fn plan(&self, prompt: &str, images: Vec<ImageAttachment>) {
        let status = self.controller.status();
        let blank = prompt.is_empty() && images.is_empty();
        if !status.modes.iter().any(|mode| mode.id == SESSION_MODE.plan) {
            self.add_notice(info(t!("This agent has no plan mode.")));
        } else if status.permission_mode.as_deref() != Some(SESSION_MODE.plan) {
            self.set_permission_mode(SESSION_MODE.plan);
        } else if blank {
            self.add_notice(info(t!("Already in plan mode.")));
        }
        if !blank {
            self.send(prompt, images);
        }
    }

    pub fn set_permission_mode(&self, value: &str) {
        let current = self.controller.status().permission_mode;
        if value != SESSION_MODE.plan {
            self.mode_before_plan.replace(None);
        } else if current.as_deref() != Some(SESSION_MODE.plan) {
            self.mode_before_plan.replace(current);
        }
        self.controller.set_permission_mode(value);
    }

    pub fn previous_mode(&self) -> Option<String> {
        self.mode_before_plan.borrow().clone()
    }

    pub fn close(&self, options: SessionClose) -> LocalFuture<()> {
        self.controller.close(options)
    }

    pub fn terminate_now(&self) {
        self.controller.terminate_now();
    }

    pub fn close_blank(&self) -> LocalFuture<()> {
        self.controller.close_blank()
    }
}

impl Capped for LiveSession {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn is_running(&self) -> bool {
        LiveSession::is_running(self)
    }

    fn phase(&self) -> LiveSessionPhase {
        LiveSession::phase(self)
    }
}
