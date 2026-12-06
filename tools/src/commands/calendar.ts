import type { CommandDef, Ctx, NamespaceDef } from "../core/command.ts";
import { UsageError, WtError } from "../core/errors.ts";
import { emit, note } from "../core/output.ts";
import { callApp } from "../app/client.ts";
import { APP_OPERATIONS, type AppCalendarEvent, type AppCalendarEvents, type CalendarEventsArgs } from "../app/protocol.ts";

function eventLine(event: AppCalendarEvent): string {
  const marks = [event.isTentative ? "미정" : "", event.isRecurring ? "반복" : ""].filter(Boolean).join("·");
  return `  ${event.timeLabel.padEnd(11)} ${event.title}${event.location ? ` · ${event.location}` : ""}${marks ? ` (${marks})` : ""}`;
}

function byDate(events: AppCalendarEvent[]): string {
  if (events.length === 0) return "일정이 없습니다.";
  const lines: string[] = [];
  let date = "";
  for (const event of events) {
    if (event.date !== date) {
      if (lines.length > 0) lines.push("");
      date = event.date;
      lines.push(date);
    }
    lines.push(eventLine(event));
    if (event.meetingURL) lines.push(`  ${"".padEnd(11)} ${event.meetingURL}`);
  }
  return lines.join("\n");
}

async function fetchEvents(ctx: Ctx, args: CalendarEventsArgs): Promise<void> {
  const value = await callApp<AppCalendarEvents>(APP_OPERATIONS.calendarEvents, args);
  switch (value.state) {
    case "unconfigured":
      throw new WtError("앱에 일정 피드가 없습니다.", { hint: "앱 설정에 캘린더 ICS 주소를 넣으세요." });
    case "failed":
      throw new WtError(value.message ?? "일정을 불러오지 못했습니다.");
    case "loading":
      note("앱이 아직 일정을 받는 중입니다. 잠시 뒤 다시 실행하세요.", ctx.out);
      break;
    case "ready":
      if (value.message) note(`${value.message} 직전에 받은 일정입니다.`, ctx.out);
      break;
  }
  emit(
    {
      label: "calendar",
      data: value,
      summary: (d) => `일정 ${d.events.length}개`,
      compact: (d) => byDate(d.events),
    },
    ctx.out,
  );
}

const today: CommandDef = {
  name: "today",
  summary: "오늘 일정을 보여 준다",
  usage: "soguem calendar today",
  examples: ["soguem calendar today", "soguem calendar today --format json"],
  async run(ctx) {
    await fetchEvents(ctx, { days: 1 });
  },
};

const list: CommandDef = {
  name: "list",
  summary: "날짜 구간의 일정을 보여 준다 (기본: 오늘부터 7일)",
  usage: "soguem calendar list [--from YYYY-MM-DD] [--days 7]",
  details: "반복 일정은 회차마다 한 줄이다. 비공개 일정은 제목이 「일정있음」으로 나온다.",
  flags: [
    { name: "from", type: "string", description: "시작 날짜 YYYY-MM-DD", default: "오늘" },
    { name: "days", type: "number", description: "날수 1~62", default: "7" },
  ],
  examples: ["soguem calendar list", "soguem calendar list --from 2026-10-20 --days 5"],
  async run(ctx) {
    const from = ctx.flags.str("from");
    if (from !== undefined && !/^\d{4}-\d{2}-\d{2}$/.test(from)) {
      throw new UsageError(`--from 은 YYYY-MM-DD 입니다: ${from}`);
    }
    const days = ctx.flags.num("days", 7)!;
    if (!Number.isInteger(days) || days < 1 || days > 62) throw new UsageError("--days 는 1~62 의 정수입니다.");
    await fetchEvents(ctx, { from, days });
  },
};

export const calendarNamespace: NamespaceDef = {
  name: "calendar",
  summary: "soguem 앱의 일정 (읽기 전용, 앱이 떠 있어야 한다)",
  commands: [today, list],
};
