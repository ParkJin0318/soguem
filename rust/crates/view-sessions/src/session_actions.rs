use std::fmt::Display;
use std::future::Future;

use futures::future::LocalBoxFuture;
use shared_protocol::intents::*;
use shared_protocol::*;
use shared_session::{SessionRowAction, SessionSearchHit};
use ui_base::prelude::*;
use ui_base::shell;
use ui_kit::Action;

#[derive(Clone, PartialEq)]
pub enum Selection {
    Live { id: String },
    Past { hit: SessionSearchHit, archived: bool },
    Registry { row: ExternalSessionRow },
    Worktrees,
}

impl Selection {
    pub fn is_live(&self, live_id: &str) -> bool {
        matches!(self, Selection::Live { id } if id == live_id)
    }

    pub fn is_past(&self, session_id: &str) -> bool {
        matches!(self, Selection::Past { hit, .. } if hit.session_id == session_id)
    }

    pub fn is_registry(&self, key: &str) -> bool {
        matches!(self, Selection::Registry { row } if row.key == key)
    }

    pub fn unarchived(self) -> Self {
        match self {
            Selection::Past { hit, .. } => Selection::Past { hit, archived: false },
            other => other,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Confirmation {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub danger: bool,
    pub confirm: Action,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ArchiveTarget {
    Live(String),
    Session(String),
}

impl ArchiveTarget {
    pub fn id(&self) -> &str {
        match self {
            ArchiveTarget::Live(id) | ArchiveTarget::Session(id) => id,
        }
    }

    pub fn holds(&self, selection: &Selection) -> bool {
        match self {
            ArchiveTarget::Live(id) => selection.is_live(id),
            ArchiveTarget::Session(id) => selection.is_past(id),
        }
    }

    fn args(&self, discard_worktree: bool) -> SessionsArchiveArgs {
        let (id, session_id) = match self.clone() {
            ArchiveTarget::Live(id) => (Some(id), None),
            ArchiveTarget::Session(id) => (None, Some(id)),
        };
        SessionsArchiveArgs { id, session_id, discard_worktree: discard_worktree.then_some(true) }
    }
}

pub fn target_selection(target: &SessionRowTarget) -> Selection {
    match target {
        SessionRowTarget::Live { id } => Selection::Live { id: id.clone() },
        SessionRowTarget::Past { hit, archived } => Selection::Past { hit: hit.clone(), archived: *archived == Some(true) },
        SessionRowTarget::Registry { row } => Selection::Registry { row: row.clone() },
    }
}

pub fn selects(selection: Option<&Selection>, target: &SessionRowTarget) -> bool {
    selection.is_some_and(|selection| match target {
        SessionRowTarget::Live { id } => selection.is_live(id),
        SessionRowTarget::Past { hit, .. } => selection.is_past(&hit.session_id),
        SessionRowTarget::Registry { row } => selection.is_registry(&row.key),
    })
}

pub fn archive_group_message(title: &str, archivable: i64) -> String {
    if title.is_empty() {
        t!(
            "Archives {archivable, plural, one {# session} other {# sessions}} in the list. Pinned sessions stay as they are. Worktrees with uncommitted changes are kept, not deleted.",
            archivable = archivable
        )
    } else {
        t!(
            "Archives {archivable, plural, one {# session} other {# sessions}} in {title}. Pinned sessions stay as they are. Worktrees with uncommitted changes are kept, not deleted.",
            archivable = archivable,
            title = title
        )
    }
}

pub(crate) fn ask<I: Intent>(intents: Intents, args: I::Args, key: Option<&str>) -> LocalBoxFuture<'static, Result<I::Result>> {
    match key {
        Some(key) => intents.call_keyed(I::NAME, args, key),
        None => intents.call(I::NAME, args),
    }
}

pub(crate) fn put<T: PartialEq + 'static>(mut signal: Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

const WORKTREE_KEY: &str = "soguem.sessionWorktree";
const CONTINUE_KEY: &str = "soguem.sessionContinueLatest";

#[derive(Clone, Copy, PartialEq)]
pub struct SessionActions {
    intents: CopyValue<Intents>,
    scope: CopyValue<ScopeHandle>,
    selection: Signal<Option<Selection>>,
    error: Signal<Option<String>>,
    confirmation: Signal<Option<Confirmation>>,
    confirming: Signal<bool>,
    starting: Signal<bool>,
    worktree: StoredFlag,
    continue_latest: StoredFlag,
    renaming_key: Signal<Option<String>>,
}

pub fn use_session_actions() -> SessionActions {
    let current = use_intent();
    let mut intents = use_hook(|| CopyValue::new(current));
    if *intents.peek() != current {
        intents.set(current);
    }
    SessionActions {
        intents,
        scope: use_hook(|| CopyValue::new(ScopeHandle::current())),
        selection: use_signal(|| None),
        error: use_signal(|| None),
        confirmation: use_signal(|| None),
        confirming: use_signal(|| false),
        starting: use_signal(|| false),
        worktree: use_external_stored_flag(WORKTREE_KEY),
        continue_latest: use_external_stored_flag(CONTINUE_KEY),
        renaming_key: use_signal(|| None),
    }
}

impl SessionActions {
    pub fn selection(&self) -> Option<Selection> {
        self.selection.cloned()
    }

    pub fn set_selection(&self, selection: Option<Selection>) {
        put(self.selection, selection);
    }

    pub fn show(&self, selection: Option<Selection>) {
        self.set_selection(selection);
        navigate("session", None, NavOptions::default());
    }

    pub fn error(&self) -> Option<String> {
        self.error.cloned()
    }

    pub fn clear_error(&self) {
        put(self.error, None);
    }

    pub fn fail(&self, failure: impl Display) {
        put(self.error, Some(error_message(failure)));
    }

    pub fn confirmation(&self) -> Option<Confirmation> {
        self.confirmation.cloned()
    }

    pub fn confirming(&self) -> bool {
        (self.confirming)()
    }

    pub fn dismiss_confirmation(&self) {
        put(self.confirming, false);
    }

    pub fn starting(&self) -> bool {
        (self.starting)()
    }

    pub fn worktree(&self) -> bool {
        self.worktree.get()
    }

    pub fn toggle_worktree(&self) {
        self.worktree.toggle();
    }

    pub fn continue_latest(&self) -> bool {
        self.continue_latest.get()
    }

    pub fn toggle_continue_latest(&self) {
        self.continue_latest.toggle();
    }

    pub fn renaming_key(&self) -> Option<String> {
        self.renaming_key.cloned()
    }

    pub(crate) fn ask<I: Intent>(&self, args: I::Args, key: Option<&str>) -> LocalBoxFuture<'static, Result<I::Result>> {
        ask::<I>(*self.intents.peek(), args, key)
    }

    pub(crate) fn run(&self, future: impl Future<Output = ()> + 'static) {
        let scope = self.scope.peek().clone();
        scope.run(|| {
            spawn(future);
        });
    }

    pub(crate) fn settle<T: 'static>(self, reply: LocalBoxFuture<'static, Result<T>>, done: impl FnOnce(T) + 'static) {
        self.run(async move {
            match reply.await {
                Ok(value) => done(value),
                Err(error) => self.fail(error),
            }
        });
    }

    fn ask_confirmation(&self, title: String, message: String, confirm_label: String, danger: bool, confirm: impl FnMut() + 'static) {
        let scope = self.scope.peek().clone();
        let confirm = scope.run(|| Action::new(confirm));
        put(self.confirmation, Some(Confirmation { title, message, confirm_label, danger, confirm }));
        put(self.confirming, true);
    }

    fn drop_selection(&self, gone: impl Fn(&Selection) -> bool) {
        let gone = self.selection.peek().as_ref().is_some_and(gone);
        if gone {
            self.set_selection(None);
        }
    }

    pub fn start(self, directory: &str, in_worktree: bool, continue_existing: bool) {
        put(self.error, None);
        put(self.starting, true);
        let directory = directory.to_owned();
        let opened = if continue_existing && !in_worktree {
            let key = format!("sessions.continue:{directory}");
            self.ask::<SessionsContinue>(SessionsContinueArgs { directory }, Some(&key))
        } else {
            let key = format!("sessions.open:{directory}");
            self.ask::<SessionsOpen>(SessionsOpenArgs { directory, worktree: in_worktree.then_some(true) }, Some(&key))
        };
        self.run(async move {
            match opened.await {
                Ok(reply) => self.show(Some(Selection::Live { id: reply.id })),
                Err(error) => self.fail(error),
            }
            put(self.starting, false);
        });
    }

    pub fn choose_folder(self) {
        let Some(shell) = shell::bridge() else { return };
        let (worktree, continue_latest) = (self.worktree.get(), self.continue_latest.get());
        self.run(async move {
            match shell.choose_directory(None).await {
                Ok(Some(directory)) if !directory.is_empty() => self.start(&directory, worktree, continue_latest),
                Ok(_) => {}
                Err(error) => self.fail(error),
            }
        });
    }

    fn show_live(self, reply: LocalBoxFuture<'static, Result<SessionOpened>>) {
        self.settle(reply, move |SessionOpened { id }| self.show(Some(Selection::Live { id })));
    }

    pub fn resume_past(self, hit: &SessionSearchHit) {
        let Some(cwd) = hit.cwd.clone() else { return };
        let args = SessionsResumePastArgs { session_id: hit.session_id.clone(), cwd, title: Some(hit.title.clone()), agent: hit.agent };
        self.show_live(self.ask::<SessionsResumePast>(args, Some(&format!("sessions.resumePast:{}", hit.session_id))));
    }

    pub fn handoff_external(self, row: &ExternalSessionRow) {
        let key = row.key.clone();
        let run = move || {
            put(self.error, None);
            self.show_live(
                self.ask::<SessionsRegistryHandoff>(SessionsRegistryHandoffArgs { key: key.clone() }, Some(&format!("sessions.registry.handoff:{key}"))),
            );
        };
        match row.handoff_confirmation.clone() {
            Some(message) => self.ask_confirmation(t!("Bring into app"), message, t!("Bring in"), false, run),
            None => run(),
        }
    }

    pub fn close_external(self, row: &ExternalSessionRow) {
        let key = row.key.clone();
        let run = move || {
            put(self.error, None);
            let closed = self.ask::<SessionsRegistryClose>(SessionsRegistryCloseArgs { key: key.clone() }, Some(&format!("sessions.registry.close:{key}")));
            let key = key.clone();
            self.settle(closed, move |()| self.drop_selection(|selection| selection.is_registry(&key)));
        };
        match row.close_confirmation.clone() {
            Some(message) => self.ask_confirmation(t!("End external session"), message, t!("End"), true, run),
            None => run(),
        }
    }

    pub fn close_live(self, id: &str) {
        self.close_live_with(id.to_owned(), false);
    }

    fn close_live_with(self, id: String, discard: bool) {
        put(self.error, None);
        let args = SessionsCloseArgs { id: id.clone(), discard_worktree: discard.then_some(true) };
        let reply = self.ask::<SessionsClose>(args, Some(&format!("sessions.close:{id}")));
        self.settle(reply, move |reply| match reply {
            Some(SessionCloseConfirmation { confirmation }) => {
                self.ask_confirmation(t!("Delete worktree"), confirmation, t!("Delete and close"), true, move || self.close_live_with(id.clone(), true));
            }
            None => self.drop_selection(|selection| selection.is_live(&id)),
        });
    }

    pub fn archive(self, target: ArchiveTarget) {
        self.archive_with(target, false);
    }

    fn archive_with(self, target: ArchiveTarget, discard: bool) {
        put(self.error, None);
        let reply = self.ask::<SessionsArchive>(target.args(discard), Some(&format!("sessions.archive:{}", target.id())));
        self.settle(reply, move |reply| match reply {
            Some(SessionCloseConfirmation { confirmation }) => {
                self.ask_confirmation(t!("Archive session with changes"), confirmation, t!("Archive anyway"), true, move || {
                    self.archive_with(target.clone(), true)
                });
            }
            None => self.drop_selection(|selection| target.holds(selection)),
        });
    }

    pub fn unarchive(self, session_id: &str) {
        let session_id = session_id.to_owned();
        let reply = self.ask::<SessionsUnarchive>(SessionsUnarchiveArgs { session_id: session_id.clone() }, Some(&format!("sessions.unarchive:{session_id}")));
        self.settle(reply, move |()| {
            let current = self.selection.peek().clone();
            if let Some(selection) = current.filter(|selection| selection.is_past(&session_id)) {
                self.set_selection(Some(selection.unarchived()));
            }
        });
    }

    pub fn archive_group(self, group: &SessionListGroup) {
        let key = group.key.clone();
        self.ask_confirmation(t!("Archive all"), archive_group_message(&group.title, group.archivable), t!("Archive"), false, move || {
            let reply = self.ask::<SessionsArchiveGroup>(SessionsArchiveGroupArgs { group_key: key.clone() }, Some(&format!("sessions.archiveGroup:{key}")));
            self.settle(reply, |_| {});
        });
    }

    fn dismiss_dormant(self, session_id: String, discard: bool) {
        let args = SessionsDormantDismissArgs { session_id: session_id.clone(), discard_worktree: discard.then_some(true) };
        self.settle(self.ask::<SessionsDormantDismiss>(args, None), move |reply| match reply {
            Some(SessionCloseConfirmation { confirmation }) => {
                self.ask_confirmation(t!("Delete worktree"), confirmation, t!("Delete and close"), true, move || {
                    self.dismiss_dormant(session_id.clone(), true)
                });
            }
            None => self.drop_selection(|selection| selection.is_past(&session_id)),
        });
    }

    pub fn run_row_action(self, row: &SessionListRow, action: SessionRowAction) {
        match (action, &row.target) {
            (SessionRowAction::Handoff, SessionRowTarget::Registry { row }) => self.handoff_external(row),
            (SessionRowAction::Rename, _) => put(self.renaming_key, Some(row.key.clone())),
            (SessionRowAction::Pin | SessionRowAction::Unpin, _) => {
                if let Some(session_id) = row.session_id.clone() {
                    let args = SessionsPinArgs { session_id, pinned: action == SessionRowAction::Pin };
                    self.settle(self.ask::<SessionsPin>(args, None), |()| {});
                }
            }
            (SessionRowAction::MarkUnread, SessionRowTarget::Live { id }) => {
                self.settle(self.ask::<SessionsMarkUnread>(IDArgs { id: id.clone() }, None), |()| {});
            }
            (SessionRowAction::Fork, SessionRowTarget::Live { id }) => {
                self.settle(self.ask::<SessionFork>(SessionForkArgs { id: id.clone(), ..Default::default() }, None), |()| {});
            }
            (SessionRowAction::Reveal, _) => self.reveal(row.directory.as_deref()),
            (SessionRowAction::Archive, SessionRowTarget::Live { id }) => self.archive(ArchiveTarget::Live(id.clone())),
            (SessionRowAction::Archive, _) => {
                if let Some(session_id) = row.session_id.clone() {
                    self.archive(ArchiveTarget::Session(session_id));
                }
            }
            (SessionRowAction::Unarchive, _) => {
                if let Some(session_id) = &row.session_id {
                    self.unarchive(session_id);
                }
            }
            (SessionRowAction::Close, SessionRowTarget::Live { id }) => self.close_live(id),
            (SessionRowAction::Close, SessionRowTarget::Registry { row }) => self.close_external(row),
            (SessionRowAction::Close, SessionRowTarget::Past { hit, .. }) => self.dismiss_dormant(hit.session_id.clone(), false),
            (SessionRowAction::Handoff | SessionRowAction::MarkUnread | SessionRowAction::Fork, _) => {}
        }
    }

    fn reveal(&self, directory: Option<&str>) {
        let (Some(directory), Some(shell)) = (directory, shell::bridge()) else { return };
        if let Err(error) = shell.reveal_path(directory) {
            self.fail(error);
        }
    }

    pub fn finish_rename(self, row: &SessionListRow, title: Option<String>) {
        put(self.renaming_key, None);
        if let (Some(title), SessionRowTarget::Live { id }) = (title, &row.target) {
            self.settle(self.ask::<SessionRename>(SessionRenameArgs { id: id.clone(), title }, None), |()| {});
        }
    }
}
