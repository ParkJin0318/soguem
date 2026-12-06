import type { BackgroundTask } from "./background-task.ts";
import type { ConversationItem, ConversationModel, ToolCall } from "./conversation-model.ts";
import { ToolCatalog } from "./tool-catalog.ts";
import { t } from "../i18n.ts";

export type BackgroundWorkState = "running" | "done" | "stopped" | "failed";

export interface BackgroundWorkRow {
  id: string;
  toolUseID?: string;
  parentToolUseID?: string;
  kind: "subagent" | "task";
  badge: string;
  title: string;
  detail?: string;
  state: BackgroundWorkState;
  opensTranscript: boolean;
  canStop: boolean;
  span?: { start: number; end?: number };
}

export interface BackgroundTaskList {
  running: BackgroundWorkRow[];
  finished: BackgroundWorkRow[];
}

export function isSubagentCall(call: ToolCall): boolean {
  return call.subagent !== undefined;
}

function subagentBadge(call: ToolCall): string {
  return call.subagent?.type ?? t("Subagent");
}

function subagentTitle(call: ToolCall): string {
  const task = call.subagent?.task;
  if (task !== undefined && task.trim() !== "") return task.trim().split("\n")[0]!.slice(0, 120);
  const shown = ToolCatalog.display(call);
  return shown.target ?? call.title ?? t("Subagent");
}

function toolStateToWorkState(call: ToolCall): BackgroundWorkState {
  switch (call.state) {
    case "composing":
    case "running":
    case "awaitingDecision":
      return "running";
    case "failed":
      return "failed";
    case "succeeded":
      return "done";
  }
}

function taskStateToWorkState(state: BackgroundTask["state"]): BackgroundWorkState {
  switch (state) {
    case "running": return "running";
    case "completed": return "done";
    case "failed": return "failed";
    case "stopped": return "stopped";
  }
}

function subagentRow(item: ConversationItem, call: ToolCall, childCount: number): BackgroundWorkRow {
  const state = toolStateToWorkState(call);
  const span = item.startedAt === undefined ? undefined : {
    start: item.startedAt,
    ...(item.finishedAt !== undefined ? { end: item.finishedAt } : {}),
  };
  return {
    id: `agent:${call.toolUseID}`,
    toolUseID: call.toolUseID,
    ...(item.parentToolUseID !== undefined ? { parentToolUseID: item.parentToolUseID } : {}),
    kind: "subagent",
    badge: subagentBadge(call),
    title: subagentTitle(call),
    ...(childCount > 0 ? { detail: t("{childCount, plural, one {# item} other {# items}}", { childCount }) } : {}),
    state,
    opensTranscript: true,
    canStop: false,
    ...(span !== undefined ? { span } : {}),
  };
}

function backgroundRow(task: BackgroundTask, parentByToolID: ReadonlyMap<string, string>): BackgroundWorkRow {
  const state = taskStateToWorkState(task.state);
  const parent = task.toolUseID === undefined ? undefined : parentByToolID.get(task.toolUseID);
  return {
    id: task.id,
    ...(task.toolUseID !== undefined ? { toolUseID: task.toolUseID } : {}),
    ...(parent !== undefined ? { parentToolUseID: parent } : {}),
    kind: "task",
    badge: t("Background"),
    title: task.title,
    ...(task.summary !== undefined && task.summary !== "" ? { detail: task.summary } : {}),
    state,
    opensTranscript: false,
    canStop: state === "running",
    span: {
      start: task.startedAt,
      ...(task.finishedAt !== undefined ? { end: task.finishedAt } : {}),
    },
  };
}

export function backgroundTaskList(model: Pick<ConversationModel, "items" | "background">): BackgroundTaskList | undefined {
  const childCounts = new Map<string, number>();
  const parentByToolID = new Map<string, string>();
  for (const item of model.items) {
    if (item.parentToolUseID !== undefined) {
      childCounts.set(item.parentToolUseID, (childCounts.get(item.parentToolUseID) ?? 0) + 1);
      parentByToolID.set(item.id, item.parentToolUseID);
    }
  }

  const running: BackgroundWorkRow[] = [];
  const finished: BackgroundWorkRow[] = [];
  const seenToolIDs = new Set<string>();

  for (const item of model.items) {
    if (item.content.kind !== "tool") continue;
    const call = item.content.call;
    if (!isSubagentCall(call) && !childCounts.has(call.toolUseID)) continue;
    seenToolIDs.add(call.toolUseID);
    const row = subagentRow(item, call, childCounts.get(call.toolUseID) ?? 0);
    if (row.state === "running") running.push(row);
    else finished.push(row);
  }

  for (const task of model.background) {
    if (!task.backgrounded) continue;
    if (task.toolUseID !== undefined && seenToolIDs.has(task.toolUseID)) continue;
    const row = backgroundRow(task, parentByToolID);
    if (row.state === "running") running.push(row);
    else finished.push(row);
  }

  if (running.length === 0 && finished.length === 0) return undefined;
  finished.reverse();
  return { running, finished };
}

export function runningBackgroundCount(model: Pick<ConversationModel, "items" | "background">): number {
  return backgroundTaskList(model)?.running.length ?? 0;
}
