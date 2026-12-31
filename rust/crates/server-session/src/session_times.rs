use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexSet;
use jskit::time::now_ms;
use shared_session::LiveSessionPhase;

const BYTES_PER_SESSION: u64 = 3 * 1024 * 1024 * 1024;

pub fn default_session_cap() -> usize {
    (total_memory() / BYTES_PER_SESSION).max(6) as usize
}

fn total_memory() -> u64 {
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(pages).unwrap_or(0) * u64::try_from(size).unwrap_or(0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionActivity {
    pub created_at: Option<i64>,
    pub active_at: Option<i64>,
}

type Signature = (std::mem::Discriminant<LiveSessionPhase>, i64);

pub struct SessionTimes {
    now: Rc<dyn Fn() -> i64>,
    signature: RefCell<HashMap<String, Signature>>,
    active_at: RefCell<HashMap<String, i64>>,
    turn_at: RefCell<HashMap<String, i64>>,
    created_at: RefCell<HashMap<String, i64>>,
}

impl Default for SessionTimes {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionTimes {
    pub fn new() -> Self {
        Self::with_clock(now_ms)
    }

    pub fn with_clock(now: impl Fn() -> i64 + 'static) -> Self {
        Self { now: Rc::new(now), signature: RefCell::default(), active_at: RefCell::default(), turn_at: RefCell::default(), created_at: RefCell::default() }
    }

    pub fn launched(&self, id: &str) {
        let at = (self.now)();
        for record in [&self.active_at, &self.turn_at, &self.created_at] {
            record.borrow_mut().insert(id.to_owned(), at);
        }
    }

    pub fn inherit(&self, from_id: &str, to_id: &str) {
        for record in [&self.created_at, &self.turn_at] {
            let mut record = record.borrow_mut();
            if let Some(at) = record.get(from_id).copied() {
                record.insert(to_id.to_owned(), at);
            }
        }
    }

    pub fn note(&self, id: &str, phase: LiveSessionPhase, item_count: i64, turn_started_at: Option<i64>) -> bool {
        if let Some(at) = turn_started_at {
            let mut turns = self.turn_at.borrow_mut();
            if at > turns.get(id).copied().unwrap_or(0) {
                turns.insert(id.to_owned(), at);
            }
        }
        let signature = (std::mem::discriminant(&phase), item_count);
        if self.signature.borrow_mut().insert(id.to_owned(), signature) == Some(signature) {
            return false;
        }
        self.active_at.borrow_mut().insert(id.to_owned(), (self.now)());
        true
    }

    pub fn activity(&self, id: &str) -> SessionActivity {
        SessionActivity { created_at: self.created_at.borrow().get(id).copied(), active_at: self.turn_at.borrow().get(id).copied() }
    }

    pub fn last_active_at(&self, id: &str) -> i64 {
        self.active_at.borrow().get(id).copied().unwrap_or(0)
    }

    pub fn retain(&self, ids: &IndexSet<String>) {
        self.signature.borrow_mut().retain(|id, _| ids.contains(id));
        for record in [&self.active_at, &self.turn_at, &self.created_at] {
            record.borrow_mut().retain(|id, _| ids.contains(id));
        }
    }
}

pub trait Capped {
    fn id(&self) -> String;
    fn is_running(&self) -> bool;
    fn phase(&self) -> LiveSessionPhase;
}

pub fn sessions_over_cap<S: Capped>(sessions: &[Rc<S>], keep: &Rc<S>, cap: usize, times: &SessionTimes, held: impl Fn(&Rc<S>) -> bool) -> Vec<Rc<S>> {
    let running: Vec<&Rc<S>> = sessions.iter().filter(|session| session.is_running()).collect();
    let excess = running.len().saturating_sub(cap);
    if excess == 0 {
        return Vec::new();
    }
    let mut idle: Vec<Rc<S>> = running
        .into_iter()
        .filter(|session| !Rc::ptr_eq(session, keep) && matches!(session.phase(), LiveSessionPhase::Ready) && !held(session))
        .cloned()
        .collect();
    idle.sort_by_key(|session| times.last_active_at(&session.id()));
    idle.truncate(excess);
    idle
}
