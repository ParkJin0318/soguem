import { newID } from "../time.ts";
import { composeAttachments, splitAttachments, type AttachedFile, type AttachedSnippet } from "./attachments.ts";
import type {
  SessionCommand, SessionConfigOption, SessionCost, SubagentLaunch, ToolDiff, ToolInputFacts, ToolLocation, ToolProgress, SessionMode, RateLimit, ToolKind, AgentKind, ImageAttachment,
} from "./agent-protocol.ts";
import type { BackgroundTask } from "./background-task.ts";
import type { CommandCard } from "./command-card.ts";
import type { ContextUsage } from "./context-usage.ts";
import type { JSONValue } from "./json-value.ts";
import type { McpServerState } from "./session-panel.ts";
import type { PendingInteraction } from "./pending-interaction.ts";
import type { TaskEntry } from "./task-entry.ts";

export interface ConversationModel {
  items: ConversationItem[];
  pending: PendingInteraction[];
  tasks: TaskEntry[];
  status: LiveSessionStatus;
  queued: QueuedMessage[];
  background: readonly BackgroundTask[];
  revision: number;

  indexByID: Map<string, number>;
  streamingItemID?: string;
  streamingMessageID?: string;
  streamingParentID?: string;
  compactionID?: string;
  images: Map<string, StoredImage>;
  askedToolIDs: Set<string>;
  turnToolIDs?: Set<string>;
  replaying?: boolean;
}

export const USER_SHELL_TOOL = "UserShell";

export function newConversationModel(): ConversationModel {
  return {
    items: [], pending: [], tasks: [], status: newLiveSessionStatus(), queued: [], background: [], revision: 0,
    indexByID: new Map(), askedToolIDs: new Set(), images: new Map(),
  };
}

export function cloneModel(model: ConversationModel): ConversationModel {
  return {
    ...model,
    items: [...model.items],
    pending: [...model.pending],
    tasks: [...model.tasks],
    status: { ...model.status },
    queued: [...model.queued],
    indexByID: new Map(model.indexByID),
    askedToolIDs: new Set(model.askedToolIDs),
    ...(model.turnToolIDs !== undefined ? { turnToolIDs: new Set(model.turnToolIDs) } : {}),
  };
}

export function itemByID(model: ConversationModel, id: string): ConversationItem | undefined {
  const index = model.indexByID.get(id);
  return index === undefined ? undefined : model.items[index];
}

export interface ImageRef {
  id: string;
  mediaType: string;
}

export interface StoredImage {
  mediaType: string;
  data: string;
}

const IMAGE_BUDGET = 64 * 1024 * 1024;

export function storeImage(model: ConversationModel, id: string, image: StoredImage): ImageRef {
  model.images.set(id, image);
  let total = 0;
  for (const stored of model.images.values()) total += stored.data.length;
  for (const key of model.images.keys()) {
    if (total <= IMAGE_BUDGET || key === id) break;
    total -= model.images.get(key)!.data.length;
    model.images.delete(key);
  }
  return { id, mediaType: image.mediaType };
}

export type ConversationContent =
  | { kind: "user"; text: string }
  | { kind: "assistant"; text: string; isStreaming: boolean }
  | { kind: "thinking"; text: string; isStreaming: boolean }
  | { kind: "tool"; call: ToolCall }
  | { kind: "notice"; notice: Notice }
  | { kind: "card"; card: CommandCard };

export interface ConversationItem {
  id: string;
  content: ConversationContent;
  startedAt?: number;
  finishedAt?: number;
  imageCount: number;
  images?: ImageRef[];
  files?: AttachedFile[];
  snippets?: AttachedSnippet[];
  messageID?: string;
  parentToolUseID?: string;
  carried?: true;
}

export function hasOwnUserTurn(items: readonly ConversationItem[]): boolean {
  return items.some((item) => item.content.kind === "user" && item.carried !== true);
}

export function newConversationItem(
  init: Partial<ConversationItem> & Pick<ConversationItem, "id" | "content">,
): ConversationItem {
  return { imageCount: 0, ...init };
}

export function itemDuration(item: ConversationItem): number | undefined {
  if (item.startedAt === undefined || item.finishedAt === undefined) return undefined;
  return Math.max(0, (item.finishedAt - item.startedAt) / 1000);
}

export type ToolCallState =
  | "composing"
  | "running"
  | "awaitingDecision"
  | "succeeded"
  | "failed";

export interface ToolCall {
  toolUseID: string;
  name: string;
  kind?: ToolKind;
  title?: string;
  input: JSONValue;
  facts?: ToolInputFacts;
  partialInput: string;
  result?: string;
  resultMeta?: JSONValue;
  resultImages?: ImageRef[];
  diffs?: ToolDiff[];
  locations?: ToolLocation[];
  progress?: ToolProgress;
  subagent?: SubagentLaunch;
  state: ToolCallState;
}

export function newToolCall(init: Partial<ToolCall> & Pick<ToolCall, "toolUseID" | "name">): ToolCall {
  return { input: {}, partialInput: "", state: "running", ...init };
}

export type NoticeKind =
  | "interrupted"
  | "compacted"
  | "info"
  | "warning"
  | "error"
  | "denied"
  | "turnStats"
  | "ended";

export interface Notice {
  kind: NoticeKind;
  text: string;
}

export interface LiveSessionStatus {
  agent?: AgentKind;
  sessionID?: string;
  model?: string;
  effort?: string;
  permissionMode?: string;
  modes: SessionMode[];
  configOptions: SessionConfigOption[];
  commands: SessionCommand[];
  contextUsage?: ContextUsage;
  isTurnActive: boolean;
  turnStartedAt?: number;
  exitCode?: number;
  cwd?: string;
  sessionTitle?: string;
  isStarting?: boolean;
  cost?: SessionCost;
  rateLimit?: RateLimit;
  isCompacting?: boolean;
  promptSuggestion?: string;
  mcpServers?: McpServerState[];
}

export function newLiveSessionStatus(): LiveSessionStatus {
  return { modes: [], configOptions: [], commands: [], isTurnActive: false };
}

export function hasExited(status: LiveSessionStatus): boolean {
  return status.exitCode !== undefined;
}

export interface QueuedMessage {
  id: string;
  text: string;
  images: ImageAttachment[];
}

export function newQueuedMessage(init: Partial<QueuedMessage> & Pick<QueuedMessage, "text">): QueuedMessage {
  return { id: newID(), images: [], ...init };
}

export function mergedQueued(messages: QueuedMessage[]): { text: string; images: ImageAttachment[] } {
  const parts = messages.map((message) => splitAttachments(message.text));
  return {
    text: composeAttachments(
      parts.map((part) => part.text).filter((text) => text !== "").join("\n\n"),
      parts.flatMap((part) => part.files),
      parts.flatMap((part) => part.snippets),
    ),
    images: messages.flatMap((message) => message.images),
  };
}
