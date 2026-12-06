import type { ContextUsage } from "./context-usage.ts";

export const SESSION_CARDS = ["usage", "status", "context", "stats"] as const;
export type SessionCardName = (typeof SESSION_CARDS)[number];

export interface CardMeter {
  label: string;
  fraction: number;
  value: string;
  detail?: string;
}

export interface CardRow {
  label: string;
  value: string;
  copy?: boolean;
}

export interface CardSection {
  heading?: string;
  meters?: CardMeter[];
  rows?: CardRow[];
  note?: string;
}

export interface CardHeatmapDay {
  date: string;
  level: number;
  label: string;
}

export interface CardHeatmap {
  summary: string;
  days: CardHeatmapDay[];
  firstWeekday: number;
}

export type CardAction =
  | { kind: "copy"; label: string; text: string }
  | { kind: "command"; label: string; command: string };

export interface CommandCard {
  command: string;
  title: string;
  summary?: string;
  loading?: boolean;
  sections: CardSection[];
  context?: ContextUsage;
  heatmap?: CardHeatmap;
  actions?: CardAction[];
  empty?: string;
}

export function loadingCard(command: string, title: string): CommandCard {
  return { command, title, loading: true, sections: [] };
}

export function cardText(card: CommandCard): string {
  const lines: string[] = [card.summary === undefined ? card.title : `${card.title} · ${card.summary}`];
  for (const section of card.sections) {
    if (section.heading !== undefined) lines.push("", section.heading);
    for (const meter of section.meters ?? []) lines.push(`${meter.label}: ${meter.value}${meter.detail === undefined ? "" : ` (${meter.detail})`}`);
    for (const row of section.rows ?? []) lines.push(`${row.label}: ${row.value}`);
    if (section.note !== undefined) lines.push(section.note);
  }
  if (card.heatmap !== undefined) lines.push("", card.heatmap.summary);
  return lines.join("\n");
}

export function meterFraction(percent: number): number {
  if (!Number.isFinite(percent)) return 0;
  return Math.min(1, Math.max(0, percent / 100));
}
