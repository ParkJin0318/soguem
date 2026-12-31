use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::rt::{self, Unsubscribe};
use jskit::time::now_ms;
use shared_content::{CalendarSchedule, occurrence_id};

use super::meeting_prompt_window::{PromptWindow, due, next_boundary};
use crate::scheduled_meeting::ScheduledMeeting;

const CALENDAR_STALE_SECONDS: i64 = 600;

const MAX_SLEEP_SECONDS: i64 = 60;

pub type Clock = Rc<dyn Fn() -> i64>;

pub type SetTimer = Rc<dyn Fn(Rc<dyn Fn()>, f64) -> Unsubscribe>;

pub(crate) fn wall_clock() -> Clock {
    Rc::new(now_ms)
}

pub(crate) fn timeout(callback: Rc<dyn Fn()>, ms: f64) -> Unsubscribe {
    let timer = rt::set_timeout(ms as u64, move || callback());
    Rc::new(move || timer.clear())
}

pub struct PromptSchedulerInit {
    pub schedule: Rc<dyn Fn() -> Option<Rc<CalendarSchedule>>>,
    pub window: Option<Rc<dyn Fn() -> Option<PromptWindow>>>,
    pub refresh: Rc<dyn Fn()>,
    pub offer: Rc<dyn Fn(Option<ScheduledMeeting>)>,
    pub now: Option<Clock>,
    pub set_timer: Option<SetTimer>,
}

#[derive(Default)]
struct Seen {
    schedule: Option<Rc<CalendarSchedule>>,
    window: Option<Option<PromptWindow>>,
}

pub struct MeetingPromptScheduler {
    schedule: Rc<dyn Fn() -> Option<Rc<CalendarSchedule>>>,
    window: Option<Rc<dyn Fn() -> Option<PromptWindow>>>,
    refresh: Rc<dyn Fn()>,
    offer: Rc<dyn Fn(Option<ScheduledMeeting>)>,
    now: Clock,
    set_timer: SetTimer,
    cancel_timer: RefCell<Option<Unsubscribe>>,
    started: Cell<bool>,
    seen: RefCell<Seen>,
}

impl MeetingPromptScheduler {
    pub fn new(init: PromptSchedulerInit) -> Rc<Self> {
        Rc::new(MeetingPromptScheduler {
            schedule: init.schedule,
            window: init.window,
            refresh: init.refresh,
            offer: init.offer,
            now: init.now.unwrap_or_else(wall_clock),
            set_timer: init.set_timer.unwrap_or_else(|| Rc::new(|callback, seconds| timeout(callback, seconds * 1000.0))),
            cancel_timer: RefCell::default(),
            started: Cell::default(),
            seen: RefCell::default(),
        })
    }

    pub fn start(self: &Rc<Self>) {
        if !self.started.replace(true) {
            self.evaluate();
        }
    }

    pub fn stop(&self) {
        self.started.set(false);
        self.clear_timer();
    }

    pub fn inputs_may_have_changed(self: &Rc<Self>) {
        if !self.started.get() || (self.same_schedule() && self.window() == self.seen.borrow().window) {
            return;
        }
        self.evaluate();
    }

    fn same_schedule(&self) -> bool {
        match (&(self.schedule)(), &self.seen.borrow().schedule) {
            (Some(current), Some(seen)) => Rc::ptr_eq(current, seen),
            (current, seen) => current.is_none() && seen.is_none(),
        }
    }

    fn window(&self) -> Option<Option<PromptWindow>> {
        self.window.as_ref().map(|window| window())
    }

    fn clear_timer(&self) {
        let cancel = self.cancel_timer.take();
        if let Some(cancel) = cancel {
            cancel();
        }
    }

    fn wake(self: &Rc<Self>) {
        (self.refresh)();
        self.evaluate();
    }

    fn evaluate(self: &Rc<Self>) {
        if !self.started.get() {
            return;
        }
        self.clear_timer();
        let now = (self.now)();
        let schedule = (self.schedule)();
        let window = self.window();
        self.seen.replace(Seen { schedule: schedule.clone(), window });
        if window == Some(None) {
            (self.offer)(None);
            return;
        }
        let window = window.flatten();
        let occurrence = schedule.as_ref().and_then(|schedule| due(schedule, now, window));
        (self.offer)(occurrence.map(|occurrence| ScheduledMeeting { id: occurrence_id(&occurrence), title: occurrence.title }));

        let refresh_at = now + CALENDAR_STALE_SECONDS * 1000;
        let boundary = schedule.as_ref().and_then(|schedule| next_boundary(schedule, now, window));
        let wake_at = boundary.unwrap_or(refresh_at).min(refresh_at).min(now + MAX_SLEEP_SECONDS * 1000);
        let delay = (wake_at - now).max(0) as f64 / 1000.0;
        let own = Rc::downgrade(self);
        let wake = Rc::new(move || {
            if let Some(own) = own.upgrade() {
                own.wake();
            }
        });
        self.cancel_timer.replace(Some((self.set_timer)(wake, delay)));
    }
}
