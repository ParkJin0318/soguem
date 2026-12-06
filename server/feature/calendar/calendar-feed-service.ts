import { extraCa } from "../../core/data/integrations/core/tls.ts";
import { holidaySchedule, scheduleFromICS, type CalendarSchedule } from "../../../shared/calendar/calendar-schedule.ts";

export type CalendarFeedFailure =
  | { kind: "http"; status: number }
  | { kind: "badFeed" };

export class CalendarFeedError extends Error {
  constructor(readonly failure: CalendarFeedFailure) {
    super(failure.kind === "http" ? `http(${failure.status})` : "badFeed");
    this.name = "CalendarFeedError";
  }

  static http(status: number): CalendarFeedError {
    return new CalendarFeedError({ kind: "http", status });
  }

  static badFeed(): CalendarFeedError {
    return new CalendarFeedError({ kind: "badFeed" });
  }
}

export type CalendarFeedKind = "events" | "holidays";

export type CalendarFetch = (url: string) => Promise<{ data: Uint8Array; status: number }>;

export class CalendarFeedService {
  private constructor(
    private readonly url: string,
    private readonly kind: CalendarFeedKind,
    private readonly fetch: CalendarFetch,
  ) {}

  static create(urlString: string, kind: CalendarFeedKind = "events", fetch?: CalendarFetch): CalendarFeedService | null {
    let trimmed = urlString.trim();
    if (trimmed.toLowerCase().startsWith("webcal://")) {
      trimmed = `https://${trimmed.slice("webcal://".length)}`;
    }
    if (trimmed === "") return null;
    let scheme: string;
    try {
      scheme = new URL(trimmed).protocol.toLowerCase();
    } catch {
      return null;
    }
    if (scheme !== "https:" && scheme !== "http:") return null;
    return new CalendarFeedService(trimmed, kind, fetch ?? defaultFetch);
  }

  async schedule(): Promise<CalendarSchedule> {
    const { data, status } = await this.fetch(this.url);
    if (status < 200 || status >= 300) throw CalendarFeedError.http(status);
    const text = decode(data);
    if (!text.includes("BEGIN:VCALENDAR")) throw CalendarFeedError.badFeed();
    switch (this.kind) {
      case "events": return scheduleFromICS(text);
      case "holidays": return holidaySchedule(text);
    }
  }
}

function decode(data: Uint8Array): string {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(data);
  } catch {
    return new TextDecoder("latin1").decode(data);
  }
}

const defaultFetch: CalendarFetch = async (url) => {
  const ca = extraCa();
  const response = await fetch(url, {
    cache: "no-store", signal: AbortSignal.timeout(30_000),
    ...(ca === undefined ? {} : { tls: { ca } }),
  });
  return { data: new Uint8Array(await response.arrayBuffer()), status: response.status };
};
