use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{LocalFuture, Timer, set_interval};
use jskit::time::now_ms;
use shared_session::QUIT_CONTINUATION;

#[derive(Clone, Copy, Debug)]
pub struct QuitResume {
    pub prompt: &'static str,
    pub within_ms: i64,
    pub limit: usize,
}

impl QuitResume {
    pub fn display(&self) -> String {
        QUIT_CONTINUATION.display()
    }
}

pub const QUIT_RESUME: QuitResume = QuitResume { prompt: QUIT_CONTINUATION.prompt, within_ms: 24 * 60 * 60 * 1000, limit: 4 };

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomaticPrompt {
    pub prompt: String,
    pub display: String,
}

pub type ResumeTurn = Rc<dyn Fn(AutomaticPrompt) -> LocalFuture<Result<()>>>;

#[derive(Clone)]
pub struct InterruptedTurn {
    pub at: i64,
    pub resume: ResumeTurn,
    pub dismiss: Rc<dyn Fn()>,
}

#[derive(Clone, Default)]
pub struct PickedInterrupted {
    pub resume: Vec<InterruptedTurn>,
    pub dismiss: Vec<InterruptedTurn>,
}

pub fn pick_interrupted(turns: &[InterruptedTurn], now: i64) -> PickedInterrupted {
    let mut ordered = turns.to_vec();
    ordered.sort_by_key(|turn| std::cmp::Reverse(turn.at));
    let mut picked = PickedInterrupted::default();
    for turn in ordered {
        if now - turn.at <= QUIT_RESUME.within_ms && picked.resume.len() < QUIT_RESUME.limit {
            picked.resume.push(turn);
        } else {
            picked.dismiss.push(turn);
        }
    }
    picked
}

pub trait SleepWatchTarget {
    fn id(&self) -> String;
    fn turn_started_at(&self) -> Option<i64>;
    fn revision(&self) -> i64;
    fn waiting(&self) -> bool;
    fn continue_after_sleep(&self);
}

#[derive(Clone)]
pub struct SleepWatchInit {
    pub sessions: Rc<dyn Fn() -> Vec<Rc<dyn SleepWatchTarget>>>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub tick_ms: Option<i64>,
    pub gap_ms: Option<i64>,
    pub grace_ms: Option<i64>,
}

impl SleepWatchInit {
    pub fn new(sessions: impl Fn() -> Vec<Rc<dyn SleepWatchTarget>> + 'static) -> Self {
        SleepWatchInit { sessions: Rc::new(sessions), now: None, tick_ms: None, gap_ms: None, grace_ms: None }
    }
}

struct Mark {
    woke_at: i64,
    revision: i64,
}

pub struct SleepWatch {
    init: SleepWatchInit,
    timer: RefCell<Option<Timer>>,
    last_tick: Cell<Option<i64>>,
    marks: RefCell<IndexMap<String, Mark>>,
    last_continued: RefCell<IndexMap<String, i64>>,
}

impl SleepWatch {
    pub fn new(init: SleepWatchInit) -> Rc<Self> {
        Rc::new(SleepWatch { init, timer: RefCell::default(), last_tick: Cell::default(), marks: RefCell::default(), last_continued: RefCell::default() })
    }

    fn now(&self) -> i64 {
        self.init.now.as_ref().map_or_else(now_ms, |now| now())
    }

    fn tick_ms(&self) -> i64 {
        self.init.tick_ms.unwrap_or(5_000)
    }

    pub fn start(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        self.last_tick.set(Some(self.now()));
        let weak = Rc::downgrade(self);
        let timer = set_interval(self.tick_ms() as u64, move || {
            if let Some(watch) = weak.upgrade() {
                watch.tick();
            }
        });
        self.timer.replace(Some(timer));
    }

    pub fn stop(&self) {
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
    }

    pub fn tick(&self) {
        self.tick_at(self.now());
    }

    pub fn tick_at(&self, at: i64) {
        let previous = self.last_tick.replace(Some(at));
        if let Some(previous) = previous.filter(|previous| at - previous > self.init.gap_ms.unwrap_or(30_000)) {
            self.woke(previous, at);
        }
        self.settle(at);
    }

    fn woke(&self, last_tick: i64, woke_at: i64) {
        let latest_sleep = last_tick + self.tick_ms();
        for session in (self.init.sessions)() {
            if session.turn_started_at().is_some_and(|started_at| started_at <= latest_sleep) {
                let mark = Mark { woke_at, revision: session.revision() };
                self.marks.borrow_mut().insert(session.id(), mark);
            }
        }
    }

    fn settle(&self, at: i64) {
        if self.marks.borrow().is_empty() {
            return;
        }
        let sessions = (self.init.sessions)();
        let grace = self.init.grace_ms.unwrap_or(60_000);
        let due: Vec<(String, i64)> =
            self.marks.borrow().iter().filter(|(_, mark)| at - mark.woke_at >= grace).map(|(id, mark)| (id.clone(), mark.revision)).collect();
        for (id, revision) in due {
            self.marks.borrow_mut().shift_remove(&id);
            let Some(session) = sessions.iter().rfind(|session| session.id() == id) else { continue };
            if session.turn_started_at().is_none() || session.revision() != revision || session.waiting() {
                continue;
            }
            if self.last_continued.borrow().get(&id).is_some_and(|last| at - last < 60_000) {
                continue;
            }
            self.last_continued.borrow_mut().insert(id, at);
            session.continue_after_sleep();
        }
    }
}
