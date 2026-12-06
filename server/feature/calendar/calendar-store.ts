import { CalendarFeedError } from "./calendar-feed-service.ts";
import type { CalendarSchedule } from "../../../shared/calendar/calendar-schedule.ts";
import { t } from "../../../shared/i18n.ts";

export type CalendarState =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "loaded" }
  | { kind: "failed"; message: string }
  | { kind: "unconfigured" };

export interface CalendarFeeding {
  schedule(): Promise<CalendarSchedule>;
}

export class CalendarStore {
  static readonly staleInterval = 600;

  private stateValue: CalendarState = { kind: "idle" };
  private holidaysValue: CalendarSchedule | undefined;
  private lastScheduleValue: CalendarSchedule | undefined;
  private loadedAt: Date | undefined;
  private task: object | undefined;
  private running: Promise<void> = Promise.resolve();
  private revisionValue = 0;

  constructor(private readonly onChange: () => void) {}

  get state(): CalendarState {
    return this.stateValue;
  }

  get holidays(): CalendarSchedule | undefined {
    return this.holidaysValue;
  }

  get lastSchedule(): CalendarSchedule | undefined {
    return this.lastScheduleValue;
  }

  get revision(): number {
    return this.revisionValue;
  }

  get hasLoaded(): boolean {
    return this.stateValue.kind !== "idle";
  }

  load(feed: CalendarFeeding | undefined, holidayFeed: CalendarFeeding | undefined, force: boolean, now: Date): Promise<void> {
    if (feed === undefined) {
      this.task = undefined;
      if (this.lastScheduleValue !== undefined) this.revisionValue += 1;
      this.lastScheduleValue = undefined;
      this.set({ kind: "unconfigured" });
      return Promise.resolve();
    }
    if (force) this.task = undefined;
    if (this.task !== undefined) return this.running;
    if (!force && this.loadedAt !== undefined
      && (now.getTime() - this.loadedAt.getTime()) / 1000 < CalendarStore.staleInterval
      && this.stateValue.kind === "loaded") return Promise.resolve();

    const task = {};
    this.task = task;
    this.set({ kind: "loading" });
    this.running = (async () => {
      const holidayResult: Promise<CalendarSchedule | undefined> = holidayFeed === undefined
        ? Promise.resolve(undefined)
        : holidayFeed.schedule().catch(() => undefined);
      try {
        const schedule = await feed.schedule();
        const holidays = await holidayResult;
        if (this.task !== task) return;
        this.holidaysValue = holidays;
        this.lastScheduleValue = schedule;
        this.revisionValue += 1;
        this.loadedAt = new Date();
        this.task = undefined;
        this.set({ kind: "loaded" });
      } catch (error) {
        await holidayResult;
        if (this.task !== task) return;
        this.loadedAt = undefined;
        this.task = undefined;
        this.set({ kind: "failed", message: CalendarStore.message(error) });
      }
    })();
    return this.running;
  }

  private static message(error: unknown): string {
    if (error instanceof CalendarFeedError) {
      return error.failure.kind === "http"
        ? t("Couldn't load events. (HTTP {status})", { status: error.failure.status })
        : t("The response wasn't an ICS feed. Check the address in Settings.");
    }
    const reason = CalendarStore.reason(error);
    return t("Couldn't load events. {reason}", { reason });
  }

  private static reason(error: unknown): string {
    const name = error instanceof Error ? error.name : "";
    if (name === "TimeoutError" || name === "AbortError") return t("The request timed out.");
    const code = typeof error === "object" && error !== null && "code" in error ? String((error as { code: unknown }).code) : "";
    if (code.includes("CERT")) return t("Couldn't verify the server certificate.");
    return t("Couldn't connect to the network.");
  }

  private set(state: CalendarState): void {
    this.stateValue = state;
    this.onChange();
  }
}
