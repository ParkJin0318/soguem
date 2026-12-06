import { SESSION_MODE, configByCategory, type ToolProgress } from "./agent-protocol.ts";
import { tokensLabel, usageFraction } from "./context-usage.ts";
import type { ConversationItem, ConversationModel, LiveSessionStatus, ToolCall } from "./conversation-model.ts";
import type { ReviewComment } from "./session-changes.ts";
import { DurationFormat } from "./transcript-layout.ts";
import { formatFixed, prefixCharacters, splitOmittingEmpty, trimWhitespaces } from "../strings.ts";
import { hourMinute, monthDay } from "../time-text.ts";
import { t } from "../i18n.ts";

export type LiveSessionPhase =
  | { kind: "ready" }
  | { kind: "working" }
  | { kind: "awaitingDecision" }
  | { kind: "exited"; code: number };

export function phaseDisplayName(phase: LiveSessionPhase): string {
  switch (phase.kind) {
    case "ready": return t("Idle");
    case "working": return t("Running");
    case "awaitingDecision": return t("Waiting for response");
    case "exited": return t("Ended");
  }
}

export function phase(model: ConversationModel): LiveSessionPhase {
  if (model.status.exitCode !== undefined) return { kind: "exited", code: model.status.exitCode };
  if (model.pending.length > 0) return { kind: "awaitingDecision" };
  if (model.status.isTurnActive) return { kind: "working" };
  return { kind: "ready" };
}

export function displayTitle(model: ConversationModel, fallback: string): string {
  const title = model.status.sessionTitle;
  if (title !== undefined && trimWhitespaces(title) !== "") return prefixCharacters(trimWhitespaces(title), 48);
  for (const item of model.items) {
    if (item.content.kind !== "user") continue;
    const line = splitOmittingEmpty(item.content.text, "\n")[0] ?? "";
    const trimmed = trimWhitespaces(line);
    if (trimmed !== "") return prefixCharacters(trimmed, 48);
  }
  return fallback;
}

export function displayItems(model: ConversationModel): ConversationItem[] {
  return model.items.filter((item) => {
    if (item.content.kind === "thinking") return item.content.isStreaming || item.content.text !== "";
    return true;
  });
}

function contextWindow(status: LiveSessionStatus): number {
  return status.contextUsage?.maxTokens ?? 200_000;
}

export function contextWindowLabel(status: LiveSessionStatus): string {
  const tokens = tokensLabel(contextWindow(status));
  return t("{tokens} tokens", { tokens });
}

export function contextFraction(status: LiveSessionStatus): number | undefined {
  return status.contextUsage === undefined ? undefined : usageFraction(status.contextUsage);
}

export function autoCompactWarning(status: LiveSessionStatus): { text: string; urgent: boolean } | undefined {
  const fraction = contextFraction(status);
  if (fraction === undefined || fraction < 0.9) return undefined;
  const percent = Math.round(fraction * 100);
  return { text: t("Context is {percent}% full · Run /compact to compact it", { percent }), urgent: fraction >= 0.97 };
}

const rateLimitWindows = (): Record<string, string> => ({
  five_hour: t("5-hour"), seven_day: t("weekly"), seven_day_opus: t("weekly Opus"),
  seven_day_sonnet: t("weekly Sonnet"), overage: t("extra usage"),
});

function resetLabel(resetsAt: number | undefined, now: number): string | undefined {
  if (resetsAt === undefined) return undefined;
  const at = new Date(resetsAt * 1000);
  const today = new Date(now);
  const time = hourMinute(at.getHours(), at.getMinutes());
  const sameDay = at.getFullYear() === today.getFullYear() && at.getMonth() === today.getMonth() && at.getDate() === today.getDate();
  return sameDay ? time : t("{at}, {time}", { at: monthDay(at), time });
}

export function rateLimitWarning(status: LiveSessionStatus, now: number = Date.now()): { text: string; urgent: boolean } | undefined {
  const limit = status.rateLimit;
  if (limit === undefined) return undefined;
  if (limit.status === "allowed") return limit.usingOverage === true ? { text: t("Using extra usage"), urgent: false } : undefined;
  const window = limit.window === undefined ? t("plan") : rateLimitWindows()[limit.window] ?? limit.window;
  const reset = resetLabel(limit.resetsAt, now);
  const tail = reset === undefined ? "" : t(" · Resets at {reset}", { reset });
  if (limit.status === "rejected") return { text: t("Reached the {window} limit{tail}", { window, tail }), urgent: true };
  const used = limit.utilization === undefined ? undefined : `${Math.round(limit.utilization * 100)}%`;
  const overage = limit.usingOverage === true ? t(" · Using extra usage") : "";
  return {
    text: used === undefined
      ? t("Used most of the {window} limit{tail}{overage}", { window, tail, overage })
      : t("Used {used} of the {window} limit{tail}{overage}", { used, window, tail, overage }),
    urgent: false,
  };
}

export function costLabel(status: LiveSessionStatus): string | undefined {
  const cost = status.cost;
  if (cost === undefined || cost.amount <= 0) return undefined;
  const amount = cost.amount < 0.01 ? t("<0.01") : formatFixed(cost.amount, 2);
  return cost.currency === "USD" ? `$${amount}` : `${amount} ${cost.currency}`;
}

export function turnProgress(items: readonly ConversationItem[], turnStartedAt: number | undefined): { outputTokens: number; thinking: boolean } {
  if (turnStartedAt === undefined) return { outputTokens: 0, thinking: false };
  let characters = 0;
  let thinking = false;
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index]!;
    if (item.startedAt !== undefined && item.startedAt < turnStartedAt) break;
    const content = item.content;
    if (content.kind === "assistant") characters += content.text.length;
    else if (content.kind === "thinking") {
      characters += content.text.length;
      if (content.isStreaming) thinking = true;
    } else if (content.kind === "tool") {
      characters += content.call.partialInput !== "" ? content.call.partialInput.length : JSON.stringify(content.call.input).length;
    }
  }
  return { outputTokens: Math.round(characters / 4), thinking };
}

export function turnStatsLabel(stats: { durationMS?: number | undefined; inputTokens?: number | undefined; cachedReadTokens?: number | undefined; outputTokens?: number | undefined }): string | undefined {
  const parts: string[] = [];
  if (stats.durationMS !== undefined && stats.durationMS > 0) parts.push(DurationFormat.short(stats.durationMS / 1000));
  const tokens: string[] = [];
  if (stats.inputTokens !== undefined && stats.inputTokens > 0) {
    const input = tokensLabel(stats.inputTokens);
    tokens.push(t("input {input}", { input }));
  }
  if (stats.cachedReadTokens !== undefined && stats.cachedReadTokens > 0) {
    const cached = tokensLabel(stats.cachedReadTokens);
    tokens.push(t("cached {cached}", { cached }));
  }
  if (stats.outputTokens !== undefined && stats.outputTokens > 0) {
    const output = tokensLabel(stats.outputTokens);
    tokens.push(t("output {output}", { output }));
  }
  if (tokens.length > 0) parts.push(t("{tokens} tokens", { tokens: tokens.join(" · ") }));
  return parts.length === 0 ? undefined : parts.join(" · ");
}

function reviewMessageWhere(comment: { path: string; line?: number; side?: string }): string {
  if (comment.line === undefined) return comment.path;
  return comment.side === "old" ? `${comment.path}:${comment.line} (지운 줄)` : `${comment.path}:${comment.line}`;
}

export function reviewMessage(comments: readonly Omit<ReviewComment, "id">[]): string {
  const blocks = comments.map((comment) => {
    const where = reviewMessageWhere(comment);
    const quoted = trimWhitespaces(comment.lineText);
    const head = quoted === "" ? `- ${where}` : `- ${where} \`${prefixCharacters(quoted, 120)}\``;
    return `${head}\n  ${comment.text.split("\n").join("\n  ")}`;
  });
  return `변경 사항에 대한 리뷰 코멘트입니다. 하나씩 반영해 주십시오.\n\n${blocks.join("\n\n")}`;
}

export function contextLabel(status: LiveSessionStatus): string | undefined {
  if (status.contextUsage === undefined) return undefined;
  const tokens = tokensLabel(status.contextUsage.totalTokens);
  return t("{tokens} tokens", { tokens });
}

export interface Choice {
  value: string;
  label: string;
  detail?: string;
}

export function modelChoices(status: LiveSessionStatus): Choice[] {
  return (configByCategory(status.configOptions, "model")?.options ?? []).map((option) => ({
    value: option.value, label: option.name, ...(option.description !== undefined ? { detail: option.description } : {}),
  }));
}

export function effortChoices(status: LiveSessionStatus): Choice[] {
  return (configByCategory(status.configOptions, "thought_level")?.options ?? []).map((option) => ({
    value: option.value, label: LiveSessionChoices.effortLabel(option.value, option.name),
    ...(option.description !== undefined ? { detail: option.description } : {}),
  }));
}

export function modeChoices(status: LiveSessionStatus): Choice[] {
  return status.modes.map((mode) => {
    const detail = LiveSessionChoices.permissionModeDetail(mode.id) || mode.description;
    return { value: mode.id, label: LiveSessionChoices.permissionModeLabel(mode.id, mode.name), ...(detail ? { detail } : {}) };
  });
}

export function modelLabel(status: LiveSessionStatus): string | undefined {
  if (status.model === undefined) return undefined;
  const choice = modelChoices(status).find((candidate) => candidate.value === status.model);
  return choice?.label ?? LiveSessionChoices.modelLabel(status.model);
}

export function effortLevels(status: LiveSessionStatus): string[] {
  return effortChoices(status).map((choice) => choice.value);
}

export function effortLabel(status: LiveSessionStatus): string | undefined {
  if (status.effort === undefined) return undefined;
  return effortChoices(status).find((choice) => choice.value === status.effort)?.label ?? LiveSessionChoices.effortLabel(status.effort);
}

export function permissionModeLabel(status: LiveSessionStatus): string | undefined {
  if (status.permissionMode === undefined) return undefined;
  const mode = status.modes.find((candidate) => candidate.id === status.permissionMode);
  return LiveSessionChoices.permissionModeLabel(status.permissionMode, mode?.name);
}

const modeLabels = (): Record<string, string> => ({
  [SESSION_MODE.default]: t("Ask permission"),
  [SESSION_MODE.acceptEdits]: t("Auto-accept edits"),
  [SESSION_MODE.plan]: t("Plan mode"),
  [SESSION_MODE.auto]: t("Auto"),
  [SESSION_MODE.bypass]: t("Bypass permissions"),
});

const effortLabels = (): Record<string, string> => ({
  minimal: t("Minimal"), low: t("Low"), medium: t("Medium"), high: t("High"),
  xhigh: t("Extra high"), max: t("Max"),
});

export const LiveSessionChoices = {
  permissionModeDetail(mode: string): string {
    switch (mode) {
      case SESSION_MODE.default: return t("Asks every time before using a tool");
      case SESSION_MODE.acceptEdits: return t("Edits files without asking");
      case SESSION_MODE.plan: return t("Makes a plan without changing code");
      case SESSION_MODE.auto: return t("The agent decides when to ask, but asks before sending anything out");
      case SESSION_MODE.bypass: return t("Goes ahead without asking, even before sending anything out");
      default: return "";
    }
  },

  nextPermissionMode(status: LiveSessionStatus): string | undefined {
    const values = status.modes.map((mode) => mode.id);
    if (values.length === 0) return undefined;
    const index = status.permissionMode === undefined ? -1 : values.indexOf(status.permissionMode);
    return values[(index + 1) % values.length];
  },

  effortLabel(level: string, fallback?: string): string {
    const labels = effortLabels();
    return Object.hasOwn(labels, level) ? labels[level]! : (fallback ?? level);
  },

  permissionModeLabel(mode: string, fallback?: string): string {
    const labels = modeLabels();
    return Object.hasOwn(labels, mode) ? labels[mode]! : (fallback ?? mode);
  },

  modelLabel(model: string): string {
    const lowered = (model.split("[").find((part) => part !== "") ?? model).toLowerCase();
    const family = ["opus", "sonnet", "haiku", "fable"].find((name) => lowered.includes(name));
    if (family === undefined) return model;
    const afterFamily = lowered.split(family).at(-1) ?? "";
    const numbers = splitOmittingEmpty(afterFamily, "-").filter((part) => /^\p{N}{1,2}$/u.test(part));
    const version = numbers.slice(0, 2).join(".");
    const name = family.slice(0, 1).toUpperCase() + family.slice(1);
    return version === "" ? name : `${name} ${version}`;
  },
};

export type ToolRunState =
  | { kind: "composing" }
  | { kind: "running"; detail?: string }
  | { kind: "waiting" }
  | { kind: "done" }
  | { kind: "failed" };

export function toolProgressLabel(progress: ToolProgress): string | undefined {
  const activity = progress.activity?.trim().split("\n")[0] ?? "";
  const parts = [
    ...(activity !== "" ? [activity.length > 60 ? `${activity.slice(0, 59)}…` : activity] : []),
    ...(progress.toolUses !== undefined && progress.toolUses > 0 ? [t("{toolUses, plural, one {# tool use} other {# tool uses}}", { toolUses: progress.toolUses })] : []),
    ...(progress.tokens !== undefined && progress.tokens > 0 ? [t("{tokens} tokens", { tokens: tokensLabel(progress.tokens) })] : []),
  ];
  return parts.length === 0 ? undefined : parts.join(" · ");
}

export function toolRunState(call: ToolCall): ToolRunState {
  switch (call.state) {
    case "composing": return { kind: "composing" };
    case "running": {
      const detail = call.progress === undefined ? undefined : toolProgressLabel(call.progress);
      return detail === undefined ? { kind: "running" } : { kind: "running", detail };
    }
    case "awaitingDecision": return { kind: "waiting" };
    case "succeeded": return { kind: "done" };
    case "failed": return { kind: "failed" };
  }
}
