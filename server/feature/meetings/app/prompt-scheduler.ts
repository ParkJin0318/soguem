import { occurrenceID, type CalendarSchedule } from "../../../../shared/calendar/calendar-schedule.ts";
import { due, nextBoundary, type PromptWindow } from "./meeting-prompt-window.ts";
import type { ScheduledMeeting } from "../scheduled-meeting.ts";

const CALENDAR_STALE_SECONDS = 600;

const MAX_SLEEP_SECONDS = 60;

export interface PromptSchedulerInit {
  schedule: () => CalendarSchedule | undefined;
  window?: () => PromptWindow | null;
  refresh: () => void;
  offer: (meeting: ScheduledMeeting | undefined) => void;
  now?: () => Date;
  setTimer?: (callback: () => void, seconds: number) => () => void;
}

export class MeetingPromptScheduler {
  private readonly init: PromptSchedulerInit;
  private readonly now: () => Date;
  private readonly setTimer: (callback: () => void, seconds: number) => () => void;
  private cancelTimer: (() => void) | undefined;
  private started = false;
  private seen: CalendarSchedule | undefined;
  private seenWindow: PromptWindow | null | undefined;
  private readonly window: () => PromptWindow | null | undefined;

  constructor(init: PromptSchedulerInit) {
    this.init = init;
    this.window = init.window ?? (() => undefined);
    this.now = init.now ?? (() => new Date());
    this.setTimer = init.setTimer ?? ((callback, seconds) => {
      const timer = setTimeout(callback, seconds * 1000);
      timer.unref?.();
      return () => clearTimeout(timer);
    });
  }

  start(): void {
    if (this.started) return;
    this.started = true;
    this.evaluate();
  }

  stop(): void {
    this.started = false;
    this.cancelTimer?.();
    this.cancelTimer = undefined;
  }

  inputsMayHaveChanged(): void {
    if (!this.started) return;
    if (this.init.schedule() === this.seen && sameWindow(this.window(), this.seenWindow)) return;
    this.evaluate();
  }

  private wake(): void {
    this.init.refresh();
    this.evaluate();
  }

  private evaluate(): void {
    if (!this.started) return;
    this.cancelTimer?.();
    this.cancelTimer = undefined;
    const now = this.now();
    const schedule = this.init.schedule();
    const window = this.window();
    this.seen = schedule;
    this.seenWindow = window;
    if (window === null) {
      this.init.offer(undefined);
      return;
    }
    const occurrence = schedule === undefined ? null : due(schedule, now, window);
    this.init.offer(occurrence === null ? undefined : { id: occurrenceID(occurrence), title: occurrence.title });

    const refreshAt = now.getTime() + CALENDAR_STALE_SECONDS * 1000;
    const boundary = schedule === undefined ? null : nextBoundary(schedule, now, window);
    const wakeAt = Math.min(boundary?.getTime() ?? refreshAt, refreshAt, now.getTime() + MAX_SLEEP_SECONDS * 1000);
    const delay = Math.max((wakeAt - now.getTime()) / 1000, 0);
    this.cancelTimer = this.setTimer(() => this.wake(), delay);
  }
}

function sameWindow(a: PromptWindow | null | undefined, b: PromptWindow | null | undefined): boolean {
  if (a == null || b == null) return a === b;
  return a.lead === b.lead && a.trail === b.trail;
}
