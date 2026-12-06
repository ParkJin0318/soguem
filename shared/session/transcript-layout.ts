import { cardText } from "./command-card.ts";
import type { ConversationItem, ToolCall } from "./conversation-model.ts";
import { ToolCatalog } from "./tool-catalog.ts";
import { formatFixed, lastPathComponent } from "../strings.ts";
import { t } from "../i18n.ts";

export type TranscriptRow =
  | { kind: "item"; item: ConversationItem; group?: string }
  | { kind: "toolGroup"; group: ToolGroup }
  | { kind: "editSummary"; summary: EditSummary };

export function rowID(row: TranscriptRow): string {
  switch (row.kind) {
    case "item": return row.item.id;
    case "toolGroup": return `group:${row.group.id}`;
    case "editSummary": return `edits:${row.summary.id}`;
  }
}

export interface ToolGroup {
  id: string;
  items: ConversationItem[];
  summary: string;
  isRunning: boolean;
  hasFailure: boolean;
  duration?: number;
  activity?: string;
}

export interface EditSummaryFile {
  path: string;
  added: number;
  removed: number;
  calls: ToolCall[];
}

export function fileName(file: EditSummaryFile): string {
  return lastPathComponent(file.path);
}

export interface EditSummary {
  id: string;
  files: EditSummaryFile[];
}

export function editSummaryAdded(summary: EditSummary): number {
  return summary.files.reduce((total, file) => total + file.added, 0);
}

export function editSummaryRemoved(summary: EditSummary): number {
  return summary.files.reduce((total, file) => total + file.removed, 0);
}

const MINIMUM_GROUP_SIZE = 2;

export function subagentGroupID(toolUseID: string): string {
  return `sub:${toolUseID}`;
}

function makeSubagentGroup(parentID: string, children: ConversationItem[]): ToolGroup {
  const group = makeGroup(subagentGroupID(parentID), children);
  const tools = children.some(isTool);
  const streaming = children.some((item) => (item.content.kind === "assistant" || item.content.kind === "thinking") && item.content.isStreaming);
  return { ...group, summary: tools ? t("Subagent · {summary}", { summary: group.summary }) : t("Subagent's reply"), isRunning: group.isRunning || streaming };
}

function rows(all: ConversationItem[], expandedGroups: ReadonlySet<string>, turnInProgress = false): TranscriptRow[] {
  const result: TranscriptRow[] = [];
  const ids = new Set(all.map((item) => item.id));
  const children = new Map<string, ConversationItem[]>();
  const items: ConversationItem[] = [];
  for (const item of all) {
    const parent = item.parentToolUseID;
    if (parent === undefined || !ids.has(parent)) {
      items.push(item);
      continue;
    }
    const list = children.get(parent);
    if (list === undefined) children.set(parent, [item]);
    else list.push(item);
  }
  const pushItem = (item: ConversationItem): void => {
    result.push({ kind: "item", item });
    const inner = children.get(item.id);
    if (inner === undefined) return;
    const group = makeSubagentGroup(item.id, inner);
    result.push({ kind: "toolGroup", group });
    if (expandedGroups.has(group.id)) for (const child of inner) result.push({ kind: "item", item: child, group: group.id });
  };
  let run: ConversationItem[] = [];
  let turnStart: string | undefined;
  let turnEdits: ToolCall[] = [];

  const flushRun = (): void => {
    const current = run;
    run = [];
    const toolCount = current.filter(isTool).length;
    const first = current[0];
    if (toolCount < MINIMUM_GROUP_SIZE || first === undefined) {
      for (const item of current) pushItem(item);
      return;
    }
    const group = makeGroup(first.id, current);
    result.push({ kind: "toolGroup", group });
    if (expandedGroups.has(group.id)) {
      for (const item of current) result.push({ kind: "item", item, group: group.id });
    }
  };

  const flushTurn = (final: boolean): void => {
    const edits = turnEdits;
    turnEdits = [];
    if ((final && turnInProgress) || turnStart === undefined) return;
    const summary = makeEditSummary(turnStart, edits);
    if (summary !== undefined) result.push({ kind: "editSummary", summary });
  };

  for (const item of items) {
    if (item.content.kind === "user") {
      flushRun();
      flushTurn(false);
      turnStart = item.id;
      result.push({ kind: "item", item });
      continue;
    }
    if (item.content.kind === "notice" && item.content.notice.kind === "turnStats") {
      flushRun();
      flushTurn(false);
      turnStart = undefined;
      result.push({ kind: "item", item });
      continue;
    }
    if (turnStart === undefined) turnStart = item.id;
    if (item.content.kind === "tool" && isEdit(item.content.call)) {
      turnEdits.push(item.content.call);
    }
    if (isGroupable(item) && !children.has(item.id)) {
      run.push(item);
    } else {
      flushRun();
      pushItem(item);
    }
  }
  flushRun();
  flushTurn(true);
  return result;
}

function isTool(item: ConversationItem): boolean {
  return item.content.kind === "tool";
}

function isGroupable(item: ConversationItem): boolean {
  switch (item.content.kind) {
    case "thinking":
      return true;
    case "tool": {
      const call = item.content.call;
      if (call.state === "awaitingDecision") return false;
      if (ToolCatalog.isAnswerBody(call)) return false;
      return call.kind !== "switch_mode";
    }
    default:
      return false;
  }
}

function isEdit(call: ToolCall): boolean {
  return ToolCatalog.editedPath(call) !== undefined && call.state === "succeeded";
}

function makeGroup(id: string, items: ConversationItem[]): ToolGroup {
  const reads = new Set<string>();
  const edits = new Set<string>();
  let searches = 0;
  let commands = 0;
  let web = 0;
  let tasks = 0;
  let other = 0;
  let running = false;
  let failed = false;
  let activity: string | undefined;
  for (const item of items) {
    if (item.content.kind !== "tool") continue;
    const call = item.content.call;
    if (call.state === "running" || call.state === "composing") {
      running = true;
      const shown = ToolCatalog.display(call);
      activity = [shown.verb, shown.target].filter((part): part is string => part !== undefined).join(" ");
    }
    if (call.state === "failed") failed = true;
    switch (call.kind) {
      case "read":
        reads.add(ToolCatalog.callPath(call) ?? call.toolUseID);
        break;
      case "edit":
      case "delete":
      case "move":
        edits.add(ToolCatalog.callPath(call) ?? call.toolUseID);
        break;
      case "search":
        searches += 1;
        break;
      case "execute":
        commands += 1;
        break;
      case "fetch":
        web += 1;
        break;
      default:
        if (call.name === "mcp__turn__update_plan") tasks += 1;
        else other += 1;
    }
  }
  const parts: string[] = [];
  if (reads.size > 0) parts.push(t("Read {readsCount, plural, one {# file} other {# files}}", { readsCount: reads.size }));
  if (searches > 0) parts.push(t("{searches, plural, one {# search} other {# searches}}", { searches }));
  if (edits.size > 0) parts.push(t("Edited {editsCount, plural, one {# file} other {# files}}", { editsCount: edits.size }));
  if (commands > 0) parts.push(t("Ran {commands, plural, one {# command} other {# commands}}", { commands }));
  if (web > 0) parts.push(t("{web, plural, one {# web request} other {# web requests}}", { web }));
  if (tasks > 0) parts.push(t("{tasks, plural, one {# task update} other {# task updates}}", { tasks }));
  if (other > 0) parts.push(t("{other, plural, one {# tool use} other {# tool uses}}", { other }));
  if (parts.length === 0) {
    const count = items.filter(isTool).length;
    parts.push(t("{count, plural, one {# tool use} other {# tool uses}}", { count }));
  }

  const starts = items.flatMap((item) => (item.startedAt === undefined ? [] : [item.startedAt]));
  const ends = items.flatMap((item) => (item.finishedAt === undefined ? [] : [item.finishedAt]));
  const duration = running || starts.length === 0 || ends.length === 0
    ? undefined
    : Math.max(0, (Math.max(...ends) - Math.min(...starts)) / 1000);
  return {
    id, items, summary: parts.join(" · "), isRunning: running, hasFailure: failed,
    ...(duration !== undefined ? { duration } : {}),
    ...(activity !== undefined ? { activity } : {}),
  };
}

function makeEditSummary(id: string, calls: ToolCall[]): EditSummary | undefined {
  const byPath = new Map<string, EditSummaryFile>();
  for (const call of calls) {
    const path = ToolCatalog.editedPath(call);
    if (path === undefined) continue;
    const stats = ToolCatalog.diffStats(call) ?? { added: 0, removed: 0 };
    let file = byPath.get(path);
    if (file === undefined) {
      file = { path, added: 0, removed: 0, calls: [] };
      byPath.set(path, file);
    }
    file.added += stats.added;
    file.removed += stats.removed;
    file.calls.push(call);
  }
  if (byPath.size === 0) return undefined;
  return { id, files: [...byPath.values()] };
}

function folded(text: string): string {
  return text.normalize("NFC").toLowerCase();
}

function toolText(call: ToolCall): string {
  const display = ToolCatalog.display(call);
  return `${display.verb} ${display.target ?? ""} ${JSON.stringify(call.input)}`;
}

function itemText(item: ConversationItem): string {
  const content = item.content;
  switch (content.kind) {
    case "user": case "assistant": case "thinking": return content.text;
    case "tool": return toolText(content.call);
    case "notice": return content.notice.text;
    case "card": return cardText(content.card);
  }
}

function rowText(row: TranscriptRow): string {
  switch (row.kind) {
    case "item": return itemText(row.item);
    case "toolGroup": return `${row.group.summary} ${row.group.items.map(itemText).join(" ")}`;
    case "editSummary": return row.summary.files.map((file) => file.path).join(" ");
  }
}

function findRows(rows: readonly TranscriptRow[], query: string, humanOnly: boolean): number[] {
  const needle = folded(query.trim());
  if (needle === "" && !humanOnly) return [];
  const hits: number[] = [];
  rows.forEach((row, index) => {
    if (humanOnly && !(row.kind === "item" && row.item.content.kind === "user")) return;
    if (needle === "" || folded(rowText(row)).includes(needle)) hits.push(index);
  });
  return hits;
}

export const TranscriptLayout = { rows, findRows };

export const DurationFormat = {
  short(seconds: number): string {
    if (seconds < 10) return t("{seconds}s", { seconds: formatFixed(seconds, 1) });
    const total = Math.round(seconds);
    if (total < 60) return t("{total}s", { total });
    return t("{total}m {total2}s", { total: Math.floor(total / 60), total2: total % 60 });
  },
};
