import { z } from "zod";
import type { CalendarSchedule } from "../../../shared/calendar/calendar-schedule.ts";
import { addDays, currentTimeZone, dateFrom, startOfDay, wallClock, type TimeZoneID } from "../../../shared/calendar/zoned-calendar.ts";
import type { BaseServices } from "../../core/host/services.ts";
import type { AppHost } from "../../core/host/host.ts";
import type { CalendarFeedService } from "./calendar-feed-service.ts";
import { CalendarStore } from "./calendar-store.ts";
import { appCalendarEvents, calendarValue, calendarWeekValue } from "./presentation.ts";
import { APP_OPERATIONS, type AppCalendarEvents } from "../../../tools/src/app/protocol.ts";
import { OVERVIEW_INTENTS, OVERVIEW_TOPICS, type CalendarWeekValue } from "../../../shared/protocol/overview.ts";
import type { CalendarSeam } from "../../core/host/seams.ts";
import { SESSION_ENGINE, type SessionEngine } from "../../core/session/engine.ts";
import { attachPack } from "../../core/session/packs.ts";

export const CALENDAR_PACK = "soguem-calendar";

export interface CalendarPart {
  readonly calendarFeed?: CalendarFeedService;
  readonly holidayFeed?: CalendarFeedService;
}

export interface CalendarOptions {
  now?: () => Date;
  timeZone?: TimeZoneID;
}

const CLI_FRESHNESS_WAIT_MS = 15_000;

function dayStart(text: string, zone: TimeZoneID): Date {
  const [year, month, day] = text.split("-").map(Number) as [number, number, number];
  const date = dateFrom({ year, month, day }, zone);
  const back = wallClock(date, zone);
  if (back.year !== year || back.month !== month || back.day !== day) throw new Error(`없는 날짜입니다: ${text}`);
  return date;
}

export function install(host: AppHost, options: CalendarOptions = {}): CalendarSeam {
  const clock = options.now ?? (() => new Date());
  const timeZone = () => options.timeZone ?? currentTimeZone();

  const calendar = new CalendarStore(() => publishCalendar());

  function publishCalendar(): void {
    host.publish(OVERVIEW_TOPICS.calendar, calendarValue(calendar.state, calendar.lastSchedule !== undefined, calendar.revision));
  }

  function loadCalendar(force = false): void {
    const services = host.servicesAs<CalendarPart>();
    if (services === undefined) return;
    calendar.load(services.calendarFeed, services.holidayFeed, force, clock());
  }

  const loadArgs = z.object({ force: z.boolean().optional() }).optional();
  host.intent(OVERVIEW_INTENTS.calendarLoad, loadArgs, (args) => loadCalendar(args?.force ?? false));
  host.intent(
    OVERVIEW_INTENTS.calendarWeek,
    z.object({ anchor: z.string().refine((value) => !Number.isNaN(Date.parse(value))) }),
    ({ anchor }): CalendarWeekValue => calendarWeekValue({
      schedule: calendar.lastSchedule, holidays: calendar.holidays,
      anchor: new Date(anchor), timeZone: timeZone(), now: clock(),
    }),
  );

  async function events(from: string | undefined, days: number | undefined): Promise<AppCalendarEvents> {
    const services = host.servicesAs<CalendarPart>();
    if (services !== undefined) {
      let timer: ReturnType<typeof setTimeout> | undefined;
      await Promise.race([
        calendar.load(services.calendarFeed, services.holidayFeed, false, clock()),
        new Promise<void>((resolve) => { timer = setTimeout(resolve, CLI_FRESHNESS_WAIT_MS); }),
      ]);
      clearTimeout(timer);
    }
    const zone = timeZone();
    const start = from === undefined ? startOfDay(clock(), zone) : dayStart(from, zone);
    return appCalendarEvents({
      schedule: calendar.lastSchedule, state: calendar.state, from: start, to: addDays(start, days ?? 1, zone), timeZone: zone,
    });
  }
  host.cli(
    APP_OPERATIONS.calendarEvents,
    z.object({ from: z.string().regex(/^\d{4}-\d{2}-\d{2}$/).optional(), days: z.number().int().min(1).max(62).optional() }),
    ({ from, days }) => events(from, days),
  );

  return {
    name: "calendar",

    calendarSchedule(): CalendarSchedule | undefined {
      return calendar.lastSchedule;
    },

    loadCalendar,

    assembled(services: BaseServices): void {
      loadCalendar(calendar.hasLoaded);
      attachPack(host.module<SessionEngine>(SESSION_ENGINE), "calendar", services.packsRoot, CALENDAR_PACK);
    },

    shutdown(): void {
      host.module<SessionEngine>(SESSION_ENGINE)?.unextend("calendar");
    },
  };
}
