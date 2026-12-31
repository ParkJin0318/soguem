use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::LazyLock;

use futures::future::join_all;
use indexmap::IndexMap;
use jskit::intl::Collator;
use jskit::{Result, bail, rt, time};
use server_data::current_branch;
use server_session::LiveSession;
use shared_base::{error_message, last_path_component, t};
use shared_protocol::{
    SessionCloseConfirmation, SessionCloseReply, SessionRowTarget, SessionWorktreeGroup, SessionWorktreeList, SessionWorktreeOwner, SessionWorktreeOwnerState,
    SessionWorktreeRow, SessionsWorktreesCleanupReply,
};

use crate::{SessionWorktree, SessionWorktrees, TabRecords, inside_directory};

#[derive(Clone, Default)]
pub struct WorktreeUser {
    pub session: Option<Rc<LiveSession>>,
    pub session_id: Option<String>,
}

impl WorktreeUser {
    pub fn tab(session: &Rc<LiveSession>) -> Self {
        WorktreeUser { session: Some(session.clone()), session_id: None }
    }

    pub fn record(session_id: &str) -> Self {
        WorktreeUser { session: None, session_id: Some(session_id.to_owned()) }
    }

    fn is_tab(&self, session: &Rc<LiveSession>) -> bool {
        self.session.as_ref().is_some_and(|own| Rc::ptr_eq(own, session))
    }
}

pub struct TabWorktreesInit {
    pub all: Rc<SessionWorktrees>,
    pub tabs: Rc<dyn Fn() -> Vec<Rc<LiveSession>>>,
    pub records: Rc<TabRecords>,
    pub notice: Rc<dyn Fn(String)>,
    pub removed: Rc<dyn Fn()>,
}

pub struct TabWorktrees {
    pub all: Rc<SessionWorktrees>,
    init: TabWorktreesInit,
    opening: RefCell<Vec<String>>,
    swept: Cell<bool>,
}

struct Opening<'a> {
    directory: &'a str,
    opening: &'a RefCell<Vec<String>>,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut opening = self.opening.borrow_mut();
        if let Some(index) = opening.iter().position(|directory| directory == self.directory) {
            opening.remove(index);
        }
    }
}

struct OwnedRow {
    repo_root: String,
    row: SessionWorktreeRow,
}

static TITLE_ORDER: LazyLock<Collator> = LazyLock::new(|| Collator::new(Some("ko"), false));

impl TabWorktrees {
    pub fn new(init: TabWorktreesInit) -> Rc<Self> {
        Rc::new(TabWorktrees { all: init.all.clone(), init, opening: RefCell::default(), swept: Cell::new(false) })
    }

    pub fn in_use(&self, worktree: &SessionWorktree, except: &WorktreeUser) -> bool {
        let within = |directory: &str| inside_directory(directory, &worktree.id);
        (self.init.tabs)().iter().any(|session| !except.is_tab(session) && within(&session.launch_target.directory))
            || self.init.records.dormant_rows().iter().any(|record| Some(&record.id) != except.session_id.as_ref() && record.cwd.as_deref().is_some_and(within))
            || self.opening.borrow().iter().any(|directory| within(directory))
    }

    pub fn open_in(&self, path: &str) -> Option<String> {
        let within = |directory: &str| inside_directory(directory, path);
        let open = (self.init.tabs)().iter().any(|session| within(&session.launch_target.directory))
            || self.opening.borrow().iter().any(|directory| within(directory));
        open.then(|| t!("An open session is using it. Archive or close the session to delete it."))
    }

    pub async fn while_opening<T>(&self, directory: &str, body: impl Future<Output = T>) -> T {
        self.opening.borrow_mut().push(directory.to_owned());
        let _opening = Opening { directory, opening: &self.opening };
        body.await
    }

    pub async fn unsaved_if_last(&self, directory: &str, except: &WorktreeUser) -> Option<String> {
        let worktree = self.all.owning(directory)?;
        if self.in_use(&worktree, except) {
            return None;
        }
        self.all.unsaved(&worktree).await
    }

    pub async fn release(&self, directory: &str, discard: bool) {
        let nobody = WorktreeUser::default();
        let Some(worktree) = self.all.owning(directory).filter(|worktree| !self.in_use(worktree, &nobody)) else { return };
        if !discard {
            if let Some(unsaved) = self.all.unsaved(&worktree).await {
                (self.init.notice)(t!("{unsaved} Left it in place: {id}", unsaved = unsaved, id = worktree.id));
                return;
            }
            if self.in_use(&worktree, &nobody) {
                return;
            }
        }
        if let Err(error) = self.all.remove(&worktree).await {
            (self.init.notice)(t!("Couldn't delete the worktree: {error}", error = error_message(error)));
        }
    }

    pub fn sweep_once(self: &Rc<Self>) {
        if self.swept.replace(true) {
            return;
        }
        let this = self.clone();
        rt::spawn(async move { this.all.sweep(|worktree| this.in_use(worktree, &WorktreeUser::default())).await });
    }

    fn owner_of(&self, worktree: &SessionWorktree) -> Option<SessionWorktreeOwner> {
        let records = &self.init.records;
        let inside = |directory: &str| inside_directory(directory, &worktree.id);
        if let Some(tab) = (self.init.tabs)().iter().find(|session| inside(&session.launch_target.directory)) {
            return Some(SessionWorktreeOwner {
                title: tab.title(),
                state: SessionWorktreeOwnerState::Open,
                target: SessionRowTarget::Live { id: tab.id.clone() },
            });
        }
        if let Some(dormant) = records.dormant_rows().into_iter().find(|record| record.cwd.as_deref().is_some_and(inside)) {
            let hit = records.hit(&dormant, dormant.updated_at.as_deref());
            return Some(SessionWorktreeOwner {
                title: dormant.title.unwrap_or_else(|| t!("Session")),
                state: SessionWorktreeOwnerState::Dormant,
                target: SessionRowTarget::Past { hit, archived: None },
            });
        }
        let archived = records.archived_rows().into_iter().find(|record| record.cwd.as_deref().is_some_and(inside))?;
        let hit = records.hit(&archived, archived.archived_at.as_deref());
        Some(SessionWorktreeOwner {
            title: archived.title.unwrap_or_else(|| t!("Session")),
            state: SessionWorktreeOwnerState::Archived,
            target: SessionRowTarget::Past { hit, archived: Some(true) },
        })
    }

    async fn row_of(&self, worktree: SessionWorktree) -> OwnedRow {
        let owner = self.owner_of(&worktree);
        let unsaved = self.all.unsaved(&worktree).await;
        let row = SessionWorktreeRow {
            branch: current_branch(&worktree.id),
            owner,
            unsaved,
            locked: self.open_in(&worktree.id),
            created_at: worktree.created_at.as_deref().and_then(time::parse),
            path: worktree.id,
        };
        OwnedRow { repo_root: worktree.repo_root, row }
    }

    pub async fn list(&self) -> SessionWorktreeList {
        let mut rows = join_all(self.all.list().into_iter().map(|worktree| self.row_of(worktree))).await;
        rows.sort_by_key(|owned| std::cmp::Reverse(owned.row.created_at.unwrap_or(0)));
        let removable = rows.iter().filter(|owned| owned.row.locked.is_none()).count() as i64;
        let dirty = rows.iter().filter(|owned| owned.row.locked.is_none() && owned.row.unsaved.is_some()).count() as i64;
        let mut groups: IndexMap<String, SessionWorktreeGroup> = IndexMap::new();
        for OwnedRow { repo_root, row } in rows {
            let group = groups.entry(repo_root).or_insert_with_key(|root| SessionWorktreeGroup {
                title: last_path_component(root).to_owned(),
                directory: root.clone(),
                worktrees: Vec::new(),
            });
            group.worktrees.push(row);
        }
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by(|left, right| TITLE_ORDER.compare(&left.title, &right.title));
        SessionWorktreeList { groups, removable, dirty }
    }

    pub async fn remove(&self, path: &str, discard: bool) -> Result<SessionCloseReply> {
        let Some(worktree) = self.all.list().into_iter().find(|candidate| candidate.id == path) else {
            bail!("{}", t!("Couldn't find the worktree. It may already be deleted."));
        };
        if let Some(locked) = self.open_in(&worktree.id) {
            bail!("{locked}");
        }
        if !discard && let Some(unsaved) = self.all.unsaved(&worktree).await {
            return Ok(confirmation(t!("{unsaved} Deleting it discards those too.", unsaved = unsaved)));
        }
        if let Some(reopened) = self.open_in(&worktree.id) {
            bail!("{reopened}");
        }
        self.all.remove(&worktree).await?;
        (self.init.removed)();
        Ok(None)
    }

    pub async fn cleanup(&self, include_dirty: bool) -> SessionsWorktreesCleanupReply {
        let mut reply = SessionsWorktreesCleanupReply { removed: 0, kept: 0 };
        for worktree in self.all.list() {
            if self.open_in(&worktree.id).is_some() {
                continue;
            }
            if !include_dirty && self.all.unsaved(&worktree).await.is_some() {
                reply.kept += 1;
                continue;
            }
            if self.open_in(&worktree.id).is_some() {
                continue;
            }
            match self.all.remove(&worktree).await {
                Ok(()) => reply.removed += 1,
                Err(_) => reply.kept += 1,
            }
        }
        (self.init.removed)();
        reply
    }
}

pub(crate) fn confirmation(text: String) -> SessionCloseReply {
    Some(SessionCloseConfirmation { confirmation: text })
}
