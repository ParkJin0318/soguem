use std::rc::{Rc, Weak};

use jskit::rt::{Deferred, LocalFuture, ready, within};
use jskit::{Result, bail, err, time};
use server_host::{AppHost, AppModule, BaseServices, CalendarSeam, Parts};
use server_session::{SESSION_ENGINE, SessionExtensionHost, attach_pack};
use shared_content::{CalendarSchedule, TimeZoneID, WallClockInput, add_days, current_time_zone, date_from, start_of_day, wall_clock};
use shared_protocol::{CalendarWeekArgs, CalendarWeekValue, LoadArgs, intents, topics};
use soguem_tools::{APP_OPERATIONS, AppCalendarEvents, CalendarEventsArgs};
use zodlite::{number, object, shape, string};

use crate::calendar_feed_service::CalendarFeedService;
use crate::calendar_store::{CalendarFeeding, CalendarStore};
use crate::presentation::{AppCalendarInput, CalendarWeekInput, app_calendar_events, calendar_value, calendar_week_value};

pub const CALENDAR_PACK: &str = "soguem-calendar";
pub const CALENDAR_MODULE: &str = "calendar";

const CLI_FRESHNESS_WAIT_MS: u64 = 15_000;

#[derive(Clone, Default)]
pub struct CalendarPart {
    pub calendar_feed: Option<Rc<CalendarFeedService>>,
    pub holiday_feed: Option<Rc<CalendarFeedService>>,
}

#[derive(Clone, Default)]
pub struct CalendarOptions {
    pub now: Option<Rc<dyn Fn() -> i64>>,
    pub time_zone: Option<TimeZoneID>,
}

pub struct CalendarModule {
    host: Weak<AppHost>,
    calendar: Rc<CalendarStore>,
    now: Rc<dyn Fn() -> i64>,
    time_zone: Option<TimeZoneID>,
}

fn day_start(text: &str, zone: &str) -> Result<i64> {
    let mut parts = text.split('-').map(|part| part.parse().unwrap_or(0));
    let mut part = || parts.next().unwrap_or(0);
    let (year, month, day) = (part(), part(), part());
    let date = date_from(WallClockInput { year, month, day, ..WallClockInput::default() }, zone);
    let back = wall_clock(date, zone);
    if (back.year, back.month, back.day) != (year, month, day) {
        bail!("없는 날짜입니다: {text}");
    }
    Ok(date)
}

pub fn install(host: &Rc<AppHost>, options: CalendarOptions) -> Result<Rc<CalendarModule>> {
    let module = Rc::new_cyclic(|me: &Weak<CalendarModule>| {
        let changed = me.clone();
        CalendarModule {
            host: Rc::downgrade(host),
            calendar: CalendarStore::new(move || {
                if let Some(module) = changed.upgrade() {
                    module.publish();
                }
            }),
            now: options.now.unwrap_or_else(|| Rc::new(time::now_ms)),
            time_zone: options.time_zone,
        }
    });

    let own = module.clone();
    host.handle::<intents::OverviewCalendarLoad>(async move |args: LoadArgs| {
        own.load_calendar(args.force.unwrap_or(false));
        Ok(())
    })?;
    let own = module.clone();
    host.handle::<intents::OverviewCalendarWeek>(async move |args: CalendarWeekArgs| own.week(&args.anchor))?;
    let own = module.clone();
    let schema = object(shape! {
        "from": string().js_regex(r"^\d{4}-\d{2}-\d{2}$").optional(),
        "days": number().int().min(1).max(62).optional(),
    });
    host.cli(APP_OPERATIONS.calendar_events, schema, async move |args: CalendarEventsArgs, _| own.events(args).await)?;
    Ok(module)
}

impl CalendarModule {
    fn publish(&self) {
        let Some(host) = self.host.upgrade() else { return };
        let calendar = &self.calendar;
        host.publish_topic::<topics::OverviewCalendar>(&calendar_value(&calendar.state(), calendar.last_schedule().is_some(), calendar.revision()));
    }

    fn time_zone(&self) -> TimeZoneID {
        self.time_zone.clone().unwrap_or_else(current_time_zone)
    }

    fn load(&self, force: bool) -> Option<Deferred<()>> {
        let services = self.host.upgrade()?.services()?;
        let CalendarPart { calendar_feed, holiday_feed } = services.part::<CalendarPart>().as_deref().cloned().unwrap_or_default();
        let feeding = |feed: Option<Rc<CalendarFeedService>>| feed.map(|feed| feed as Rc<dyn CalendarFeeding>);
        Some(self.calendar.load(feeding(calendar_feed), feeding(holiday_feed), force, (self.now)()))
    }

    fn week(&self, anchor: &str) -> Result<CalendarWeekValue> {
        Ok(calendar_week_value(&CalendarWeekInput {
            schedule: self.calendar.last_schedule().as_deref(),
            holidays: self.calendar.holidays().as_deref(),
            anchor: time::parse(anchor).ok_or_else(|| err!("Invalid Date"))?,
            time_zone: &self.time_zone(),
            now: (self.now)(),
        }))
    }

    async fn events(&self, args: CalendarEventsArgs) -> Result<AppCalendarEvents> {
        if let Some(loading) = self.load(false) {
            within(CLI_FRESHNESS_WAIT_MS, loading.wait()).await;
        }
        let zone = self.time_zone();
        let from = match &args.from {
            None => start_of_day((self.now)(), &zone),
            Some(text) => day_start(text, &zone)?,
        };
        let days = args.days.map_or(1, |days| days.0 as i64);
        Ok(app_calendar_events(&AppCalendarInput {
            schedule: self.calendar.last_schedule().as_deref(),
            state: &self.calendar.state(),
            from,
            to: add_days(from, days, &zone),
            time_zone: &zone,
        }))
    }

    fn engine(&self) -> Option<Rc<dyn SessionExtensionHost>> {
        self.host.upgrade()?.module::<dyn SessionExtensionHost>(SESSION_ENGINE)
    }
}

impl CalendarSeam for CalendarModule {
    fn calendar_schedule(&self) -> Option<Rc<CalendarSchedule>> {
        self.calendar.last_schedule()
    }

    fn load_calendar(&self, force: bool) {
        self.load(force);
    }
}

impl AppModule for CalendarModule {
    fn name(&self) -> &str {
        CALENDAR_MODULE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn CalendarSeam>(self.clone()).with::<CalendarModule>(self)
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.load_calendar(self.calendar.has_loaded());
        attach_pack(self.engine().as_deref(), CALENDAR_MODULE, Some(&services.packs_root), CALENDAR_PACK);
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(engine) = self.engine() {
            engine.unextend(CALENDAR_MODULE);
        }
        ready(Ok(()))
    }
}
