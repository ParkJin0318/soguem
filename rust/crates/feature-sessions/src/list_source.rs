use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::Result;
use jskit::time::{self, now_ms};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, LocalStore, current_branch, main_repository_root, sys};
use server_session::{LiveSession, SessionEngine, session_indicator};
use shared_base::{t, tc};
use shared_protocol::{ExternalSessionRow, ExternalSessionStatus, SessionListRow, SessionListState, SessionListViewPatch, SessionRowTarget};
use shared_session::{
    DEFAULT_SESSION_LIST_VIEW, LiveSessionPhase, SessionGrouping, SessionListView, SessionRowAction, SessionRowIndicator, SessionSort, SessionStatusFilter,
    TerminalLaunchTargetKind, agent_label, phase_display_name, running_background_count,
};
use zodlite::{Schema, enumeration, literal, object, shape};

use crate::{ListEntry, LiveSessionTabRecord, SessionListInput, SessionListStateKind, SessionWorktrees, TabRecords, build_session_list};

static SESSION_LIST_VIEW: LazyLock<Schema> = LazyLock::new(|| {
    let view = DEFAULT_SESSION_LIST_VIEW;
    object(shape! {
        "id": literal("default"),
        "groupBy": enumeration(SessionGrouping::ALL).catch(view.group_by.as_str()),
        "sortBy": enumeration(SessionSort::ALL).catch(view.sort_by.as_str()),
        "status": enumeration(SessionStatusFilter::ALL).catch(view.status.as_str()),
    })
});

#[derive(Serialize, Deserialize)]
struct StoredView {
    id: String,
    #[serde(flatten)]
    view: SessionListView,
}

const DIRECTORY_FACTS_TTL_MS: i64 = 2_000;

fn epoch(iso: Option<&str>) -> Option<f64> {
    iso.map(|iso| time::parse(iso).map_or(f64::NAN, |ms| ms as f64))
}

pub struct SessionListSourceInit {
    pub store: Rc<LocalStore>,
    pub engine: Rc<SessionEngine>,
    pub records: Rc<TabRecords>,
    pub worktrees: Rc<SessionWorktrees>,
    pub elsewhere: Rc<dyn Fn() -> Vec<ExternalSessionRow>>,
    pub standing_record: Rc<dyn Fn(&str) -> Option<String>>,
}

#[derive(Clone)]
struct DirectoryFacts {
    at: i64,
    folder: String,
    branch: Option<String>,
}

pub struct SessionListSource {
    init: SessionListSourceInit,
    view: Cell<SessionListView>,
    directory_facts: RefCell<IndexMap<String, DirectoryFacts>>,
}

impl SessionListSource {
    pub fn new(init: SessionListSourceInit) -> Result<Rc<Self>> {
        let stored: Option<StoredView> = init.store.fetch(EntityKind::SessionListView, "default", &SESSION_LIST_VIEW)?;
        let view = Cell::new(stored.map_or(DEFAULT_SESSION_LIST_VIEW, |stored| stored.view));
        Ok(Rc::new(SessionListSource { init, view, directory_facts: RefCell::default() }))
    }

    pub fn state(&self) -> SessionListState {
        let entries = self.entries();
        let built = build_session_list(SessionListInput { entries: &entries, view: self.view.get(), home: &self.init.engine.home, now: now_ms() });
        let elsewhere: Vec<_> = (self.init.elsewhere)().into_iter().map(elsewhere_row).collect();
        if elsewhere.is_empty() { built } else { SessionListState { elsewhere: Some(elsewhere), ..built } }
    }

    pub fn set_view(&self, view: Option<SessionListViewPatch>, reset: bool) -> Result<()> {
        let current = self.view.get();
        let next = match view {
            _ if reset => DEFAULT_SESSION_LIST_VIEW,
            None => current,
            Some(patch) => SessionListView {
                group_by: patch.group_by.unwrap_or(current.group_by),
                sort_by: patch.sort_by.unwrap_or(current.sort_by),
                status: patch.status.unwrap_or(current.status),
            },
        };
        self.view.set(next);
        self.init.store.upsert(EntityKind::SessionListView, &StoredView { id: "default".to_owned(), view: next })
    }

    pub fn forget_facts(&self) {
        self.directory_facts.borrow_mut().clear();
    }

    pub fn entries(&self) -> Vec<ListEntry> {
        let records = &self.init.records;
        let live = self.init.engine.all_sessions().into_iter().map(|session| self.live_entry(&session));
        let dormant = records.dormant_rows().into_iter().map(|record| self.past_entry(record, false));
        let archived = records.archived_rows().into_iter().map(|record| self.past_entry(record, true));
        live.chain(dormant).chain(archived).collect()
    }

    fn live_entry(&self, session: &Rc<LiveSession>) -> ListEntry {
        let SessionListSourceInit { engine, records, .. } = &self.init;
        let directory = session.launch_target.directory.clone();
        let facts = self.facts_of(&directory);
        let phase = session.phase();
        let model = session.model();
        let background_running = running_background_count(&model);
        let session_id = (self.init.standing_record)(&session.id).or_else(|| session.session_id());
        let indicator = session_indicator(session.start_error().as_deref(), phase, &model);
        let state = match indicator {
            SessionRowIndicator::Failed | SessionRowIndicator::Ended => SessionListStateKind::Done,
            SessionRowIndicator::None => SessionListStateKind::Review,
            SessionRowIndicator::NeedsInput => SessionListStateKind::NeedsInput,
            SessionRowIndicator::Working => SessionListStateKind::Working,
        };
        let activity = engine.activity(&session.id);
        let created_at = session_id
            .as_deref()
            .and_then(|id| epoch(records.created_at(id).as_deref()))
            .or(activity.created_at.map(|at| at as f64))
            .unwrap_or_else(|| now_ms() as f64);
        let pinned_at = session_id.as_deref().and_then(|id| epoch(records.pinned_at(id).as_deref()));
        let outstanding = engine.outstanding(session);
        let waiting = indicator == SessionRowIndicator::None && outstanding > 0;
        let parent_key = self.parent_key(session.worker_of().as_deref());
        let status_label = if phase == LiveSessionPhase::Working {
            phase_display_name(phase)
        } else if background_running > 0 {
            t!("{backgroundRunning, plural, one {# background task} other {# background tasks}}", backgroundRunning = background_running)
        } else if outstanding > 0 {
            t!("{outstanding, plural, one {# delegated task} other {# delegated tasks}} in progress", outstanding = outstanding)
        } else {
            phase_display_name(phase)
        };
        let recorded = session_id.as_deref().is_some_and(|id| records.is_saved(id));
        let mut actions = vec![SessionRowAction::Rename];
        if recorded {
            let pin = if pinned_at.is_some() { SessionRowAction::Unpin } else { SessionRowAction::Pin };
            actions.extend([pin, SessionRowAction::MarkUnread, SessionRowAction::Fork]);
        }
        actions.push(SessionRowAction::Reveal);
        if recorded {
            actions.push(SessionRowAction::Archive);
        }
        actions.push(SessionRowAction::Close);
        ListEntry {
            key: format!("live:{}", session.id),
            target: SessionRowTarget::Live { id: session.id.clone() },
            session_id,
            title: session.title(),
            folder: Some(facts.folder),
            branch: facts.branch,
            worktree: session.launch_target.kind == TerminalLaunchTargetKind::Worktree,
            state: if waiting { SessionListStateKind::Working } else { state },
            indicator: if waiting { SessionRowIndicator::Working } else { indicator },
            status_label,
            badge: model.pending.len() as i64,
            live_id: Some(session.id.clone()),
            archived: false,
            pinned_at,
            created_at,
            active_at: activity.active_at.map_or(created_at, |at| at as f64),
            actions,
            directory: Some(directory),
            agent_label: parent_key.is_some().then(|| agent_label(session.agent())),
            parent_key,
        }
    }

    fn parent_key(&self, reference: Option<&str>) -> Option<String> {
        let reference = reference.filter(|reference| !reference.is_empty())?;
        let live = self.init.engine.all_sessions().into_iter().find(|session| session.id == reference || session.session_id().as_deref() == Some(reference));
        Some(live.map_or_else(|| format!("past:{reference}"), |live| format!("live:{}", live.id)))
    }

    fn past_entry(&self, record: LiveSessionTabRecord, archived: bool) -> ListEntry {
        let facts = record.cwd.as_deref().map(|cwd| self.facts_of(cwd));
        let active_at = epoch(record.updated_at.as_deref()).unwrap_or(0.0);
        let pinned_at = if archived { None } else { epoch(record.pinned_at.as_deref()) };
        let parent_key = self.parent_key(record.parent.as_deref());
        let at = if archived { &record.archived_at } else { &record.updated_at };
        let (folder, branch) = facts.map_or((None, None), |facts| (Some(facts.folder), facts.branch));
        ListEntry {
            key: format!("past:{}", record.id),
            target: SessionRowTarget::Past { hit: self.init.records.hit(&record, at.as_deref()), archived: archived.then_some(true) },
            session_id: Some(record.id),
            title: record.title.unwrap_or_else(|| t!("Session")),
            folder,
            branch,
            worktree: record.cwd.as_deref().is_some_and(|cwd| self.init.worktrees.owning(cwd).is_some()),
            state: SessionListStateKind::Done,
            indicator: SessionRowIndicator::None,
            status_label: if archived { t!("Archived") } else { t!("Dormant") },
            badge: 0,
            live_id: None,
            archived,
            pinned_at,
            created_at: epoch(record.created_at.as_deref()).unwrap_or(active_at),
            active_at,
            actions: if archived {
                vec![SessionRowAction::Reveal, SessionRowAction::Unarchive]
            } else {
                let pin = if pinned_at.is_some() { SessionRowAction::Unpin } else { SessionRowAction::Pin };
                vec![pin, SessionRowAction::Reveal, SessionRowAction::Archive, SessionRowAction::Close]
            },
            directory: record.cwd,
            agent_label: record.agent.filter(|_| parent_key.is_some()).map(agent_label),
            parent_key,
        }
    }

    fn facts_of(&self, directory: &str) -> DirectoryFacts {
        let at = now_ms();
        if let Some(known) = self.directory_facts.borrow().get(directory).filter(|known| at - known.at < DIRECTORY_FACTS_TTL_MS) {
            return known.clone();
        }
        let branch = current_branch(directory);
        let folder = self
            .init
            .worktrees
            .owning(directory)
            .map(|worktree| worktree.repo_root)
            .or_else(|| main_repository_root(directory))
            .unwrap_or_else(|| directory.to_owned());
        let facts = DirectoryFacts { at, folder: sys::real_path(&folder).unwrap_or(folder), branch };
        self.directory_facts.borrow_mut().insert(directory.to_owned(), facts.clone());
        facts
    }
}

fn elsewhere_row(row: ExternalSessionRow) -> SessionListRow {
    let busy = row.status == Some(ExternalSessionStatus::Busy);
    let mut actions = Vec::new();
    actions.extend(row.can_handoff.then_some(SessionRowAction::Handoff));
    actions.extend((!row.cwd.is_empty()).then_some(SessionRowAction::Reveal));
    actions.extend(row.can_close.then_some(SessionRowAction::Close));
    let agent = agent_label(row.agent);
    let meta = [agent.as_str(), row.directory_label.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    SessionListRow {
        key: format!("registry:{}", row.key),
        title: row.display_name.clone(),
        session_id: Some(row.session_id.clone()),
        meta: Some(meta),
        branch: None,
        worktree: None,
        indicator: if busy { SessionRowIndicator::Working } else { SessionRowIndicator::None },
        status_label: if busy { tc!("sessions", "Running elsewhere") } else { t!("Idle elsewhere") },
        badge: 0,
        live_id: None,
        archived: None,
        actions,
        directory: Some(row.cwd.clone()).filter(|cwd| !cwd.is_empty()),
        parent_key: None,
        target: SessionRowTarget::Registry { row },
    }
}
