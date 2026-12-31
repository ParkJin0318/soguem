use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::rt::Unsubscribe;

use crate::app::prompt_scheduler::{Clock, SetTimer, timeout, wall_clock};

const LEVEL_INTERVAL_MS: i64 = 50;

pub struct LevelThrottleInit {
    pub emit: Rc<dyn Fn(f64)>,
    pub now: Option<Clock>,
    pub set_timer: Option<SetTimer>,
}

pub struct LevelThrottle {
    emit: Rc<dyn Fn(f64)>,
    now: Clock,
    set_timer: SetTimer,
    last_at: Cell<Option<i64>>,
    held: Cell<Option<f64>>,
    cancel_timer: RefCell<Option<Unsubscribe>>,
}

impl LevelThrottle {
    pub fn new(init: LevelThrottleInit) -> Rc<Self> {
        Rc::new(LevelThrottle {
            emit: init.emit,
            now: init.now.unwrap_or_else(wall_clock),
            set_timer: init.set_timer.unwrap_or_else(|| Rc::new(timeout)),
            last_at: Cell::default(),
            held: Cell::default(),
            cancel_timer: RefCell::default(),
        })
    }

    pub fn push(self: &Rc<Self>, level: f64) {
        let now = (self.now)();
        let elapsed = self.last_at.get().map_or(LEVEL_INTERVAL_MS, |last_at| now - last_at);
        let held = self.held.get();
        if elapsed >= LEVEL_INTERVAL_MS && held.is_none() {
            self.last_at.set(Some(now));
            (self.emit)(level);
            return;
        }
        self.held.set(Some(held.unwrap_or(0.0).max(level)));
        if self.cancel_timer.borrow().is_some() {
            return;
        }
        let own = Rc::downgrade(self);
        let flush = Rc::new(move || {
            if let Some(own) = own.upgrade() {
                own.flush();
            }
        });
        let cancel = (self.set_timer)(flush, (LEVEL_INTERVAL_MS - elapsed).max(0) as f64);
        self.cancel_timer.replace(Some(cancel));
    }

    fn flush(&self) {
        self.cancel_timer.take();
        let Some(level) = self.held.take() else { return };
        self.last_at.set(Some((self.now)()));
        (self.emit)(level);
    }

    pub fn stop(&self) {
        let cancel = self.cancel_timer.take();
        if let Some(cancel) = cancel {
            cancel();
        }
        self.held.take();
        self.last_at.take();
    }
}
