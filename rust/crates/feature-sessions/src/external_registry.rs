use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::future::Future;
use std::rc::Rc;

use agent_drivers::{AgyExternalSession, live_agy_sessions};
use indexmap::IndexSet;
use jskit::rt::{self, LocalFuture, Timer, boxed};
use jskit::{Result, bail};
use server_engine::{
    ClassifyInput, ClaudeSessionRegistry, ClaudeSessionSoguem, close_confirmation, handoff_confirmation, parent_pid, primary_action, signal_until_exit,
};
use shared_base::{error_message, t};
use shared_protocol::{ExternalSessionOrigin, ExternalSessionRow, ExternalSessionStatus, RegistryState, RegistryViewer};
use shared_session::{AgentKind, ClaudeSessionAction, ClaudeSessionOrigin, ClaudeSessionRecord, ClaudeSessionRow, ClaudeSessionStatus};

#[derive(Clone)]
pub struct ExternalRegistrySeams {
    pub home: String,
    pub app_pid: i64,
    pub poll_interval_ms: u64,
    pub claude_records: Rc<dyn Fn(&str) -> Vec<ClaudeSessionRecord>>,
    pub agy_sessions: Rc<dyn Fn(&str, &HashSet<String>) -> Vec<AgyExternalSession>>,
    pub parent_pid: Rc<dyn Fn(i64) -> Option<i64>>,
    pub terminate_pid: Rc<dyn Fn(i64, bool) -> LocalFuture<bool>>,
}

pub fn live_external_registry_seams(home: &str) -> ExternalRegistrySeams {
    ExternalRegistrySeams {
        home: home.to_owned(),
        app_pid: std::process::id().into(),
        poll_interval_ms: 3_000,
        claude_records: Rc::new(ClaudeSessionRegistry::live_records),
        agy_sessions: Rc::new(live_agy_sessions),
        parent_pid: Rc::new(parent_pid),
        terminate_pid: Rc::new(|pid, busy| boxed(signal_until_exit(pid, busy))),
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExternalRegistryContext {
    pub live_pids: IndexSet<i64>,
    pub live_session_ids: HashSet<String>,
}

pub struct ExternalSessionRegistry {
    seams: ExternalRegistrySeams,
    context: Box<dyn Fn() -> ExternalRegistryContext>,
    on_change: Box<dyn Fn()>,
    rows: RefCell<Vec<ExternalSessionRow>>,
    pending_key: RefCell<Option<String>>,
    error_message: RefCell<Option<String>>,
    viewers: RefCell<IndexSet<RegistryViewer>>,
    timer: Cell<Option<Timer>>,
    polling: Cell<bool>,
}

fn claude_row(origin: ExternalSessionOrigin, row: &ClaudeSessionRow) -> ExternalSessionRow {
    let record = &row.record;
    ExternalSessionRow {
        key: format!("claude:{}", record.pid),
        agent: AgentKind::Claude,
        session_id: record.session_id.clone(),
        pid: Some(record.pid),
        origin,
        display_name: row.display_name.clone(),
        cwd: record.cwd.clone(),
        directory_label: row.directory_label.clone(),
        status: record.status.map(|status| match status {
            ClaudeSessionStatus::Busy => ExternalSessionStatus::Busy,
            ClaudeSessionStatus::Idle => ExternalSessionStatus::Idle,
        }),
        started_at: record.started_at,
        can_handoff: primary_action(row) == ClaudeSessionAction::Handoff && !record.cwd.is_empty(),
        handoff_confirmation: handoff_confirmation(row),
        can_close: true,
        close_confirmation: close_confirmation(row),
    }
}

fn agy_row(session: AgyExternalSession, home: &str) -> ExternalSessionRow {
    let AgyExternalSession { session_id, title, cwd, busy, modified_at } = session;
    ExternalSessionRow {
        key: format!("agy:{session_id}"),
        agent: AgentKind::Agy,
        session_id,
        pid: None,
        origin: ExternalSessionOrigin::External,
        directory_label: ClaudeSessionSoguem::directory_label(&cwd, home),
        cwd,
        status: Some(if busy { ExternalSessionStatus::Busy } else { ExternalSessionStatus::Idle }),
        started_at: (modified_at > 0).then_some(modified_at),
        can_handoff: true,
        handoff_confirmation: Some(t!(
            "This brings the Antigravity session ({title}) into the app. If it's running in an external terminal, it's safer to stop it first and then continue.",
            title = title.as_str()
        )),
        display_name: title,
        can_close: false,
        close_confirmation: None,
    }
}

impl ExternalSessionRegistry {
    pub fn new(seams: ExternalRegistrySeams, context: impl Fn() -> ExternalRegistryContext + 'static, on_change: impl Fn() + 'static) -> Rc<Self> {
        Rc::new(ExternalSessionRegistry {
            seams,
            context: Box::new(context),
            on_change: Box::new(on_change),
            rows: RefCell::default(),
            pending_key: RefCell::default(),
            error_message: RefCell::default(),
            viewers: RefCell::default(),
            timer: Cell::default(),
            polling: Cell::default(),
        })
    }

    pub fn is_polling(&self) -> bool {
        self.polling.get()
    }

    pub fn state(&self) -> RegistryState {
        RegistryState { rows: self.rows.borrow().clone(), pending_key: self.pending_key.borrow().clone(), error_message: self.error_message.borrow().clone() }
    }

    pub fn external_rows(&self) -> Vec<ExternalSessionRow> {
        self.rows.borrow().iter().filter(|row| row.origin == ExternalSessionOrigin::External).cloned().collect()
    }

    pub fn watch(self: &Rc<Self>, viewer: RegistryViewer, on: bool) {
        let watched = {
            let mut viewers = self.viewers.borrow_mut();
            if on {
                viewers.insert(viewer);
            } else {
                viewers.shift_remove(&viewer);
            }
            !viewers.is_empty()
        };
        if watched { self.start_polling() } else { self.stop() }
    }

    fn start_polling(self: &Rc<Self>) {
        if self.is_polling() {
            return;
        }
        self.refresh();
        let registry = Rc::downgrade(self);
        self.polling.set(true);
        self.timer.set(Some(rt::set_interval(self.seams.poll_interval_ms, move || {
            if let Some(registry) = registry.upgrade() {
                registry.refresh();
            }
        })));
    }

    pub fn stop(&self) {
        self.polling.set(false);
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
    }

    pub fn refresh(&self) {
        let ExternalRegistrySeams { home, app_pid, .. } = &self.seams;
        let ExternalRegistryContext { live_pids, live_session_ids } = (self.context)();
        let records = (self.seams.claude_records)(home);
        let ppid_by_pid = records.iter().filter_map(|record| Some((record.pid, (self.seams.parent_pid)(record.pid)?))).collect();
        let groups = ClaudeSessionSoguem::classify(ClassifyInput { records, app_pid: *app_pid, ppid_by_pid, home: home.clone(), live_pids: Some(live_pids) });
        let mut rows = Vec::new();
        for group in &groups {
            let origin = match group.origin {
                ClaudeSessionOrigin::TabOwned => continue,
                ClaudeSessionOrigin::External => ExternalSessionOrigin::External,
                ClaudeSessionOrigin::AppHeadless => ExternalSessionOrigin::AppHeadless,
            };
            let outside = group.rows.iter().filter(|row| !live_session_ids.contains(&row.record.session_id));
            rows.extend(outside.map(|row| claude_row(origin, row)));
        }
        rows.extend((self.seams.agy_sessions)(home, &live_session_ids).into_iter().map(|session| agy_row(session, home)));
        self.rows.replace(rows);
        (self.on_change)();
    }

    pub fn dismiss_error(&self) {
        if self.error_message.take().is_some() {
            (self.on_change)();
        }
    }

    fn row(&self, key: &str) -> Option<ExternalSessionRow> {
        self.rows.borrow().iter().find(|row| row.key == key).cloned()
    }

    fn free(&self) -> Result<()> {
        if self.pending_key.borrow().is_some() {
            bail!("{}", t!("Another external session action is in progress."));
        }
        Ok(())
    }

    async fn acting<T>(&self, key: &str, action: impl Future<Output = Result<T>>) -> Result<T> {
        self.pending_key.replace(Some(key.to_owned()));
        self.error_message.take();
        (self.on_change)();
        let outcome = action.await;
        if let Err(error) = &outcome {
            self.error_message.replace(Some(error_message(error)));
            (self.on_change)();
        }
        self.pending_key.take();
        (self.on_change)();
        outcome
    }

    pub async fn handoff<F>(&self, key: &str, opener: impl FnOnce(ExternalSessionRow) -> F) -> Result<String>
    where
        F: Future<Output = Result<String>>,
    {
        self.free()?;
        let Some(row) = self.row(key) else {
            bail!("{}", t!("Couldn't find that external session. It may have already ended."));
        };
        if !row.can_handoff {
            bail!("{}", t!("This session can't be brought into the app."));
        }
        self.acting(key, async {
            if let Some(pid) = row.pid
                && !(self.seams.terminate_pid)(pid, row.status == Some(ExternalSessionStatus::Busy)).await
            {
                bail!("{}", t!("Stopped the handoff because the original session process didn't exit."));
            }
            let id = opener(row).await?;
            self.refresh();
            Ok(id)
        })
        .await
    }

    pub async fn close(&self, key: &str) -> Result<()> {
        self.free()?;
        let Some(row) = self.row(key) else { return Ok(()) };
        let Some(pid) = row.pid.filter(|_| row.can_close) else {
            bail!("{}", t!("This external session's process can't be ended directly."));
        };
        self.acting(key, async {
            if !(self.seams.terminate_pid)(pid, row.status == Some(ExternalSessionStatus::Busy)).await {
                bail!("{}", t!("Couldn't end the process."));
            }
            self.refresh();
            Ok(())
        })
        .await
    }
}
