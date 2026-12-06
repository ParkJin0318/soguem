import { occurrences, type CalendarOccurrence, type CalendarSchedule } from "../../../../shared/calendar/calendar-schedule.ts";
import {
  DEFAULT_SCHEDULED_PROMPT, SCHEDULED_PROMPT_MAX_MINUTES, type IntegrationSettings,
} from "../../../../shared/models/integration-settings.ts";
import { t } from "../../../../shared/i18n.ts";

export interface PromptWindow {
  lead: number;
  trail: number;
}

const DEFAULT_PROMPT_WINDOW: PromptWindow = {
  lead: DEFAULT_SCHEDULED_PROMPT.leadMinutes * 60,
  trail: DEFAULT_SCHEDULED_PROMPT.trailMinutes * 60,
};

const HORIZON = 86_400;

const LEAD_MINUTES = [0, 1, 2, 3, 5, 10, 15] as const;
const TRAIL_MINUTES = [1, 3, 5, 10, 15, 30, 60] as const;

export const SCHEDULED_PROMPT_LEAD_OPTIONS: readonly { value: string; label: string }[] = LEAD_MINUTES
  .map((minutes) => ({
    value: String(minutes),
    get label() {
      return minutes === 0 ? t("At start") : t("{minutes, plural, one {# minute} other {# minutes}} before start", { minutes });
    },
  }));
export const SCHEDULED_PROMPT_TRAIL_OPTIONS: readonly { value: string; label: string }[] = TRAIL_MINUTES
  .map((minutes) => ({
    value: String(minutes),
    get label() {
      return t("{minutes, plural, one {# minute} other {# minutes}} after start", { minutes });
    },
  }));

export function scheduledPromptWindow(
  settings: Pick<IntegrationSettings, "scheduledPromptEnabled" | "scheduledPromptLeadMinutes" | "scheduledPromptTrailMinutes">,
): PromptWindow | null {
  if (!settings.scheduledPromptEnabled) return null;
  const clamp = (minutes: number, floor: number) => Math.min(Math.max(Math.trunc(minutes), floor), SCHEDULED_PROMPT_MAX_MINUTES);
  return { lead: clamp(settings.scheduledPromptLeadMinutes, 0) * 60, trail: clamp(settings.scheduledPromptTrailMinutes, 1) * 60 };
}

export function due(schedule: CalendarSchedule, now: Date, window: PromptWindow = DEFAULT_PROMPT_WINDOW): CalendarOccurrence | null {
  const at = now.getTime();
  return candidates(schedule, now, window).find((item) => opens(item, window) <= at && at < closes(item, window)) ?? null;
}

export function nextBoundary(schedule: CalendarSchedule, now: Date, window: PromptWindow = DEFAULT_PROMPT_WINDOW): Date | null {
  const at = now.getTime();
  const later = candidates(schedule, now, window)
    .flatMap((item) => [opens(item, window), closes(item, window)])
    .filter((boundary) => boundary > at);
  return later.length === 0 ? null : new Date(Math.min(...later));
}

function candidates(schedule: CalendarSchedule, now: Date, window: PromptWindow): CalendarOccurrence[] {
  return occurrences(schedule, new Date(now.getTime() - window.trail * 1000), new Date(now.getTime() + HORIZON * 1000))
    .filter((item) => !item.isAllDay && !item.isPrivate);
}

function opens(occurrence: CalendarOccurrence, window: PromptWindow): number {
  return occurrence.start.getTime() - window.lead * 1000;
}

function closes(occurrence: CalendarOccurrence, window: PromptWindow): number {
  return occurrence.start.getTime() + window.trail * 1000;
}
