import type { CardHeatmap, CardMeter, CardRow } from "../session/command-card.ts";
import { t } from "../i18n.ts";

export const USAGE_TOPIC = "usage";
export const USAGE_INTENTS = { refresh: "usage.refresh", tokens: "usage.tokens" } as const;

export interface UsagePlanValue {
  agent: string;
  label: string;
  state: "loading" | "ready" | "failed";
  subscription?: string;
  meters: CardMeter[];
  note?: string;
  fetchedAt?: string;
}

export interface UsageActivityValue {
  heatmap: CardHeatmap;
  rows: CardRow[];
}

export interface UsageStateValue {
  plans: UsagePlanValue[];
  scanning: boolean;
  scannedAt?: string;
  scanError?: string;
  activity?: UsageActivityValue;
}

export interface UsageRefreshArgs {
  force?: boolean;
}

export const USAGE_RANGES = ["7d", "30d", "month"] as const;
export type UsageRange = (typeof USAGE_RANGES)[number];
export const USAGE_RANGE_LABELS: Record<UsageRange, string> = {
  get "7d"() { return t("7 days"); },
  get "30d"() { return t("30 days"); },
  get month() { return t("This month"); },
};

export interface UsageTokensArgs {
  range: UsageRange;
}

export interface UsageTokenCount {
  input: number;
  cacheRead: number;
  cacheWrite: number;
  output: number;
  total: number;
  responses: number;
}

export interface UsageSeriesValue {
  id: string;
  label: string;
  slot: number;
}

export interface UsageDayValue {
  date: string;
  label: string;
  total: number;
  values: number[];
}

export interface UsageBreakdownValue extends UsageTokenCount {
  id: string;
  label: string;
  detail?: string;
  slot?: number;
  share: number;
}

export interface UsageTokensValue {
  range: UsageRange;
  rangeLabel: string;
  total: UsageTokenCount;
  series: UsageSeriesValue[];
  days: UsageDayValue[];
  models: UsageBreakdownValue[];
  projects: UsageBreakdownValue[];
}
