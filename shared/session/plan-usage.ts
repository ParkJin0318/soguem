import { intlLocale } from "../i18n.ts";

export interface PlanUsageLimit {
  label: string;
  utilization: number;
  resetsAt?: string;
}

export interface PlanUsage {
  subscription?: string;
  limits: PlanUsageLimit[];
  note?: string;
  fetchedAt: number;
}

export interface LocalTokenUsage {
  inputTokens: number;
  cacheReadTokens: number;
  outputTokens: number;
  totalTokens: number;
  turns: number;
  models: string[];
  monthLabel: string;
}

export function subscriptionLabel(raw: string | undefined): string | undefined {
  if (raw === undefined) return undefined;
  const trimmed = raw.trim();
  if (trimmed === "") return undefined;
  const lower = trimmed.toLowerCase();
  if (lower === "max") return "Claude Max";
  if (lower === "pro") return "Claude Pro";
  if (lower === "team") return "Claude Team";
  if (lower === "enterprise") return "Claude Enterprise";
  return `Claude ${trimmed}`;
}

export function planResetLabel(resetsAt: string): string {
  const at = new Date(resetsAt);
  if (Number.isNaN(at.getTime())) return resetsAt;
  return at.toLocaleString(intlLocale(), { month: "long", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
}
