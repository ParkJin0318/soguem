use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::rt::{Timer, set_interval};
use jskit::time::now_ms;
use shared_base::t;
use shared_protocol::{SessionAttentionState, SessionNotificationKind, SessionNotificationLevel, SessionNotificationLevels};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttentionNotice {
    pub kind: SessionNotificationKind,
    pub session_id: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone)]
pub struct AttentionRequest {
    pub kind: SessionNotificationKind,
    pub session_id: String,
    pub session_title: String,
    pub title: Option<String>,
    pub detail: Rc<dyn Fn() -> String>,
    pub summary: Option<Rc<dyn Fn() -> Option<String>>>,
    pub still_waiting: Option<Rc<dyn Fn() -> bool>>,
}

fn title_of(kind: SessionNotificationKind) -> String {
    match kind {
        SessionNotificationKind::Permission => t!("Permission request"),
        SessionNotificationKind::Question => t!("Question"),
        SessionNotificationKind::Idle => t!("Response done"),
    }
}

pub const FOCUS_LEASE_MS: i64 = 45_000;

#[derive(Clone)]
pub struct SessionAttentionInit {
    pub levels: Rc<dyn Fn() -> SessionNotificationLevels>,
    pub publish: Rc<dyn Fn(SessionAttentionState)>,
    pub notify: Rc<dyn Fn(AttentionNotice)>,
    pub retract: Option<Rc<dyn Fn(&str)>>,
    pub summary_wait_ms: Option<i64>,
    pub poll_ms: Option<u64>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

impl SessionAttentionInit {
    pub fn new(
        levels: impl Fn() -> SessionNotificationLevels + 'static,
        publish: impl Fn(SessionAttentionState) + 'static,
        notify: impl Fn(AttentionNotice) + 'static,
    ) -> Self {
        SessionAttentionInit {
            levels: Rc::new(levels),
            publish: Rc::new(publish),
            notify: Rc::new(notify),
            retract: None,
            summary_wait_ms: None,
            poll_ms: None,
            now: None,
        }
    }
}

pub struct SessionAttention {
    init: SessionAttentionInit,
    viewers: RefCell<IndexMap<String, String>>,
    focused_until: Cell<i64>,
    unseen: RefCell<IndexSet<String>>,
    waiting: RefCell<IndexMap<String, Timer>>,
}

impl SessionAttention {
    pub fn new(init: SessionAttentionInit) -> Rc<Self> {
        Rc::new(SessionAttention { init, viewers: RefCell::default(), focused_until: Cell::default(), unseen: RefCell::default(), waiting: RefCell::default() })
    }

    fn now(&self) -> i64 {
        self.init.now.as_ref().map_or_else(now_ms, |now| now())
    }

    pub fn state(&self) -> SessionAttentionState {
        SessionAttentionState { unseen: self.unseen.borrow().iter().cloned().collect() }
    }

    pub fn unseen(&self) -> IndexSet<String> {
        self.unseen.borrow().clone()
    }

    fn publish(&self) {
        (self.init.publish)(self.state());
    }

    fn retract(&self, session_id: &str) {
        if let Some(retract) = &self.init.retract {
            retract(session_id);
        }
    }

    pub fn view(&self, viewer: &str, session_id: Option<&str>) {
        match session_id {
            None => _ = self.viewers.borrow_mut().shift_remove(viewer),
            Some(id) => _ = self.viewers.borrow_mut().insert(viewer.to_owned(), id.to_owned()),
        }
        self.clear_watched();
    }

    pub fn focus(&self, focused: bool) {
        self.focused_until.set(if focused { self.now() + FOCUS_LEASE_MS } else { 0 });
        self.clear_watched();
    }

    pub fn watched(&self, session_id: &str) -> bool {
        self.now() < self.focused_until.get() && self.viewers.borrow().values().any(|viewed| viewed == session_id)
    }

    pub fn mark_unread(&self, session_id: &str) {
        if self.unseen.borrow_mut().insert(session_id.to_owned()) {
            self.publish();
        }
    }

    pub fn raise(self: &Rc<Self>, request: AttentionRequest) {
        let level = (self.init.levels)().get(request.kind);
        if level == SessionNotificationLevel::Off || self.watched(&request.session_id) {
            return;
        }
        self.cancel(&request.session_id);
        self.mark_unread(&request.session_id);
        if level != SessionNotificationLevel::Banner {
            return;
        }
        let Some(summary) = request.summary.clone() else {
            self.send(&request, &(request.detail)());
            return;
        };
        let session_id = request.session_id.clone();
        let started_at = now_ms();
        let summary_wait_ms = self.init.summary_wait_ms.unwrap_or(5_000);
        let attention = self.clone();
        let check = move || {
            if request.still_waiting.as_ref().is_some_and(|waiting| !waiting()) {
                return true;
            }
            if let Some(text) = summary() {
                attention.send(&request, &text);
                return true;
            }
            if now_ms() - started_at < summary_wait_ms {
                return false;
            }
            attention.send(&request, &(request.detail)());
            true
        };
        if check() {
            return;
        }
        let own: Rc<RefCell<Option<Timer>>> = Rc::default();
        let timer = set_interval(self.init.poll_ms.unwrap_or(250), {
            let (attention, own, session_id) = (self.clone(), own.clone(), session_id.clone());
            move || {
                if !check() {
                    return;
                }
                attention.waiting.borrow_mut().shift_remove(&session_id);
                if let Some(timer) = own.take() {
                    timer.clear();
                }
            }
        });
        own.replace(Some(timer.clone()));
        self.waiting.borrow_mut().insert(session_id, timer);
    }

    fn send(&self, request: &AttentionRequest, body: &str) {
        if self.watched(&request.session_id) {
            return;
        }
        (self.init.notify)(AttentionNotice {
            kind: request.kind,
            session_id: request.session_id.clone(),
            title: request.title.clone().unwrap_or_else(|| title_of(request.kind)),
            body: format!("{} — {body}", request.session_title),
        });
    }

    pub fn cancel(&self, session_id: &str) {
        let timer = self.waiting.borrow_mut().shift_remove(session_id);
        if let Some(timer) = timer {
            timer.clear();
        }
    }

    pub fn retain(&self, session_ids: &IndexSet<String>) {
        let waiting: Vec<String> = self.waiting.borrow().keys().filter(|id| !session_ids.contains(*id)).cloned().collect();
        for session_id in waiting {
            self.cancel(&session_id);
        }
        self.drop_unseen(|session_id| !session_ids.contains(session_id), false);
    }

    pub fn shutdown(&self) {
        let waiting = self.waiting.take();
        for timer in waiting.values() {
            timer.clear();
        }
    }

    fn clear_watched(&self) {
        self.drop_unseen(|session_id| self.watched(session_id), true);
    }

    fn drop_unseen(&self, seen: impl Fn(&str) -> bool, cancel: bool) {
        let mut changed = false;
        for session_id in self.unseen() {
            if !seen(&session_id) {
                continue;
            }
            self.unseen.borrow_mut().shift_remove(&session_id);
            if cancel {
                self.cancel(&session_id);
            }
            self.retract(&session_id);
            changed = true;
        }
        if changed {
            self.publish();
        }
    }
}
