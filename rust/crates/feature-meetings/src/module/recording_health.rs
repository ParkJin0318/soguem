use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::rt::{self, Unsubscribe};
use jskit::string_enum;

use crate::app::prompt_scheduler::{Clock, SetTimer, wall_clock};
use crate::ports::RecordingLevels;

pub const STALL_SECONDS: i64 = 5;
pub const SOUND_HOLD_SECONDS: i64 = 10;
const TICK_MS: i64 = 1000;

string_enum! {
    pub enum RecordingCondition { Ok = "ok", MicLost = "micLost", MicGaveUp = "micGaveUp", Interrupted = "interrupted" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingHealthState {
    pub condition: RecordingCondition,
    pub mic_active: bool,
    pub system_active: Option<bool>,
}

pub struct RecordingHealthInit {
    pub on_change: Rc<dyn Fn()>,
    pub now: Option<Clock>,
    pub every: Option<SetTimer>,
}

fn interval(callback: Rc<dyn Fn()>, ms: f64) -> Unsubscribe {
    let timer = rt::set_interval(ms as u64, move || callback());
    Rc::new(move || timer.clear())
}

pub struct RecordingHealthMonitor {
    on_change: Rc<dyn Fn()>,
    now: Clock,
    every: SetTimer,
    cancel_ticker: RefCell<Option<Unsubscribe>>,
    running: Cell<bool>,
    current: Cell<Option<RecordingHealthState>>,
    last_sample_at: Cell<i64>,
    last_tick_at: Cell<i64>,
    mic_heard_at: Cell<Option<i64>>,
    system_heard_at: Cell<Option<i64>>,
    measures_system: Cell<bool>,
    dead: Cell<bool>,
    gave_up: Cell<bool>,
}

impl RecordingHealthMonitor {
    pub fn new(init: RecordingHealthInit) -> Rc<Self> {
        Rc::new(RecordingHealthMonitor {
            on_change: init.on_change,
            now: init.now.unwrap_or_else(wall_clock),
            every: init.every.unwrap_or_else(|| Rc::new(interval)),
            cancel_ticker: RefCell::default(),
            running: Cell::default(),
            current: Cell::default(),
            last_sample_at: Cell::default(),
            last_tick_at: Cell::default(),
            mic_heard_at: Cell::default(),
            system_heard_at: Cell::default(),
            measures_system: Cell::default(),
            dead: Cell::default(),
            gave_up: Cell::default(),
        })
    }

    pub fn state(&self) -> Option<RecordingHealthState> {
        self.current.get()
    }

    pub fn start(self: &Rc<Self>) {
        self.cancel_ticker();
        let now = (self.now)();
        self.running.set(true);
        self.dead.set(false);
        self.gave_up.set(false);
        self.measures_system.set(false);
        self.mic_heard_at.set(None);
        self.system_heard_at.set(None);
        self.last_sample_at.set(now);
        self.last_tick_at.set(now);
        self.current.set(None);
        let own = Rc::downgrade(self);
        let ticker = (self.every)(
            Rc::new(move || {
                if let Some(own) = own.upgrade() {
                    own.tick();
                }
            }),
            TICK_MS as f64,
        );
        self.cancel_ticker.replace(Some(ticker));
        self.evaluate(now);
    }

    pub fn sample(&self, levels: RecordingLevels) {
        if !self.listening() {
            return;
        }
        let now = (self.now)();
        self.last_sample_at.set(now);
        self.gave_up.set(false);
        if levels.mic > 0.0 {
            self.mic_heard_at.set(Some(now));
        }
        if let Some(system) = levels.system {
            self.measures_system.set(true);
            if system > 0.0 {
                self.system_heard_at.set(Some(now));
            }
        }
        self.evaluate(now);
    }

    pub fn interrupted(&self) {
        if !self.listening() {
            return;
        }
        self.dead.set(true);
        self.cancel_ticker();
        self.evaluate((self.now)());
    }

    pub fn mic_gave_up(&self) {
        if !self.listening() {
            return;
        }
        self.gave_up.set(true);
        self.evaluate((self.now)());
    }

    pub fn retrying(&self) {
        if !self.listening() || !self.gave_up.get() {
            return;
        }
        self.gave_up.set(false);
        self.evaluate((self.now)());
    }

    pub fn tick(&self) {
        if !self.listening() {
            return;
        }
        let now = (self.now)();
        if now - self.last_tick_at.get() > TICK_MS * 3 {
            self.last_sample_at.set(now);
        }
        self.last_tick_at.set(now);
        self.evaluate(now);
    }

    pub fn stop(&self) {
        if !self.running.replace(false) {
            return;
        }
        self.cancel_ticker();
        self.current.set(None);
        (self.on_change)();
    }

    fn listening(&self) -> bool {
        self.running.get() && !self.dead.get()
    }

    fn cancel_ticker(&self) {
        let cancel = self.cancel_ticker.take();
        if let Some(cancel) = cancel {
            cancel();
        }
    }

    fn evaluate(&self, now: i64) {
        let heard = |at: &Cell<Option<i64>>| at.get().is_some_and(|at| now - at < SOUND_HOLD_SECONDS * 1000);
        let condition = if self.dead.get() {
            RecordingCondition::Interrupted
        } else if now - self.last_sample_at.get() < STALL_SECONDS * 1000 {
            RecordingCondition::Ok
        } else if self.gave_up.get() {
            RecordingCondition::MicGaveUp
        } else {
            RecordingCondition::MicLost
        };
        let next = RecordingHealthState {
            condition,
            mic_active: heard(&self.mic_heard_at),
            system_active: self.measures_system.get().then(|| heard(&self.system_heard_at)),
        };
        if self.current.replace(Some(next)) != Some(next) {
            (self.on_change)();
        }
    }
}
