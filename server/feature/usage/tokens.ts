import { TEMP_CWD } from "../../../drivers/index.ts";
import type {
  UsageBreakdownValue, UsageDayValue, UsageRange, UsageSeriesValue, UsageTokenCount, UsageTokensValue,
} from "../../../shared/protocol/usage.ts";
import { compareCodeUnits, lastPathComponent } from "../../../shared/strings.ts";
import { localDayStamp } from "../../../shared/time-text.ts";
import type { AgentBucket } from "./ledger.ts";
import { dateFormatter, t } from "../../../shared/i18n.ts";

export const SERIES_SLOTS = 4;
const PROJECT_ROWS = 8;
const OTHER_ID = "(other)";
const TEMP_ID = "(temp)";
const WORKTREE = /^(.+)\/\.claude\/worktrees\/[^/]+(?:\/.*)?$/;

export interface TokenSummaryInput {
  buckets: readonly AgentBucket[];
  range: UsageRange;
  now: Date;
  home: string;
  agentLabel: (agent: string) => string;
}

function emptyCount(): UsageTokenCount {
  return { input: 0, cacheRead: 0, cacheWrite: 0, output: 0, total: 0, responses: 0 };
}

function add(count: UsageTokenCount, bucket: AgentBucket): void {
  count.input += bucket.input;
  count.cacheRead += bucket.cacheRead;
  count.cacheWrite += bucket.cacheWrite;
  count.output += bucket.output;
  count.total += bucket.input + bucket.cacheRead + bucket.cacheWrite + bucket.output;
  count.responses += bucket.responses;
}

function bucketTotal(bucket: AgentBucket): number {
  return bucket.input + bucket.cacheRead + bucket.cacheWrite + bucket.output;
}

function modelID(bucket: AgentBucket): string {
  return `${bucket.agent}:${bucket.model}`;
}

function byTotal<T extends { id: string; total: number }>(lhs: T, rhs: T): number {
  return rhs.total - lhs.total || compareCodeUnits(lhs.id, rhs.id);
}

function monthDay(at: Date): string {
  return dateFormatter({ month: "short", day: "numeric" }).format(at);
}

export function rangeDays(range: UsageRange, now: Date): Date[] {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const count = range === "7d" ? 7 : range === "30d" ? 30 : today.getDate();
  return Array.from({ length: count }, (_, index) => new Date(today.getFullYear(), today.getMonth(), today.getDate() - (count - 1 - index)));
}

export function seriesSlots(buckets: readonly AgentBucket[]): Map<string, number> {
  const totals = new Map<string, number>();
  for (const bucket of buckets) totals.set(modelID(bucket), (totals.get(modelID(bucket)) ?? 0) + bucketTotal(bucket));
  const ranked = [...totals].map(([id, total]) => ({ id, total })).sort(byTotal).slice(0, SERIES_SLOTS);
  return new Map(ranked.map((entry, index) => [entry.id, index + 1]));
}

function projectOf(path: string, home: string): { id: string; label: string; detail?: string } {
  if (path === "") return { id: "", label: t("No folder info"), detail: t("The record doesn't say which folder") };
  if (TEMP_CWD.test(path)) return { id: TEMP_ID, label: t("Temporary folder"), detail: t("Evals and temporary runs") };
  const root = WORKTREE.exec(path)?.[1] ?? path;
  const shown = root === home ? "~" : root.startsWith(`${home}/`) ? `~${root.slice(home.length)}` : root;
  return { id: root, label: lastPathComponent(root), detail: shown };
}

export function tokenSummary(input: TokenSummaryInput): UsageTokensValue {
  const { buckets, range, now } = input;
  const days = rangeDays(range, now);
  const stamps = days.map((day) => localDayStamp(day));
  const first = stamps[0]!;
  const last = stamps[stamps.length - 1]!;
  const inRange = buckets.filter((bucket) => bucket.day >= first && bucket.day <= last);
  const slots = seriesSlots(buckets);

  const total = emptyCount();
  const models = new Map<string, UsageTokenCount & { id: string; label: string; agent: string }>();
  const projects = new Map<string, UsageTokenCount & { id: string; label: string; detail?: string }>();
  for (const bucket of inRange) {
    add(total, bucket);
    const id = modelID(bucket);
    let model = models.get(id);
    if (model === undefined) {
      model = { ...emptyCount(), id, label: bucket.model, agent: bucket.agent };
      models.set(id, model);
    }
    add(model, bucket);
    const place = projectOf(bucket.project, input.home);
    let project = projects.get(place.id);
    if (project === undefined) {
      project = { ...emptyCount(), ...place };
      projects.set(place.id, project);
    }
    add(project, bucket);
  }
  const share = (count: UsageTokenCount): number => (total.total === 0 ? 0 : count.total / total.total);

  const series: UsageSeriesValue[] = [...models.values()]
    .flatMap((model) => { const slot = slots.get(model.id); return slot === undefined ? [] : [{ id: model.id, label: model.label, slot }]; })
    .sort((lhs, rhs) => lhs.slot - rhs.slot);
  if ([...models.keys()].some((id) => !slots.has(id))) series.push({ id: OTHER_ID, label: t("Other"), slot: 0 });
  const column = new Map(series.map((entry, index) => [entry.id, index]));
  const perDay = new Map<string, number[]>(stamps.map((stamp) => [stamp, series.map(() => 0)]));
  for (const bucket of inRange) {
    const index = column.get(slots.has(modelID(bucket)) ? modelID(bucket) : OTHER_ID);
    const values = perDay.get(bucket.day);
    if (index !== undefined && values !== undefined) values[index] = values[index]! + bucketTotal(bucket);
  }
  const dayValues: UsageDayValue[] = days.map((day, index) => {
    const values = perDay.get(stamps[index]!)!;
    return { date: stamps[index]!, label: `${monthDay(day)} (${dateFormatter({ weekday: "short" }).format(day)})`, total: values.reduce((sum, value) => sum + value, 0), values };
  });

  const modelRows: UsageBreakdownValue[] = [...models.values()].sort(byTotal).map(({ agent, ...model }) => ({
    ...model, detail: input.agentLabel(agent), slot: slots.get(model.id) ?? 0, share: share(model),
  }));

  const ranked = [...projects.values()].sort(byTotal);
  const shown = ranked.length > PROJECT_ROWS + 1 ? ranked.slice(0, PROJECT_ROWS) : ranked;
  const projectRows: UsageBreakdownValue[] = shown.map((project) => ({ ...project, share: share(project) }));
  const folded = ranked.slice(shown.length);
  if (folded.length > 0) {
    const rest = emptyCount();
    for (const project of folded) {
      rest.input += project.input;
      rest.cacheRead += project.cacheRead;
      rest.cacheWrite += project.cacheWrite;
      rest.output += project.output;
      rest.total += project.total;
      rest.responses += project.responses;
    }
    projectRows.push({ ...rest, id: OTHER_ID, label: t("Other ({foldedCount, plural, one {# folder} other {# folders}})", { foldedCount: folded.length }), share: share(rest) });
  }

  return {
    range,
    rangeLabel: days.length === 1 ? monthDay(days[0]!) : t("{days} – {daysCount}", { days: monthDay(days[0]!), daysCount: monthDay(days[days.length - 1]!) }),
    total, series, days: dayValues, models: modelRows, projects: projectRows,
  };
}
