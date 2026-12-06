import { jarr, jbool, jget, jint, jstr, type JSONValue } from "./json-value.ts";
import { formatFixed } from "../strings.ts";
import { t } from "../i18n.ts";

const CONTEXT_USAGE_KINDS = [
  "used",
  "deferred",
  "buffer",
  "free",
] as const;
export type ContextUsageKind = (typeof CONTEXT_USAGE_KINDS)[number];

export type ContextUsageRole =
  | "systemPrompt" | "systemTools" | "mcpTools" | "memory" | "skills" | "agents" | "messages" | "other" | "buffer" | "free";

export interface ContextUsageCategory {
  name: string;
  tokens: number;
  kind: ContextUsageKind;
}

export function categoryRole(category: ContextUsageCategory): ContextUsageRole {
  if (category.kind === "buffer") return "buffer";
  if (category.kind === "free") return "free";
  const name = category.name;
  if (name === "System prompt") return "systemPrompt";
  if (name.startsWith("System tools")) return "systemTools";
  if (name.startsWith("MCP tools")) return "mcpTools";
  if (name === "Memory files") return "memory";
  if (name === "Skills") return "skills";
  if (name === "Custom agents") return "agents";
  if (name === "Messages") return "messages";
  return "other";
}

const categoryLabels = (): Record<string, string> => ({
  "System prompt": t("System prompt"),
  "System tools": t("System tools"),
  "System tools (deferred)": t("Deferred tools"),
  "MCP tools": t("MCP tools"),
  "MCP tools (deferred)": t("Deferred MCP tools"),
  "Memory files": t("Memory files"),
  Skills: t("Skills"),
  "Custom agents": t("Agents"),
  Messages: t("Messages"),
  "Autocompact buffer": t("Autocompact buffer"),
  "Free space": t("Free space"),
});

export function categoryLabel(category: ContextUsageCategory): string {
  const labels = categoryLabels();
  return Object.hasOwn(labels, category.name) ? labels[category.name]! : category.name;
}

export interface ContextUsage {
  categories: ContextUsageCategory[];
  totalTokens: number;
  maxTokens: number;
  autoCompactThreshold?: number;
  isAutoCompactEnabled: boolean;
}

export function contextUsageFromResponse(json: JSONValue): ContextUsage | undefined {
  const items = jarr(jget(json, "categories"));
  const max = jint(jget(json, "maxTokens"));
  if (items === undefined || max === undefined || max <= 0) return undefined;
  const categories: ContextUsageCategory[] = [];
  for (const item of items) {
    const name = jstr(jget(item, "name"));
    const tokens = jint(jget(item, "tokens"));
    if (name === undefined || tokens === undefined) continue;
    const raw = jstr(jget(item, "kind")) ?? "";
    const kind: ContextUsageKind = (CONTEXT_USAGE_KINDS as readonly string[]).includes(raw)
      ? (raw as ContextUsageKind)
      : jbool(jget(item, "isDeferred")) === true ? "deferred" : "used";
    categories.push({ name, tokens, kind });
  }
  return {
    categories,
    totalTokens: jint(jget(json, "totalTokens")) ?? 0,
    maxTokens: max,
    autoCompactThreshold: jint(jget(json, "autoCompactThreshold")),
    isAutoCompactEnabled: jbool(jget(json, "isAutoCompactEnabled")) ?? false,
  };
}

export function usageFraction(usage: ContextUsage): number {
  return Math.min(1, usage.totalTokens / usage.maxTokens);
}

export function barSegments(usage: ContextUsage): ContextUsageCategory[] {
  return [
    ...usage.categories.filter((category) => category.kind === "used" && category.tokens > 0),
    ...usage.categories.filter((category) => category.kind === "buffer" && category.tokens > 0),
  ];
}

export function listedCategories(usage: ContextUsage): ContextUsageCategory[] {
  return usage.categories.filter((category) => category.tokens > 0);
}

export function categoryShare(usage: ContextUsage, category: ContextUsageCategory): number {
  return category.tokens / usage.maxTokens;
}

export function tokensLabel(value: number): string {
  const trimmed = (number: number): string => {
    const text = formatFixed(number, 1);
    return text.endsWith(".0") ? text.slice(0, -2) : text;
  };
  if (value >= 1_000_000) return `${trimmed(value / 1_000_000)}M`;
  if (value >= 10_000) return `${Math.round(value / 1000)}k`;
  if (value >= 1000) return `${trimmed(value / 1000)}k`;
  return `${value}`;
}
