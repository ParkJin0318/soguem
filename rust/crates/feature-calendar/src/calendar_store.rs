use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures::future::{OptionFuture, join};
use httpkit::FetchError;
use jskit::rt::{Deferred, DomError, LocalFuture, caught, spawn};
use jskit::{Error, Result, time};
use shared_base::t;
use shared_content::CalendarSchedule;

use crate::calendar_feed_service::CalendarFeedError;

pub const STALE_INTERVAL_MS: i64 = 600_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CalendarState {
    #[default]
    Idle,
    Loading,
    Loaded,
    Failed {
        message: String,
    },
    Unconfigured,
}

pub trait CalendarFeeding {
    fn schedule(&self) -> LocalFuture<Result<CalendarSchedule>>;
}

pub struct CalendarStore {
    me: Weak<CalendarStore>,
    state: RefCell<CalendarState>,
    holidays: RefCell<Option<Rc<CalendarSchedule>>>,
    last_schedule: RefCell<Option<Rc<CalendarSchedule>>>,
    loaded_at: Cell<Option<i64>>,
    running: RefCell<Option<Deferred<()>>>,
    revision: Cell<i64>,
    on_change: Box<dyn Fn()>,
}

impl CalendarStore {
    pub fn new(on_change: impl Fn() + 'static) -> Rc<Self> {
        Rc::new_cyclic(|me| CalendarStore {
            me: me.clone(),
            state: RefCell::default(),
            holidays: RefCell::default(),
            last_schedule: RefCell::default(),
            loaded_at: Cell::default(),
            running: RefCell::default(),
            revision: Cell::default(),
            on_change: Box::new(on_change),
        })
    }

    pub fn state(&self) -> CalendarState {
        self.state.borrow().clone()
    }

    pub fn holidays(&self) -> Option<Rc<CalendarSchedule>> {
        self.holidays.borrow().clone()
    }

    pub fn last_schedule(&self) -> Option<Rc<CalendarSchedule>> {
        self.last_schedule.borrow().clone()
    }

    pub fn revision(&self) -> i64 {
        self.revision.get()
    }

    pub fn has_loaded(&self) -> bool {
        *self.state.borrow() != CalendarState::Idle
    }

    pub fn load(&self, feed: Option<Rc<dyn CalendarFeeding>>, holiday_feed: Option<Rc<dyn CalendarFeeding>>, force: bool, now: i64) -> Deferred<()> {
        let Some(feed) = feed else {
            self.running.take();
            if self.last_schedule.take().is_some() {
                self.revision.set(self.revision.get() + 1);
            }
            self.set(CalendarState::Unconfigured);
            return Deferred::resolved(());
        };
        if force {
            self.running.take();
        }
        if let Some(running) = self.running.borrow().clone() {
            return running;
        }
        let fresh = self.loaded_at.get().is_some_and(|at| now - at < STALE_INTERVAL_MS);
        if !force && fresh && *self.state.borrow() == CalendarState::Loaded {
            return Deferred::resolved(());
        }

        let task = Deferred::new();
        self.running.replace(Some(task.clone()));
        self.set(CalendarState::Loading);
        let holidays = OptionFuture::from(holiday_feed.map(|holidays| caught(holidays.schedule())));
        let answers = join(caught(feed.schedule()), holidays);
        let (me, running) = (self.me.clone(), task.clone());
        spawn(async move {
            let (schedule, holidays) = answers.await;
            if let Some(store) = me.upgrade() {
                store.finish(&running, schedule.flatten(), holidays.and_then(|holidays| holidays.flatten().ok()));
            }
            running.resolve(());
        });
        task
    }

    fn finish(&self, task: &Deferred<()>, schedule: Result<CalendarSchedule>, holidays: Option<CalendarSchedule>) {
        if !self.running.borrow().as_ref().is_some_and(|running| running.same(task)) {
            return;
        }
        self.running.take();
        match schedule {
            Ok(schedule) => {
                self.holidays.replace(holidays.map(Rc::new));
                self.last_schedule.replace(Some(Rc::new(schedule)));
                self.revision.set(self.revision.get() + 1);
                self.loaded_at.set(Some(time::now_ms()));
                self.set(CalendarState::Loaded);
            }
            Err(error) => {
                self.loaded_at.set(None);
                self.set(CalendarState::Failed { message: message(&error) });
            }
        }
    }

    fn set(&self, state: CalendarState) {
        self.state.replace(state);
        (self.on_change)();
    }
}

fn message(error: &Error) -> String {
    match error.downcast_ref::<CalendarFeedError>() {
        Some(CalendarFeedError::Http { status }) => t!("Couldn't load events. (HTTP {status})", status = *status),
        Some(CalendarFeedError::BadFeed) => t!("The response wasn't an ICS feed. Check the address in Settings."),
        None => t!("Couldn't load events. {reason}", reason = reason(error)),
    }
}

fn reason(error: &Error) -> String {
    if error.downcast_ref::<DomError>().is_some_and(|error| matches!(error.name, "TimeoutError" | "AbortError")) {
        return t!("The request timed out.");
    }
    if error.downcast_ref::<FetchError>().and_then(|error| error.code).is_some_and(|code| code.contains("CERT")) {
        return t!("Couldn't verify the server certificate.");
    }
    t!("Couldn't connect to the network.")
}
