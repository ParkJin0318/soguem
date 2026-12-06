import {
  configByCategory, type SessionConfigOption, type SessionMode, type PlanEntry, type SessionUpdate, type ToolCallUpdate, type TurnUsage,
  type AgentKind, type ElicitationRequest, type ImageAttachment, type PermissionRequest,
} from "./agent-protocol.ts";
import { splitAttachments } from "./attachments.ts";
import { autoContinuationDisplay } from "./auto-continuation.ts";
import { applyBackgroundUpdate, stopBackgroundPromptDisplay, type BackgroundTaskUpdate } from "./background-task.ts";
import type { CommandCard } from "./command-card.ts";
import { turnStatsLabel } from "./conversation-presentation.ts";
import {
  USER_SHELL_TOOL, newConversationItem, newConversationModel, newToolCall, storeImage,
  type ConversationItem, type ConversationModel, type Notice, type QueuedMessage, type StoredImage, type ToolCall, type ToolCallState,
} from "./conversation-model.ts";
import { jobj, jstr, type JSONValue } from "./json-value.ts";
import type { McpServerState } from "./session-panel.ts";
import { peerPromptDisplay } from "./spawn-task.ts";
import { workerPromptDisplay } from "./delegate.ts";
import type { TaskEntry } from "./task-entry.ts";
import { ToolPresentation } from "./tool-presentation.ts";
import { splitTurnContext, type ShellRecord } from "./turn-context.ts";
import { newElicitationPending, newPermissionPending, pendingToolUseID, type PendingInteraction } from "./pending-interaction.ts";
import { append, appendNotice, finishStreaming, lastItemIsErrorNotice, lastNoticeIsInterrupt, reindex, updateTool } from "./reducer/items.ts";
import { UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME, applyPlanUpdate, completePlan } from "./turn-box.ts";
import { t } from "../i18n.ts";

export interface SessionReady {
  sessionID: string;
  agent: AgentKind;
  modes?: { current?: string; modes: SessionMode[] };
  configOptions?: SessionConfigOption[];
}

export type ConversationEvent =
  | { kind: "update"; update: SessionUpdate }
  | { kind: "sessionReady"; ready: SessionReady }
  | { kind: "replay"; active: boolean }
  | { kind: "carried"; items: readonly ConversationItem[]; images?: ReadonlyMap<string, StoredImage> }
  | { kind: "localUser"; id: string; text: string; imageCount?: number; images?: ImageAttachment[] }
  | { kind: "turnStarted" }
  | { kind: "turnEnded"; stopReason: string; usage?: TurnUsage; durationMS?: number }
  | { kind: "turnFailed"; message: string }
  | { kind: "permission"; requestID: string; request: PermissionRequest }
  | { kind: "elicitation"; requestID: string; elicitation: ElicitationRequest }
  | { kind: "pending"; pending: PendingInteraction }
  | { kind: "resolved"; requestID: string }
  | { kind: "processExited"; code: number }
  | { kind: "localNotice"; notice: Notice }
  | { kind: "localTool"; call: ToolCall }
  | { kind: "localCard"; id: string; card: CommandCard }
  | { kind: "cwd"; cwd: string }
  | { kind: "subagentReplay"; parentToolUseID: string; updates: SessionUpdate[] }
  | { kind: "mcpServers"; servers: McpServerState[] }
  | { kind: "backgroundTask"; update: BackgroundTaskUpdate }
  | { kind: "queue"; message: QueuedMessage }
  | { kind: "unqueue"; id: string };

export const ConversationReducer = {
  apply(event: ConversationEvent, model: ConversationModel, at: number = Date.now()): void {
    const firstNew = model.items.length;
    switch (event.kind) {
      case "update":
        applyUpdate(event.update, model, at);
        break;
      case "sessionReady": {
        const { ready } = event;
        model.status.sessionID = ready.sessionID;
        model.status.agent = ready.agent;
        model.status.isStarting = undefined;
        if (ready.modes !== undefined) {
          model.status.modes = ready.modes.modes;
          if (ready.modes.current !== undefined) model.status.permissionMode = ready.modes.current;
        }
        if (ready.configOptions !== undefined) applyConfigOptions(ready.configOptions, model);
        break;
      }
      case "replay":
        if (!event.active) closeStream(model);
        model.replaying = event.active ? true : undefined;
        if (!event.active) {
          finishStreaming(model);
          settleTools(model, "all", at);
          model.status.isTurnActive = false;
          model.status.turnStartedAt = undefined;
        }
        break;
      case "carried":
        for (const item of event.items) {
          if (item.content.kind === "notice" && item.content.notice.kind === "ended") continue;
          const id = model.indexByID.has(item.id) ? `${item.id}~${model.items.length}` : item.id;
          append({ ...item, id, carried: true }, model);
          for (const image of item.images ?? []) {
            const stored = event.images?.get(image.id);
            if (stored !== undefined) storeImage(model, image.id, stored);
          }
        }
        finishStreaming(model);
        settleTools(model, "all", at);
        break;
      case "turnStarted":
        closeStream(model);
        model.status.isTurnActive = true;
        model.status.turnStartedAt = at;
        model.status.promptSuggestion = undefined;
        break;
      case "localUser": {
        closeStream(model);
        const images = (event.images ?? []).map((image) => storeImage(model, image.id, {
          mediaType: image.mediaType, data: Buffer.from(image.data).toString("base64"),
        }));
        const split = splitAttachments(event.text);
        append(newConversationItem({
          id: event.id, content: { kind: "user", text: split.text }, imageCount: event.imageCount ?? images.length,
          ...(images.length > 0 ? { images } : {}),
          ...(split.files.length > 0 ? { files: split.files } : {}),
          ...(split.snippets.length > 0 ? { snippets: split.snippets } : {}),
        }), model);
        model.status.isTurnActive = true;
        model.status.turnStartedAt = at;
        model.status.promptSuggestion = undefined;
        if (COMPACT_COMMAND.test(event.text)) {
          model.status.isCompacting = true;
          model.compactionID = LOCAL_COMPACTION;
        }
        break;
      }
      case "turnEnded": {
        const startedAt = model.status.turnStartedAt;
        closeStream(model);
        finishStreaming(model);
        settleTools(model, "asked", at);
        backgroundRunningCommands(model, at);
        model.status.isTurnActive = false;
        model.status.turnStartedAt = undefined;
        if (model.compactionID === LOCAL_COMPACTION && event.stopReason === "end_turn" && !lastNoticeIsCompaction(model)) {
          appendNotice("compacted", { kind: "compacted", text: t("Compacted the conversation.") }, model);
        }
        endCompaction(model);
        switch (event.stopReason) {
          case "cancelled":
            if (!lastNoticeIsInterrupt(model)) appendNotice("interrupt", { kind: "interrupted", text: t("Interrupted.") }, model);
            break;
          case "refusal":
            appendNotice("refusal", { kind: "error", text: t("The model declined to respond to this request.") }, model);
            break;
          case "max_tokens":
            appendNotice("max-tokens", { kind: "error", text: t("The reply was cut off at the output limit.") }, model);
            break;
          case "max_turn_requests":
            appendNotice("max-turns", { kind: "error", text: t("Stopped at the maximum number of requests for one turn.") }, model);
            break;
          default: {
            const duration = event.durationMS ?? (startedAt === undefined ? undefined : at - startedAt);
            const text = turnStatsLabel({
              durationMS: duration, inputTokens: event.usage?.inputTokens, cachedReadTokens: event.usage?.cachedReadTokens, outputTokens: event.usage?.outputTokens,
            });
            if (text !== undefined) appendNotice("turn", { kind: "turnStats", text }, model);
          }
        }
        break;
      }
      case "turnFailed":
        closeStream(model);
        finishStreaming(model);
        settleTools(model, "asked", at);
        model.status.isTurnActive = false;
        model.status.turnStartedAt = undefined;
        endCompaction(model);
        if (!lastItemIsErrorNotice(model)) appendNotice("turn-error", { kind: "error", text: event.message }, model);
        break;
      case "permission": {
        if (model.pending.some((pending) => pending.requestID === event.requestID)) return;
        closeStream(model);
        const pending = newPermissionPending(event.requestID, event.request);
        model.pending.push(pending);
        const toolID = event.request.toolUseID;
        model.askedToolIDs.add(toolID);
        if (!model.indexByID.has(toolID)) {
          append(newConversationItem({
            id: toolID,
            content: {
              kind: "tool",
              call: newToolCall({
                toolUseID: toolID, name: event.request.toolName, input: event.request.input,
                ...(event.request.kind !== undefined ? { kind: event.request.kind } : {}),
                ...(event.request.title !== undefined ? { title: event.request.title } : {}),
                ...(event.request.diffs !== undefined ? { diffs: event.request.diffs } : {}),
              }),
            },
          }), model);
        }
        updateTool(toolID, model, (call) => ({
          ...call, state: "awaitingDecision",
          ...(call.diffs === undefined && event.request.diffs !== undefined && event.request.diffs.length > 0 ? { diffs: event.request.diffs } : {}),
        }));
        break;
      }
      case "elicitation":
        if (model.pending.some((pending) => pending.requestID === event.requestID)) return;
        model.pending.push(newElicitationPending(event.requestID, event.elicitation));
        break;
      case "pending":
        if (model.pending.some((pending) => pending.requestID === event.pending.requestID)) return;
        model.pending.push(event.pending);
        break;
      case "resolved": {
        const index = model.pending.findIndex((pending) => pending.requestID === event.requestID);
        if (index === -1) return;
        const [resolved] = model.pending.splice(index, 1);
        const toolID = resolved === undefined ? undefined : pendingToolUseID(resolved);
        if (toolID !== undefined) {
          updateTool(toolID, model, (call) => (call.state === "awaitingDecision" ? { ...call, state: "running" } : call));
        }
        break;
      }
      case "localNotice":
        closeStream(model);
        append(newConversationItem({
          id: `local-notice-${model.revision}-${model.items.length}`, content: { kind: "notice", notice: event.notice },
        }), model);
        break;
      case "localTool":
        closeStream(model);
        append(newConversationItem({ id: event.call.toolUseID, content: { kind: "tool", call: event.call }, finishedAt: at }), model);
        break;
      case "localCard": {
        const index = model.indexByID.get(event.id);
        const existing = index === undefined ? undefined : model.items[index];
        if (index !== undefined && existing !== undefined) {
          model.items[index] = { ...existing, content: { kind: "card", card: event.card } };
          break;
        }
        closeStream(model);
        append(newConversationItem({ id: event.id, content: { kind: "card", card: event.card }, startedAt: at }), model);
        break;
      }
      case "cwd":
        model.status.cwd = event.cwd;
        break;
      case "mcpServers":
        if (JSON.stringify(model.status.mcpServers ?? []) === JSON.stringify(event.servers)) return;
        model.status.mcpServers = event.servers;
        break;
      case "backgroundTask":
        model.background = applyBackgroundUpdate(model.background, event.update, at);
        break;
      case "subagentReplay":
        replaySubagent(event.parentToolUseID, event.updates, model, at);
        break;
      case "queue":
        model.queued.push(event.message);
        break;
      case "unqueue":
        model.queued = model.queued.filter((message) => message.id !== event.id);
        break;
      case "processExited":
        model.status.exitCode = event.code;
        model.status.isStarting = undefined;
        model.queued = [];
        model.status.isTurnActive = false;
        model.status.turnStartedAt = undefined;
        model.pending = [];
        model.replaying = undefined;
        model.status.promptSuggestion = undefined;
        endCompaction(model);
        for (const task of model.background) {
          if (task.state === "running") model.background = applyBackgroundUpdate(model.background, { id: task.id, state: "stopped" }, at);
        }
        closeStream(model);
        finishStreaming(model);
        settleTools(model, "all", at);
        append(newConversationItem({
          id: `exit-${model.revision}`,
          content: { kind: "notice", notice: { kind: "ended", text: exitText(event.code) } },
        }), model);
        break;
    }
    for (let index = firstNew; index < model.items.length; index += 1) {
      const item = model.items[index]!;
      if (item.startedAt === undefined) model.items[index] = { ...item, startedAt: at };
    }
    model.revision += 1;
  },

  replay(updates: SessionUpdate[]): ConversationModel {
    const model = newConversationModel();
    ConversationReducer.apply({ kind: "replay", active: true }, model);
    for (const update of updates) ConversationReducer.apply({ kind: "update", update }, model);
    ConversationReducer.apply({ kind: "replay", active: false }, model);
    return model;
  },
};

const COMPACT_COMMAND = /^\/compact(\s|$)/;
const LOCAL_COMPACTION = "local";

function exitText(code: number): string {
  return code === 0 ? t("The session has ended.") : t("The session process exited with code {code}.", { code });
}

function applyUpdate(update: SessionUpdate, model: ConversationModel, now: number): void {
  switch (update.kind) {
    case "userText": {
      if (model.replaying !== true) return;
      const open = streamingItem(model);
      if (open?.content.kind === "user" && (update.messageID === undefined || open.messageID === undefined || open.messageID === update.messageID)) {
        replaceItem(model, open.id, {
          ...open, content: { kind: "user", text: open.content.text + update.text },
          ...(open.messageID === undefined && update.messageID !== undefined ? { messageID: update.messageID } : {}),
        });
        return;
      }
      closeStream(model);
      const id = `user-${model.revision}-${model.items.length}`;
      append(newConversationItem({
        id, content: { kind: "user", text: update.text }, ...(update.messageID !== undefined ? { messageID: update.messageID } : {}),
      }), model);
      model.streamingItemID = id;
      return;
    }
    case "userFile": {
      if (model.replaying !== true) return;
      const file = { path: update.path, directory: update.directory };
      const open = streamingItem(model);
      if (open?.content.kind === "user") {
        replaceItem(model, open.id, { ...open, files: [...(open.files ?? []), file] });
        return;
      }
      closeStream(model);
      const itemID = `user-${model.revision}-${model.items.length}`;
      append(newConversationItem({ id: itemID, content: { kind: "user", text: "" }, files: [file] }), model);
      model.streamingItemID = itemID;
      return;
    }
    case "userImage": {
      if (model.replaying !== true) return;
      const open = streamingItem(model);
      const id = `image-${model.revision}-${model.items.length}`;
      const ref = storeImage(model, id, { mediaType: update.mediaType, data: update.data });
      if (open?.content.kind === "user") {
        replaceItem(model, open.id, { ...open, images: [...(open.images ?? []), ref], imageCount: open.imageCount + 1 });
        return;
      }
      closeStream(model);
      const itemID = `user-${model.revision}-${model.items.length}`;
      append(newConversationItem({ id: itemID, content: { kind: "user", text: "" }, images: [ref], imageCount: 1 }), model);
      model.streamingItemID = itemID;
      return;
    }
    case "interrupted":
      if (model.replaying !== true) return;
      closeStream(model);
      if (!lastNoticeIsInterrupt(model)) appendNotice("interrupt", { kind: "interrupted", text: t("Interrupted.") }, model);
      return;
    case "userRecorded": {
      let target: number | undefined;
      for (let index = model.items.length - 1; index >= 0; index -= 1) {
        const item = model.items[index]!;
        if (item.content.kind !== "user" || item.parentToolUseID !== undefined) continue;
        if (item.messageID !== undefined) break;
        target = index;
      }
      if (target !== undefined) model.items[target] = { ...model.items[target]!, messageID: update.messageID };
      return;
    }
    case "agentText":
      appendStreamed("assistant", update.text, update.messageID, update.parentToolUseID, model);
      return;
    case "thought":
      appendStreamed("thinking", update.text, undefined, update.parentToolUseID, model);
      return;
    case "toolCall":
      applyToolCall(update.update, update.created, model, now);
      return;
    case "commands":
      model.status.commands = update.commands;
      return;
    case "conversationReset":
      closeStream(model);
      model.status.sessionID = update.sessionID;
      if (model.replaying !== true) append(newConversationItem({ id: `reset-${model.revision}-${model.items.length}`, content: { kind: "notice", notice: { kind: "info", text: t("The agent cleared its context and started a new conversation.") } } }), model);
      break;
    case "mode":
      model.status.permissionMode = update.modeID;
      model.status.configOptions = model.status.configOptions.map((option) =>
        (option.category === "mode" || option.id === "mode" ? { ...option, currentValue: update.modeID } : option));
      return;
    case "configOptions":
      applyConfigOptions(update.options, model);
      return;
    case "sessionInfo":
      if (update.title !== undefined && update.title.trim() !== "") model.status.sessionTitle = update.title.trim();
      return;
    case "usage": {
      const known = model.status.contextUsage;
      model.status.contextUsage = update.breakdown ?? {
        categories: known?.categories ?? [], totalTokens: update.used, maxTokens: update.size,
        isAutoCompactEnabled: known?.isAutoCompactEnabled ?? false,
        ...(known?.autoCompactThreshold !== undefined ? { autoCompactThreshold: known.autoCompactThreshold } : {}),
      };
      if (update.cost !== undefined) model.status.cost = update.cost;
      if (update.rateLimit !== undefined) model.status.rateLimit = update.rateLimit;
      return;
    }
    case "plan":
      if ((model.turnToolIDs?.size ?? 0) === 0) model.tasks = planTasks(update.entries);
      return;
    case "notice": {
      closeStream(model);
      const text = update.description === undefined ? update.title : `${update.title} · ${update.description}`;
      appendNotice("agent-notice", { kind: update.severity === "error" ? "error" : update.severity === "warning" ? "warning" : "info", text }, model);
      return;
    }
    case "compaction":
      applyCompaction(update, model);
      return;
    case "suggestions":
      model.status.promptSuggestion = model.status.isTurnActive ? undefined : update.prompts[0];
      return;
    case "other":
      return;
  }
}

function toolTaskID(toolUseID: string): string {
  return `tool:${toolUseID}`;
}

function backgroundRunningCommands(model: ConversationModel, at: number): void {
  for (let index = model.items.length - 1; index >= 0; index -= 1) {
    const item = model.items[index]!;
    if (item.content.kind === "user") break;
    if (item.content.kind !== "tool" || item.parentToolUseID !== undefined) continue;
    const { call } = item.content;
    if (call.kind !== "execute" || call.state !== "running") continue;
    const command = ToolPresentation.command(call.input, call.facts);
    model.background = applyBackgroundUpdate(model.background, {
      id: toolTaskID(call.toolUseID), title: (command ?? call.title ?? call.name).split("\n")[0]!.slice(0, 200), state: "running", toolUseID: call.toolUseID,
    }, item.startedAt ?? at);
  }
}

function replaySubagent(parentToolUseID: string, updates: readonly SessionUpdate[], model: ConversationModel, now: number): void {
  closeStream(model);
  const kept = model.items.filter((item) => item.parentToolUseID !== parentToolUseID);
  if (kept.length !== model.items.length) {
    model.items = kept;
    reindex(model);
  }
  for (const update of updates) {
    switch (update.kind) {
      case "agentText":
        appendStreamed("assistant", update.text, undefined, parentToolUseID, model);
        break;
      case "thought":
        appendStreamed("thinking", update.text, undefined, parentToolUseID, model);
        break;
      case "toolCall":
        if (model.indexByID.has(update.update.toolCallId) && itemParent(model, update.update.toolCallId) !== parentToolUseID) break;
        applyToolCall({ ...update.update, parentToolUseID }, true, model, now);
        break;
      default:
        break;
    }
  }
  closeStream(model);
}

function itemParent(model: ConversationModel, id: string): string | undefined {
  const index = model.indexByID.get(id);
  return index === undefined ? undefined : model.items[index]?.parentToolUseID;
}

function planTasks(entries: readonly PlanEntry[]): TaskEntry[] {
  return entries.map((entry, index): TaskEntry => ({ id: `plan-${index}`, subject: entry.content, status: entry.status }));
}

function applyCompaction(update: Extract<SessionUpdate, { kind: "compaction" }>, model: ConversationModel): void {
  switch (update.status) {
    case "in_progress":
      model.status.isCompacting = true;
      model.compactionID = update.id;
      return;
    case "completed":
      closeStream(model);
      model.status.isCompacting = undefined;
      model.compactionID = undefined;
      if (!lastNoticeIsCompaction(model)) appendNotice("compacted", { kind: "compacted", text: t("Compacted the conversation.") }, model);
      return;
    case "failed":
      closeStream(model);
      model.status.isCompacting = undefined;
      model.compactionID = undefined;
      appendNotice("compact-failed", { kind: "error", text: update.error === undefined ? t("Couldn't compact the conversation.") : t("Couldn't compact the conversation · {error}", { error: update.error }) }, model);
      return;
    case "cancelled":
      endCompaction(model);
      return;
  }
}

function lastNoticeIsCompaction(model: ConversationModel): boolean {
  for (let index = model.items.length - 1; index >= 0; index -= 1) {
    const content = model.items[index]!.content;
    if (content.kind === "notice" && content.notice.kind === "compacted") return true;
    if (content.kind === "user") return false;
  }
  return false;
}

function endCompaction(model: ConversationModel): void {
  model.status.isCompacting = undefined;
  model.compactionID = undefined;
}

function applyConfigOptions(options: SessionConfigOption[], model: ConversationModel): void {
  model.status.configOptions = options;
  const modelOption = configByCategory(options, "model");
  if (modelOption !== undefined) model.status.model = modelOption.currentValue;
  const effort = configByCategory(options, "thought_level");
  model.status.effort = effort?.currentValue;
  const mode = configByCategory(options, "mode");
  if (mode !== undefined) model.status.permissionMode = mode.currentValue;
}

function streamingItem(model: ConversationModel): ConversationItem | undefined {
  const id = model.streamingItemID;
  if (id === undefined) return undefined;
  const index = model.indexByID.get(id);
  return index === undefined ? undefined : model.items[index];
}

function replaceItem(model: ConversationModel, id: string, item: ConversationItem): void {
  const index = model.indexByID.get(id);
  if (index !== undefined) model.items[index] = item;
}

function closeStream(model: ConversationModel): void {
  const open = streamingItem(model);
  if (open !== undefined && (open.content.kind === "assistant" || open.content.kind === "thinking") && open.content.isStreaming) {
    replaceItem(model, open.id, { ...open, content: { ...open.content, isStreaming: false } });
  } else if (open?.content.kind === "user" && model.replaying === true) {
    settleReplayedUser(model, open, open.content.text);
  }
  model.streamingItemID = undefined;
  model.streamingMessageID = undefined;
  model.streamingParentID = undefined;
}

function replayedUser(item: ConversationItem, own: string): ConversationItem {
  const display = autoContinuationDisplay(own) ?? peerPromptDisplay(own) ?? workerPromptDisplay(own) ?? stopBackgroundPromptDisplay(own);
  if (display !== undefined) return { ...item, content: { kind: "user", text: display } };
  const split = splitAttachments(own);
  if (split.files.length === 0 && split.snippets.length === 0) {
    return item.content.kind === "user" && item.content.text === own ? item : { ...item, content: { kind: "user", text: own } };
  }
  return {
    ...item, content: { kind: "user", text: split.text },
    ...(split.files.length > 0 ? { files: [...(item.files ?? []), ...split.files] } : {}),
    ...(split.snippets.length > 0 ? { snippets: [...(item.snippets ?? []), ...split.snippets] } : {}),
  };
}

function replayedShell(id: string, record: ShellRecord, at: number | undefined): ConversationItem {
  return newConversationItem({
    id, ...(at !== undefined ? { startedAt: at, finishedAt: at } : {}),
    content: {
      kind: "tool",
      call: newToolCall({
        toolUseID: id, name: USER_SHELL_TOOL, kind: "execute", input: { command: record.command }, state: "succeeded",
        result: [record.stdout, record.stderr].filter((part) => part !== "").join("\n"),
      }),
    },
  });
}

function settleReplayedUser(model: ConversationModel, open: ConversationItem, text: string): void {
  const index = model.indexByID.get(open.id);
  if (index === undefined) return;
  const context = splitTurnContext(text);
  const item = replayedUser(open, context.text);
  const empty = item.content.kind === "user" && item.content.text.trim() === "" && item.imageCount === 0
    && (item.files?.length ?? 0) === 0 && (item.snippets?.length ?? 0) === 0;
  if (context.shells.length === 0 && !empty) {
    model.items[index] = item;
    return;
  }
  const shells = context.shells.map((record, order) => replayedShell(`shell-${open.id}-${order}`, record, open.startedAt));
  model.items.splice(index, 1, ...shells, ...(empty ? [] : [item]));
  reindex(model);
}

function appendStreamed(
  kind: "assistant" | "thinking", text: string, messageID: string | undefined, parentToolUseID: string | undefined, model: ConversationModel,
): void {
  const open = streamingItem(model);
  const sameMessage = messageID === undefined || model.streamingMessageID === undefined || messageID === model.streamingMessageID;
  if (open !== undefined && open.content.kind === kind && sameMessage && open.parentToolUseID === parentToolUseID) {
    replaceItem(model, open.id, { ...open, content: { kind, text: open.content.text + text, isStreaming: true } });
    if (messageID !== undefined) model.streamingMessageID = messageID;
    return;
  }
  closeStream(model);
  if (kind === "assistant" && parentToolUseID === undefined && model.replaying !== true) backgroundRunningCommands(model, Date.now());
  const id = `${kind}-${model.revision}-${model.items.length}`;
  append(newConversationItem({
    id, content: { kind, text, isStreaming: true }, ...(parentToolUseID !== undefined ? { parentToolUseID } : {}),
    ...(kind === "assistant" && messageID !== undefined && parentToolUseID === undefined ? { messageID } : {}),
  }), model);
  model.streamingItemID = id;
  if (messageID !== undefined) model.streamingMessageID = messageID;
  if (parentToolUseID !== undefined) model.streamingParentID = parentToolUseID;
}

function toolState(status: ToolCallUpdate["status"], previous: ToolCallState | undefined): ToolCallState {
  switch (status) {
    case "completed": return "succeeded";
    case "failed": return "failed";
    case "in_progress": return previous === "awaitingDecision" ? previous : "running";
    case "pending":
    case undefined:
      return previous ?? "running";
  }
}

function resultText(update: ToolCallUpdate): string | undefined {
  if (update.text !== undefined) return update.text;
  const raw = update.rawOutput;
  if (typeof raw === "string") return raw;
  const output = jstr(jobj(raw)?.output as JSONValue | undefined);
  return output;
}

function resultImages(update: ToolCallUpdate, model: ConversationModel): Pick<ToolCall, "resultImages"> {
  const images = update.images ?? [];
  if (images.length === 0) return {};
  return { resultImages: images.map((image, index) => storeImage(model, `${update.toolCallId}:image:${index}`, image)) };
}

function applyToolCall(update: ToolCallUpdate, created: boolean, model: ConversationModel, now: number): void {
  const id = update.toolCallId;
  const index = model.indexByID.get(id);
  const existing = index === undefined ? undefined : model.items[index];
  if (existing === undefined || existing.content.kind !== "tool") {
    if (!created && model.replaying !== true && update.name === undefined && update.title === undefined) return;
    closeStream(model);
    const input = update.rawInput ?? {};
    const call = newToolCall({
      toolUseID: id, name: update.name ?? update.title ?? t("Tool"), input, state: toolState(update.status, undefined),
      ...(update.kind !== undefined ? { kind: update.kind } : {}),
      ...(update.title !== undefined ? { title: update.title } : {}),
      ...(update.diffs !== undefined ? { diffs: update.diffs } : {}),
      ...(update.locations !== undefined ? { locations: update.locations } : {}),
      ...(update.rawOutput !== undefined ? { resultMeta: update.rawOutput } : {}),
      ...(update.subagent !== undefined ? { subagent: update.subagent } : {}),
      ...(update.facts !== undefined ? { facts: update.facts } : {}),
      ...resultImages(update, model),
    });
    const result = resultText(update);
    const finished = call.state === "succeeded" || call.state === "failed";
    append(newConversationItem({
      id, content: { kind: "tool", call: { ...call, ...(result !== undefined ? { result } : {}) } }, ...(finished ? { finishedAt: now } : {}),
      ...(update.parentToolUseID !== undefined ? { parentToolUseID: update.parentToolUseID } : {}),
    }), model);
    applyTurnTool(model.items[model.items.length - 1]!, model);
    return;
  }
  const previous = existing.content.call;
  const state = toolState(update.status, previous.state);
  const result = resultText(update);
  const input = update.rawInput ?? previous.input;
  const call: ToolCall = {
    ...previous,
    ...(update.name !== undefined && previous.name === (previous.title ?? previous.name) ? { name: update.name } : {}),
    ...(update.kind !== undefined ? { kind: update.kind } : {}),
    ...(update.title !== undefined ? { title: update.title } : {}),
    ...(update.diffs !== undefined ? { diffs: update.diffs } : {}),
    ...(update.locations !== undefined ? { locations: update.locations } : {}),
    ...(update.rawOutput !== undefined ? { resultMeta: update.rawOutput } : {}),
    ...(update.progress !== undefined ? { progress: update.progress } : {}),
    ...(update.subagent !== undefined ? { subagent: { ...previous.subagent, ...update.subagent } } : {}),
    ...(result !== undefined ? { result } : {}),
    ...resultImages(update, model),
    input,
    partialInput: state === "running" && update.status === "pending" && update.rawInput !== undefined ? JSON.stringify(update.rawInput) : "",
    state,
  };
  if (update.rawInput !== undefined) {
    if (update.facts !== undefined) call.facts = update.facts;
    else delete call.facts;
  }
  const finished = state === "succeeded" || state === "failed";
  const item: ConversationItem = { ...existing, content: { kind: "tool", call }, ...(finished && existing.finishedAt === undefined ? { finishedAt: now } : {}) };
  model.items[index!] = item;
  if (finished) {
    model.background = applyBackgroundUpdate(model.background, {
      id: toolTaskID(id), state: state === "failed" ? "failed" : "completed",
      ...(call.result !== undefined && call.result.trim() !== "" ? { summary: call.result.trim().split("\n").at(-1)!.slice(0, 200) } : {}),
    }, now);
  }
  applyTurnTool(item, model);
}

function applyTurnTool(item: ConversationItem, model: ConversationModel): void {
  if (item.content.kind !== "tool") return;
  const call = item.content.call;
  if (call.name !== UPDATE_PLAN_FULL_NAME && call.name !== WRAP_UP_FULL_NAME) return;
  if (call.state !== "succeeded" || model.turnToolIDs?.has(call.toolUseID) === true) return;
  (model.turnToolIDs ??= new Set()).add(call.toolUseID);
  if (call.name === UPDATE_PLAN_FULL_NAME) applyPlanUpdate(model.tasks, call.input);
  else completePlan(model.tasks);
}

function settleTools(model: ConversationModel, scope: "asked" | "all", at: number): void {
  const waiting = new Set(model.pending.map((pending) => pendingToolUseID(pending)));
  for (let index = 0; index < model.items.length; index += 1) {
    const item = model.items[index]!;
    if (item.content.kind !== "tool") continue;
    const { call } = item.content;
    const asked = call.state === "awaitingDecision" && !waiting.has(call.toolUseID);
    const open = call.state === "running" || call.state === "composing" || call.state === "awaitingDecision";
    if (!(scope === "all" ? open : asked)) continue;
    model.items[index] = { ...item, content: { kind: "tool", call: { ...call, state: "failed" } }, finishedAt: item.finishedAt ?? at };
  }
}
