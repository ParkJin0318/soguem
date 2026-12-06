import type { BackgroundTaskList, BackgroundWorkRow, BackgroundWorkState } from "./background-work.ts";
import { clockText } from "../time-text.ts";
import { t } from "../i18n.ts";

export interface TimelineBar {
  id: string;
  toolUseID?: string;
  opensTranscript: boolean;
  title: string;
  badge: string;
  state: BackgroundWorkState;
  depth: number;
  from: number;
  to: number;
  duration: string;
  hint: string;
}

export interface TimelineTick {
  at: number;
  label: string;
}

export interface BackgroundTimeline {
  bars: TimelineBar[];
  ticks: TimelineTick[];
  gaps: TimelineTick[];
  now?: number;
  seconds: number;
  axisSeconds: number;
  peak: number;
  hidden: number;
  summary: string;
  legend: { state: BackgroundWorkState; label: string }[];
}

const GAP_FOLD_MS = 5 * 60_000;
const GAP_SHARE = 0.04;
const TICK_STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800];
const TICK_TARGET = 5;

const stateLabels = (): Record<BackgroundWorkState, string> => ({
  running: t("Running"), done: t("Done"), stopped: t("Stopped"), failed: t("Failed"),
});

interface Segment {
  start: number;
  end: number;
  folded: boolean;
}

export function elapsedLabel(seconds: number): string {
  return clockText(Math.round(seconds));
}

export function spanLabel(seconds: number): string {
  if (seconds < 10) {
    const tenths = (Math.round(seconds * 10) / 10).toFixed(1);
    return t("{tenths}s", { tenths });
  }
  const total = Math.round(seconds);
  if (total < 60) return t("{total}s", { total });
  if (total < 3600) return t("{total}m {total2}s", { total: Math.floor(total / 60), total2: total % 60 });
  return t("{total}h {total2}m", { total: Math.floor(total / 3600), total2: Math.floor((total % 3600) / 60) });
}

function treeOrder<T extends BackgroundWorkRow & { span: NonNullable<BackgroundWorkRow["span"]> }>(rows: readonly T[]): { row: T; depth: number }[] {
  const byToolID = new Map<string, T>();
  for (const row of rows) if (row.toolUseID !== undefined) byToolID.set(row.toolUseID, row);
  const children = new Map<string | undefined, T[]>();
  const sorted = [...rows].sort((a, b) => a.span.start - b.span.start);
  for (const row of sorted) {
    const parent = row.parentToolUseID !== undefined && byToolID.has(row.parentToolUseID) ? row.parentToolUseID : undefined;
    const list = children.get(parent);
    if (list === undefined) children.set(parent, [row]);
    else list.push(row);
  }
  const out: { row: T; depth: number }[] = [];
  const visit = (parent: string | undefined, depth: number) => {
    for (const row of children.get(parent) ?? []) {
      out.push({ row, depth });
      if (row.toolUseID !== undefined) visit(row.toolUseID, depth + 1);
    }
  };
  visit(undefined, 0);
  return out;
}

function segments(intervals: readonly { start: number; end: number }[]): Segment[] {
  const sorted = [...intervals].sort((a, b) => a.start - b.start);
  const busy: { start: number; end: number }[] = [];
  for (const interval of sorted) {
    const last = busy.at(-1);
    if (last !== undefined && interval.start <= last.end) last.end = Math.max(last.end, interval.end);
    else busy.push({ ...interval });
  }
  const result: Segment[] = [];
  busy.forEach((interval, index) => {
    const previous = busy[index - 1];
    if (previous !== undefined) {
      const gap = interval.start - previous.end;
      result.push({ start: previous.end, end: interval.start, folded: gap > GAP_FOLD_MS });
    }
    result.push({ start: interval.start, end: interval.end, folded: false });
  });
  return result;
}

export function backgroundTimeline(list: BackgroundTaskList, now: number, minStepSeconds?: number): BackgroundTimeline | undefined {
  const all = [...list.running, ...list.finished];
  const drawable = all.filter((row): row is BackgroundWorkRow & { span: NonNullable<BackgroundWorkRow["span"]> } => row.span !== undefined);
  if (drawable.length === 0) return undefined;
  const endOf = (row: (typeof drawable)[number]): number => Math.max(row.span.start, row.span.end ?? Math.max(now, row.span.start));
  const parts = segments(drawable.map((row) => ({ start: row.span.start, end: endOf(row) })));
  const origin = parts[0]!.start;
  const last = parts.at(-1)!.end;
  const open = parts.filter((part) => !part.folded).reduce((sum, part) => sum + (part.end - part.start), 0);
  const openLength = Math.max(open, 1000);
  const foldLength = openLength * GAP_SHARE;
  const visual = parts.reduce((sum, part) => sum + (part.folded ? foldLength : part.end - part.start), 0) || openLength;

  const place = (at: number): number => {
    let offset = 0;
    for (const part of parts) {
      const length = part.folded ? foldLength : part.end - part.start;
      if (at <= part.end) {
        const inside = part.end === part.start ? 0 : (Math.max(at, part.start) - part.start) / (part.end - part.start);
        return Math.min(1, (offset + inside * length) / visual);
      }
      offset += length;
    }
    return 1;
  };

  const fits = (candidate: number): boolean => minStepSeconds !== undefined ? candidate >= minStepSeconds : openLength / 1000 / candidate <= TICK_TARGET;
  const step = (TICK_STEPS.find(fits) ?? TICK_STEPS.at(-1)!) * 1000;
  const ticks: TimelineTick[] = [];
  for (const part of parts) {
    if (part.folded) continue;
    for (let at = origin + Math.ceil((part.start - origin) / step) * step; at <= part.end; at += step) {
      if (ticks.at(-1)?.label !== elapsedLabel((at - origin) / 1000)) ticks.push({ at: place(at), label: elapsedLabel((at - origin) / 1000) });
    }
  }
  const gaps = parts.filter((part) => part.folded).map((part) => ({
    at: place(part.start) + foldLength / visual / 2, label: spanLabel((part.end - part.start) / 1000),
  }));

  const labels = stateLabels();
  const bars = treeOrder(drawable).map(({ row, depth }): TimelineBar => {
    const end = endOf(row);
    const duration = spanLabel((end - row.span.start) / 1000);
    return {
      id: row.id, ...(row.toolUseID !== undefined ? { toolUseID: row.toolUseID } : {}), opensTranscript: row.opensTranscript === true,
      title: row.title, badge: row.badge, state: row.state, depth,
      from: place(row.span.start), to: place(end), duration,
      hint: [row.badge, labels[row.state], t("Started at {start}", { start: elapsedLabel((row.span.start - origin) / 1000) }), duration].join(" · "),
    };
  });

  const edges = drawable.flatMap((row) => [{ at: row.span.start, delta: 1 }, { at: endOf(row), delta: -1 }])
    .sort((a, b) => a.at - b.at || a.delta - b.delta);
  let running = 0;
  let peak = 0;
  for (const edge of edges) {
    running += edge.delta;
    peak = Math.max(peak, running);
  }

  const seconds = (last - origin) / 1000;
  const states = new Set(bars.map((bar) => bar.state));
  return {
    bars, ticks, gaps,
    ...(list.running.some((row) => row.span !== undefined) ? { now: place(now) } : {}),
    seconds,
    axisSeconds: visual / 1000,
    peak,
    hidden: all.length - drawable.length,
    summary: [t("{barsCount, plural, one {# task} other {# tasks}}", { barsCount: bars.length }), ...(peak > 1 ? [t("Up to {peak} at once", { peak })] : []), spanLabel(seconds)].join(" · "),
    legend: (["running", "done", "stopped", "failed"] as const).filter((state) => states.has(state)).map((state) => ({ state, label: labels[state] })),
  };
}
