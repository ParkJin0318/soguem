export interface CalendarEventsArgs {
  from?: string;
  days?: number;
}

export interface AppCalendarEvent {
  id: string;
  title: string;
  date: string;
  timeLabel: string;
  start: string;
  end: string;
  allDay: boolean;
  location?: string;
  meetingURL?: string;
  notes?: string;
  isPrivate: boolean;
  isTentative: boolean;
  isRecurring: boolean;
  recurrence?: string;
}

export interface AppCalendarEvents {
  state: "ready" | "loading" | "unconfigured" | "failed";
  message?: string;
  timeZone: string;
  from: string;
  to: string;
  events: AppCalendarEvent[];
}
