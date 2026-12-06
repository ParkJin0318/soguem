import { agentLabel } from "../../../shared/session/agent-protocol.ts";
import { backgroundStateLabel } from "../../../shared/session/background-task.ts";
import {
  cardText, loadingCard, meterFraction,
  type CardHeatmap, type CardHeatmapDay, type CardMeter, type CardRow, type CardSection, type CommandCard, type SessionCardName,
} from "../../../shared/session/command-card.ts";
import { tokensLabel, usageFraction } from "../../../shared/session/context-usage.ts";
import { contextWindowLabel, costLabel, modelLabel, permissionModeLabel, rateLimitWarning } from "../../../shared/session/conversation-presentation.ts";
import { subscriptionLabel, type PlanUsage } from "../../../shared/session/plan-usage.ts";
import { mcpStatusLabel } from "../../../shared/session/session-panel.ts";
import { lastPathComponent } from "../../../shared/strings.ts";
import type { PanelContext } from "./panels.ts";
import type { PromptActivity } from "./prompt-history.ts";
import { dateFormatter, intlLocale, t } from "../../../shared/i18n.ts";

export interface CardContext extends PanelContext {
  promptActivity?: (since: number) => PromptActivity[];
  now?: () => Date;
}

const cardTitles = (): Record<SessionCardName, string> => ({
  usage: t("Usage"), status: t("Session info"), context: t("Context window"), stats: t("Stats"),
});

export function cardTitle(name: SessionCardName): string {
  return cardTitles()[name];
}

export function pendingCard(name: SessionCardName, command: string): CommandCard {
  return loadingCard(command, cardTitles()[name]);
}

export async function sessionCard(context: CardContext, name: SessionCardName, command: string): Promise<CommandCard> {
  switch (name) {
    case "usage": return usageCard(context, command);
    case "status": return statusCard(context, command);
    case "context": return contextCard(context, command);
    case "stats": return statsCard(context, command);
  }
}

function shown(path: string, home: string): string {
  return path === home ? "~" : path.startsWith(`${home}/`) ? `~/${path.slice(home.length + 1)}` : path;
}

function percentLabel(fraction: number): string {
  return `${Math.round(fraction * 100)}%`;
}

function withReport(card: CommandCard, label: string, more: NonNullable<CommandCard["actions"]> = []): CommandCard {
  const filled = card.sections.some((section) => (section.meters?.length ?? 0) > 0 || (section.rows?.length ?? 0) > 0);
  if (!filled) return card;
  return { ...card, actions: [{ kind: "copy", label, text: cardText(card) }, ...more] };
}

export function planMeters(plan: PlanUsage): CardMeter[] {
  return plan.limits.map((limit) => ({
    label: limit.label,
    fraction: meterFraction(limit.utilization),
    value: t("{utilization}% used", { utilization: Math.round(limit.utilization) }),
    ...(limit.resetsAt !== undefined ? { detail: t("Resets {resetsAt}", { resetsAt: limit.resetsAt }) } : {}),
  }));
}

export async function planSection(context: PanelContext): Promise<CardSection | undefined> {
  if (context.planUsage === undefined) return undefined;
  try {
    const plan = await context.planUsage();
    if (plan === undefined) return undefined;
    const subscription = subscriptionLabel(plan.subscription);
    const section: CardSection = {
      heading: subscription === undefined ? t("Plan limits") : t("Plan limits · {subscription}", { subscription }),
      meters: planMeters(plan),
      ...(plan.note !== undefined ? { note: plan.note } : {}),
    };
    return section.meters!.length === 0 && section.note === undefined ? undefined : section;
  } catch {
    return { heading: t("Plan limits"), note: t("Couldn't load plan limits. Open this again in a moment.") };
  }
}

async function usageCard(context: CardContext, command: string): Promise<CommandCard> {
  const status = context.session.controller.snapshot.status;
  const sections: CardSection[] = [];
  const plan = await planSection(context);
  if (plan !== undefined) sections.push(plan);
  else {
    const warning = rateLimitWarning(status);
    if (warning !== undefined) sections.push({ heading: t("Plan limits"), note: warning.text });
  }

  const session: CardRow[] = [];
  const cost = costLabel(status);
  if (cost !== undefined) session.push({ label: t("Cost"), value: cost });
  if (status.contextUsage !== undefined) {
    session.push({
      label: t("Context"),
      value: `${tokensLabel(status.contextUsage.totalTokens)} / ${contextWindowLabel(status)} · ${percentLabel(usageFraction(status.contextUsage))}`,
    });
  }
  if (session.length > 0) sections.push({ heading: t("This session"), rows: session });

  const local = context.localUsage?.();
  if (local !== undefined && local.totalTokens > 0) {
    sections.push({
      heading: `${context.definition.label} · ${local.monthLabel}`,
      rows: [
        { label: t({ message: "Total tokens", context: "cards" }), value: tokensLabel(local.totalTokens) },
        { label: t("Input"), value: tokensLabel(local.inputTokens) },
        { label: t("Cache reads"), value: tokensLabel(local.cacheReadTokens) },
        { label: t("Output"), value: tokensLabel(local.outputTokens) },
        { label: t("Responses"), value: t("{turns}", { turns: local.turns }) },
        ...(local.models.length > 0 ? [{ label: t("Models"), value: local.models.join(", ") }] : []),
      ],
      note: t("Counted from the history kept on this Mac."),
    });
  }
  const card: CommandCard = { command, title: cardTitles().usage, sections, empty: t("No usage information to show.") };
  const crowded = status.contextUsage !== undefined && usageFraction(status.contextUsage) >= 0.5;
  return withReport(card, t("Copy report"), [
    ...(crowded ? [{ kind: "command" as const, label: t("Compact this session"), command: "/compact" }] : []),
    { kind: "command", label: t("New session"), command: "/clear" },
  ]);
}

async function statusCard(context: CardContext, command: string): Promise<CommandCard> {
  const { session } = context;
  const model = session.controller.snapshot;
  const status = model.status;
  const row = (label: string, value: string | undefined, copy = false): CardRow[] =>
    (value === undefined || value === "" ? [] : [{ label, value, ...(copy ? { copy: true } : {}) }]);
  const background = model.background.filter((task) => task.backgrounded);
  const sections: CardSection[] = [
    {
      heading: t("Session"),
      rows: [
        ...row(t("Agent"), agentLabel(session.agent)),
        ...row(t("Model"), modelLabel(status)),
        ...row(t("Effort"), status.effort),
        ...row(t("Permission mode"), permissionModeLabel(status)),
        ...row(t("Session ID"), session.sessionID, true),
      ],
    },
    {
      heading: t("Environment"),
      rows: [
        ...row(t("Folder"), shown(session.cwd, context.home), true),
        ...row(t("MCP servers"), status.mcpServers === undefined ? undefined
          : status.mcpServers.map((server) => `${server.name}(${mcpStatusLabel(server.status)})`).join(", ") || t("None")),
        ...row(t("Background tasks"), background.length === 0 ? undefined
          : background.map((task) => `${task.title}(${backgroundStateLabel(task.state)})`).join(", ")),
      ],
    },
    {
      heading: t("Usage"),
      rows: [
        ...row(t("Context"), status.contextUsage === undefined ? undefined
          : `${tokensLabel(status.contextUsage.totalTokens)} / ${contextWindowLabel(status)} · ${percentLabel(usageFraction(status.contextUsage))}`),
        ...row(t("Session cost"), costLabel(status)),
        ...row(t("Plan limits"), rateLimitWarning(status)?.text),
      ],
    },
  ];
  for (const section of await session.controller.inspect("status")) {
    const rows = section.rows.flatMap((line) => row(line.title, line.trailing ?? line.detail));
    if (rows.length > 0) sections.push({ heading: section.title, rows });
  }
  const card: CommandCard = { command, title: cardTitles().status, sections: sections.filter((section) => (section.rows?.length ?? 0) > 0) };
  return withReport(card, t("Copy session info"));
}

function contextCard(context: CardContext, command: string): CommandCard {
  const status = context.session.controller.snapshot.status;
  const usage = status.contextUsage;
  if (usage === undefined) {
    return {
      command, title: cardTitles().context, sections: [],
      empty: t("No context usage yet. Open this again after the first reply."),
    };
  }
  return {
    command, title: cardTitles().context, sections: [], context: usage,
    summary: `${tokensLabel(usage.totalTokens)} / ${contextWindowLabel(status)} · ${percentLabel(usageFraction(usage))}`,
    actions: [{ kind: "command", label: t("Compact this session"), command: "/compact" }],
  };
}

const WEEKS = 26;
const DAY_MS = 24 * 60 * 60 * 1000;

function dayKey(at: Date): string {
  const month = String(at.getMonth() + 1).padStart(2, "0");
  const day = String(at.getDate()).padStart(2, "0");
  return `${at.getFullYear()}-${month}-${day}`;
}

function dayLabel(at: Date): string {
  return dateFormatter({ month: "short", day: "numeric" }).format(at);
}

export function activityStats(entries: readonly PromptActivity[], now: Date): { heatmap: CardHeatmap; rows: CardRow[] } {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const start = new Date(today.getTime() - (today.getDay() + (WEEKS - 1) * 7) * DAY_MS);
  const counts = new Map<string, number>();
  const projects = new Set<string>();
  const sessions = new Set<string>();
  let total = 0;
  for (const entry of entries) {
    if (entry.timestamp < start.getTime() || entry.timestamp > now.getTime()) continue;
    const key = dayKey(new Date(entry.timestamp));
    counts.set(key, (counts.get(key) ?? 0) + 1);
    if (entry.project !== undefined) projects.add(entry.project);
    if (entry.sessionID !== undefined) sessions.add(entry.sessionID);
    total += 1;
  }
  const peak = Math.max(0, ...counts.values());
  const days: CardHeatmapDay[] = [];
  let busiest: { at: Date; count: number } | undefined;
  for (let at = new Date(start); at.getTime() <= today.getTime(); at = new Date(at.getFullYear(), at.getMonth(), at.getDate() + 1)) {
    const count = counts.get(dayKey(at)) ?? 0;
    if (count > 0 && (busiest === undefined || count > busiest.count)) busiest = { at, count };
    days.push({
      date: dayKey(at),
      level: count === 0 ? 0 : Math.min(4, Math.ceil((count / peak) * 4)),
      label: count === 0
        ? t("{at} · No activity", { at: dayLabel(at) })
        : t("{at} · {count, plural, one {# message} other {# messages}} sent", { at: dayLabel(at), count }),
    });
  }
  const active = counts.size;
  const projectNames = [...projects].map((project) => lastPathComponent(project)).filter((name) => name !== "");
  return {
    heatmap: {
      summary: active === 0
        ? t("No activity in the last {WEEKS} weeks.", { WEEKS })
        : (busiest === undefined ? t("Last {WEEKS} weeks · {active, plural, one {# active day} other {# active days}}", { WEEKS, active }) : t("Last {WEEKS} weeks · {active, plural, one {# active day} other {# active days}} · Busiest day {at}", { WEEKS, active, at: dayLabel(busiest.at) })),
      days, firstWeekday: 0,
    },
    rows: active === 0 ? [] : [
      { label: t("Messages sent"), value: t({ message: "{count}", context: "count" }, { count: total.toLocaleString(intlLocale()) }) },
      { label: t("Active days"), value: t("{active} / {daysCount} days", { active, daysCount: days.length }) },
      ...(busiest !== undefined
        ? [{ label: t("Busiest day"), value: t("{at} · {count, plural, one {# message} other {# messages}}", { at: dayLabel(busiest.at), count: busiest.count }) }]
        : []),
      ...(sessions.size > 0 ? [{ label: t("Sessions"), value: t({ message: "{count}", context: "count" }, { count: sessions.size.toLocaleString(intlLocale()) }) }] : []),
      ...(projectNames.length > 0 ? [{ label: t("Folders"), value: t("{projectsCount}", { projectsCount: projects.size }) }] : []),
    ],
  };
}

function statsCard(context: CardContext, command: string): CommandCard {
  const now = context.now?.() ?? new Date();
  const since = now.getTime() - (WEEKS * 7 + 7) * DAY_MS;
  const stats = activityStats(context.promptActivity?.(since) ?? [], now);
  const sections: CardSection[] = stats.rows.length > 0
    ? [{ heading: t("Activity"), rows: stats.rows, note: t("Counted from the input history on this Mac.") }]
    : [];
  const local = context.localUsage?.();
  if (local !== undefined && local.totalTokens > 0) {
    sections.push({
      heading: t("Tokens · {monthLabel}", { monthLabel: local.monthLabel }),
      rows: [
        { label: t("Input"), value: tokensLabel(local.inputTokens) },
        { label: t("Output"), value: tokensLabel(local.outputTokens) },
        { label: t("Cache reads"), value: tokensLabel(local.cacheReadTokens) },
        { label: t({ message: "Total", context: "cards" }), value: tokensLabel(local.totalTokens) },
      ],
    });
  }
  return withReport({ command, title: cardTitles().stats, sections, heatmap: stats.heatmap }, t("Copy report"));
}
