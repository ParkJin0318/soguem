import { canonicalToolName, type RateLimit, type SessionCommand, type SessionUpdate, type ToolCallUpdate } from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskState, BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { ContextUsage } from "../../shared/session/context-usage.ts";
import { jarr, jbool, jget, jnum, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import type { McpServerState } from "../../shared/session/session-panel.ts";
import { t } from "../../shared/i18n.ts";
import { claudeUserLine } from "./human-turn.ts";
import { ClaudePlan, PLAN_TOOLS, contentText, inputObject, toolFacts, toolResultImages, toolResultText, withoutImageBody } from "./tools.ts";
import { queuedTurn } from "./transcript.ts";

const denialSources = (): Record<string, string> => ({
  classifier: t("Auto mode's classifier"), rule: t("A deny rule"), mode: t("The current permission mode"),
  asyncAgent: t("The background agent's permissions"), safetyCheck: t("A safety check"),
  workingDir: t("The working folder scope"), sandboxOverride: t("The sandbox"),
});

export interface ClaudeStreamSink {
  update(update: SessionUpdate): void;
  backgroundTask(update: BackgroundTaskUpdate): void;
  mcpServers(servers: McpServerState[]): void;
}

interface OpenBlock {
  type: string;
  toolID?: string;
  name?: string;
  json: string;
  drawn: number;
}

interface OpenMessage {
  id: string;
  blocks: Map<number, OpenBlock>;
}

const TASK_STATES: Record<string, BackgroundTaskState> = {
  running: "running", pending: "running", paused: "running", completed: "completed", failed: "failed", killed: "stopped", stopped: "stopped",
};

const RATE_LIMIT_STATUSES: ReadonlySet<string> = new Set(["allowed", "allowed_warning", "rejected"]);

const PARTIAL_STEP = 160;

export function parsePartialJSON(text: string): JSONValue | undefined {
  const closers: string[] = [];
  let inString = false;
  let escaped = false;
  for (const char of text) {
    if (inString) {
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === '"') inString = false;
      continue;
    }
    if (char === '"') inString = true;
    else if (char === "{") closers.push("}");
    else if (char === "[") closers.push("]");
    else if (char === "}" || char === "]") closers.pop();
  }
  let body = text;
  if (inString) body += escaped ? '\\"' : '"';
  for (let attempt = 0; attempt < 3; attempt += 1) {
    try {
      return JSON.parse(body + closers.slice().reverse().join("")) as JSONValue;
    } catch {
      const trimmed = body.replace(/[,:]\s*$/, "").replace(/,?\s*"(?:[^"\\]|\\.)*"\s*$/, "");
      if (trimmed === body) return undefined;
      body = trimmed;
    }
  }
  return undefined;
}

const FILE_LINK = /^\[@([^\]\n]+)\]\((file:\/\/[^)\s]+)\)$/;

function attachedFile(text: string): { path: string; directory: boolean } | undefined {
  const link = FILE_LINK.exec(text.trim());
  if (link === null) return undefined;
  try {
    const path = decodeURI(link[2]!.slice("file://".length));
    return { path: path.replace(/\/+$/, "") || "/", directory: link[1]!.endsWith("/") || path.endsWith("/") };
  } catch {
    return undefined;
  }
}

function stripLocalCommand(text: string): string {
  return text.replace(/<\/?local-command-(stdout|stderr)>/g, "").trim();
}

const COMPACT_COMMAND = /^\/compact(\s|$)/;
const NO_RESPONSE = "No response requested.";

export function decodeCommands(json: JSONValue | undefined): SessionCommand[] {
  return (jarr(json) ?? []).flatMap((entry): SessionCommand[] => {
    const name = jstr(jget(entry, "name"));
    if (name === undefined || name === "") return [];
    const hint = jstr(jget(entry, "argumentHint"));
    return [{ name: name.replace(/^\//, ""), description: jstr(jget(entry, "description")) ?? "", ...(hint !== undefined && hint !== "" ? { hint } : {}) }];
  });
}

export function decodeRateLimit(json: JSONValue | undefined): RateLimit | undefined {
  const status = jstr(jget(json, "status"));
  if (status === undefined || !RATE_LIMIT_STATUSES.has(status)) return undefined;
  const resetsAt = jnum(jget(json, "resetsAt"));
  const window = jstr(jget(json, "rateLimitType"));
  const utilization = jnum(jget(json, "utilization")) ?? (window === undefined ? undefined : jnum(jget(json, "unifiedWindows", window, "utilization")));
  return {
    status: status as RateLimit["status"],
    ...(resetsAt !== undefined ? { resetsAt } : {}),
    ...(window !== undefined ? { window } : {}),
    ...(utilization !== undefined ? { utilization } : {}),
    ...(jget(json, "isUsingOverage") === true ? { usingOverage: true } : {}),
  };
}

export function decodeMcpServers(json: JSONValue | undefined): McpServerState[] {
  return (jarr(json) ?? []).flatMap((entry): McpServerState[] => {
    const name = jstr(jget(entry, "name"));
    if (name === undefined) return [];
    const detail = jstr(jget(entry, "source")) ?? jstr(jget(entry, "scope"));
    const error = jstr(jget(entry, "error"));
    const parts = [detail, error].filter((part) => part !== undefined && part !== "").join(" · ");
    return [{ name, status: jstr(jget(entry, "status")) ?? "", ...(parts !== "" ? { detail: parts } : {}) }];
  });
}

export class ClaudeStream {
  private readonly open = new Map<string, OpenMessage>();
  private readonly streamed = new Set<string>();
  private readonly tools = new Map<string, string>();
  private readonly composing = new Map<string, string | undefined>();
  private readonly launched = new Map<string, { toolID: string; settled: boolean }>();
  private readonly agentTasks = new Map<string, string>();
  private readonly plan = new ClaudePlan();
  private used = 0;
  private size = 0;
  private breakdown: ContextUsage | undefined;
  private retrying = false;
  private cost: number | undefined;
  private rateLimit: RateLimit | undefined;
  private compaction = 0;
  private compacting = false;
  private pendingBoundary = false;

  constructor(private readonly sink: ClaudeStreamSink, private readonly cwd: string) {}

  private show(update: SessionUpdate): void {
    this.settleBoundary();
    this.sink.update(update);
  }

  private settleBoundary(): void {
    if (!this.pendingBoundary) return;
    this.pendingBoundary = false;
    this.compaction += 1;
    this.sink.update({ kind: "compaction", id: `compaction-${this.compaction}`, status: "completed" });
  }

  replayed(): void {
    this.settleBoundary();
    this.open.clear();
  }

  setContext(used: number | undefined, size: number | undefined, breakdown?: ContextUsage): void {
    if (used !== undefined) this.used = used;
    if (size !== undefined && size > 0) this.size = size;
    this.breakdown = breakdown;
    this.emitUsage();
  }

  private emitUsage(): void {
    if (this.size <= 0) return;
    const breakdown = this.breakdown;
    this.breakdown = undefined;
    this.sink.update({
      kind: "usage", used: this.used, size: this.size,
      ...(this.cost !== undefined ? { cost: { amount: this.cost, currency: "USD" } } : {}),
      ...(this.rateLimit !== undefined ? { rateLimit: this.rateLimit } : {}),
      ...(breakdown !== undefined ? { breakdown } : {}),
    });
  }

  receive(message: JSONObject, replay = false): void {
    switch (jstr(message.type)) {
      case "stream_event":
        this.retrying = false;
        this.streamEvent(message);
        return;
      case "assistant":
        this.retrying = false;
        this.assistant(message);
        return;
      case "auth_status": {
        const error = jstr(message.error);
        if (error !== undefined && error.trim() !== "") this.show({ kind: "notice", severity: "error", title: t("Couldn't check your login"), description: error.trim() });
        return;
      }
      case "user":
        this.user(message, replay);
        return;
      case "attachment": {
        const queued = replay ? queuedTurn(message) : undefined;
        if (queued !== undefined) this.user(queued, true);
        return;
      }
      case "system":
        this.system(message, replay);
        return;
      case "rate_limit_event": {
        const rateLimit = decodeRateLimit(message.rate_limit_info);
        if (rateLimit === undefined) return;
        this.rateLimit = rateLimit;
        this.emitUsage();
        return;
      }
      case "prompt_suggestion": {
        const suggestion = jstr(message.suggestion);
        this.sink.update({ kind: "suggestions", prompts: suggestion === undefined || suggestion.trim() === "" ? [] : [suggestion.trim()] });
        return;
      }
      case "conversation_reset": {
        const next = jstr(message.new_conversation_id);
        if (next !== undefined && !replay) this.sink.update({ kind: "conversationReset", sessionID: next });
        return;
      }
      case "result":
        this.result(message);
        return;
      default:
        return;
    }
  }

  private parentOf(message: JSONObject): string | undefined {
    const parent = jstr(message.parent_tool_use_id);
    return parent === undefined || parent === "" ? undefined : parent;
  }

  private toolUpdate(id: string, name: string, input: JSONValue | undefined, status: ToolCallUpdate["status"], parent: string | undefined): ToolCallUpdate {
    const facts = toolFacts(name, input, this.cwd);
    return {
      toolCallId: id, name: canonicalToolName(name), kind: facts.kind, title: facts.title,
      ...(status !== undefined ? { status } : {}),
      ...(input !== undefined ? { rawInput: inputObject(input) } : {}),
      ...(facts.locations !== undefined ? { locations: facts.locations } : {}),
      ...(facts.diffs !== undefined ? { diffs: facts.diffs } : {}),
      ...(facts.subagent !== undefined ? { subagent: facts.subagent } : {}),
      ...(parent !== undefined ? { parentToolUseID: parent } : {}),
    };
  }

  private streamEvent(message: JSONObject): void {
    const event = message.event;
    const parent = this.parentOf(message);
    const key = parent ?? "";
    switch (jstr(jget(event, "type"))) {
      case "message_start": {
        const id = jstr(jget(event, "message", "id"));
        if (id !== undefined) this.open.set(key, { id, blocks: new Map() });
        return;
      }
      case "content_block_start": {
        const current = this.open.get(key);
        const index = jnum(jget(event, "index"));
        const block = jget(event, "content_block");
        const type = jstr(jget(block, "type"));
        if (current === undefined || index === undefined || type === undefined) return;
        const open: OpenBlock = { type, json: "", drawn: 0 };
        if (type === "tool_use") {
          const id = jstr(jget(block, "id"));
          const name = jstr(jget(block, "name"));
          if (id !== undefined && name !== undefined) {
            open.toolID = id;
            open.name = name;
            this.tools.set(id, name);
            if (!PLAN_TOOLS.has(name)) {
              this.composing.set(id, parent);
              this.show({ kind: "toolCall", created: true, update: this.toolUpdate(id, name, undefined, "pending", parent) });
            }
          }
        }
        current.blocks.set(index, open);
        return;
      }
      case "content_block_delta": {
        const current = this.open.get(key);
        const index = jnum(jget(event, "index"));
        const delta = jget(event, "delta");
        if (current === undefined || index === undefined) return;
        switch (jstr(jget(delta, "type"))) {
          case "text_delta": {
            const text = jstr(jget(delta, "text"));
            if (text === undefined || text === "") return;
            this.streamed.add(current.id);
            this.show({ kind: "agentText", text, messageID: current.id, ...(parent !== undefined ? { parentToolUseID: parent } : {}) });
            return;
          }
          case "thinking_delta": {
            const text = jstr(jget(delta, "thinking"));
            if (text === undefined || text === "") return;
            this.streamed.add(current.id);
            this.show({ kind: "thought", text, ...(parent !== undefined ? { parentToolUseID: parent } : {}) });
            return;
          }
          case "input_json_delta": {
            const block = current.blocks.get(index);
            if (block === undefined || block.toolID === undefined || block.name === undefined || PLAN_TOOLS.has(block.name)) return;
            block.json += jstr(jget(delta, "partial_json")) ?? "";
            if (block.json.length - block.drawn < PARTIAL_STEP) return;
            block.drawn = block.json.length;
            const partial = parsePartialJSON(block.json);
            if (jobj(partial) !== undefined) this.show({ kind: "toolCall", created: false, update: this.toolUpdate(block.toolID, block.name, partial, "pending", parent) });
            return;
          }
          default:
            return;
        }
      }
      default:
        return;
    }
  }

  private assistant(message: JSONObject): void {
    const parent = this.parentOf(message);
    const body = message.message;
    const id = jstr(jget(body, "id"));
    const streamed = id !== undefined && this.streamed.has(id);
    const synthetic = jstr(jget(body, "model")) === "<synthetic>";
    for (const block of jarr(jget(body, "content")) ?? []) {
      switch (jstr(jget(block, "type"))) {
        case "text": {
          const text = jstr(jget(block, "text"));
          if (streamed || text === undefined || text === "" || (synthetic && text.trim() === NO_RESPONSE)) break;
          this.show({ kind: "agentText", text, ...(id !== undefined ? { messageID: id } : {}), ...(parent !== undefined ? { parentToolUseID: parent } : {}) });
          break;
        }
        case "thinking": {
          const text = jstr(jget(block, "thinking"));
          if (streamed || text === undefined || text === "") break;
          this.show({ kind: "thought", text, ...(parent !== undefined ? { parentToolUseID: parent } : {}) });
          break;
        }
        case "tool_use": {
          const toolID = jstr(jget(block, "id"));
          const name = jstr(jget(block, "name"));
          if (toolID === undefined || name === undefined) break;
          const known = this.tools.has(toolID);
          this.tools.set(toolID, name);
          this.composing.delete(toolID);
          const input = jget(block, "input");
          if (PLAN_TOOLS.has(name)) {
            const entries = parent === undefined ? this.plan.toolUse(name, toolID, input) : undefined;
            if (entries !== undefined) this.sink.update({ kind: "plan", entries });
            break;
          }
          this.show({ kind: "toolCall", created: !known, update: this.toolUpdate(toolID, name, input, "in_progress", parent) });
          break;
        }
        default:
          break;
      }
    }
    if (parent === undefined) {
      const usage = jget(body, "usage");
      const used = (jnum(jget(usage, "input_tokens")) ?? 0) + (jnum(jget(usage, "cache_read_input_tokens")) ?? 0)
        + (jnum(jget(usage, "cache_creation_input_tokens")) ?? 0) + (jnum(jget(usage, "output_tokens")) ?? 0);
      if (used > 0 && !synthetic) {
        this.used = used;
        this.emitUsage();
      }
    }
  }

  private user(message: JSONObject, replay: boolean): void {
    const parent = this.parentOf(message);
    const content = jget(message.message, "content");
    const uuid = jstr(message.uuid);
    const blocks = typeof content === "string" ? [{ type: "text", text: content } as JSONValue] : jarr(content) ?? [];
    const results = blocks.filter((block) => jstr(jget(block, "type")) === "tool_result");
    if (results.length > 0) {
      for (const block of results) {
        const toolID = jstr(jget(block, "tool_use_id"));
        if (toolID === undefined) continue;
        const name = this.tools.get(toolID) ?? "";
        const structured = message.tool_use_result ?? message.toolUseResult;
        if (PLAN_TOOLS.has(name)) {
          const entries = parent === undefined ? this.plan.toolResult(toolID, jget(block, "content"), structured) : undefined;
          if (entries !== undefined) this.sink.update({ kind: "plan", entries });
          continue;
        }
        if (!replay && this.launchedInBackground(toolID, structured)) continue;
        const text = toolResultText(name, jget(block, "content"), structured);
        const images = toolResultImages(jget(block, "content"));
        this.show({
          kind: "toolCall", created: false,
          update: {
            toolCallId: toolID, status: jbool(jget(block, "is_error")) === true ? "failed" : "completed",
            ...(text !== undefined ? { text } : {}),
            ...(images.length > 0 ? { images } : {}),
            ...(jobj(structured) !== undefined ? { rawOutput: withoutImageBody(structured as JSONValue)! } : {}),
            ...(parent !== undefined ? { parentToolUseID: parent } : {}),
          },
        });
      }
      return;
    }
    if (parent !== undefined) return;
    const line = claudeUserLine(message);
    if (!replay) {
      if (message.isReplay === true && uuid !== undefined && (line.kind === "human" || line.kind === "command")) {
        this.sink.update({ kind: "userRecorded", messageID: uuid });
      }
      return;
    }
    if (line.kind === "hidden") return;
    if (line.kind === "interrupted") {
      this.show({ kind: "interrupted" });
      return;
    }
    if (line.kind === "command") {
      const said: SessionUpdate = { kind: "userText", text: line.text, ...(uuid !== undefined ? { messageID: uuid } : {}) };
      if (this.pendingBoundary && COMPACT_COMMAND.test(line.text)) {
        this.sink.update(said);
        this.settleBoundary();
      } else {
        this.show(said);
      }
      return;
    }
    let first = true;
    for (const block of blocks) {
      const type = jstr(jget(block, "type"));
      if (type === "text") {
        const text = jstr(jget(block, "text"));
        if (text === undefined || text === "") continue;
        const file = attachedFile(text);
        if (file !== undefined) {
          this.show({ kind: "userFile", ...file });
          continue;
        }
        this.show({ kind: "userText", text: first ? text : `\n${text}`, ...(uuid !== undefined ? { messageID: uuid } : {}) });
        first = false;
      } else if (type === "image") {
        const data = jstr(jget(block, "source", "data"));
        const mediaType = jstr(jget(block, "source", "media_type"));
        if (data !== undefined && mediaType !== undefined) this.show({ kind: "userImage", mediaType, data });
      }
    }
  }

  private system(message: JSONObject, replay: boolean): void {
    switch (jstr(message.subtype)) {
      case "init": {
        this.sink.mcpServers(decodeMcpServers(message.mcp_servers));
        const mode = jstr(message.permissionMode);
        if (mode !== undefined) this.sink.update({ kind: "mode", modeID: mode });
        return;
      }
      case "status": {
        const mode = jstr(message.permissionMode);
        if (mode !== undefined) this.sink.update({ kind: "mode", modeID: mode });
        if (jstr(message.status) === "compacting") {
          if (!this.compacting) {
            this.compacting = true;
            this.compaction += 1;
            this.sink.update({ kind: "compaction", id: `compaction-${this.compaction}`, status: "in_progress" });
          }
          return;
        }
        const result = jstr(message.compact_result);
        if (result !== undefined && this.compacting) {
          this.compacting = false;
          const error = jstr(message.compact_error);
          this.sink.update({
            kind: "compaction", id: `compaction-${this.compaction}`, status: result === "success" ? "completed" : "failed",
            ...(error !== undefined && error !== "" ? { error } : {}),
          });
        }
        return;
      }
      case "compact_boundary":
        this.compacting = false;
        if (replay) {
          this.settleBoundary();
          this.pendingBoundary = true;
          return;
        }
        this.compaction += 1;
        this.sink.update({ kind: "compaction", id: `compaction-${this.compaction}`, status: "completed" });
        return;
      case "commands_changed":
        this.sink.update({ kind: "commands", commands: decodeCommands(message.commands) });
        return;
      case "local_command":
      case "local_command_output": {
        if (jstr(message.subtype) === "local_command" && !replay) return;
        const text = stripLocalCommand(jstr(message.content) ?? "");
        if (text !== "") this.show({ kind: "agentText", text: `${text}\n` });
        return;
      }
      case "informational": {
        const text = jstr(message.content);
        const level = jstr(message.level);
        if (text === undefined || text.trim() === "" || (level !== "warning" && level !== "notice")) return;
        this.show({ kind: "notice", severity: level === "warning" ? "warning" : "info", title: text.trim() });
        return;
      }
      case "model_refusal_fallback": {
        const original = jstr(message.original_model);
        const fallback = jstr(message.fallback_model);
        if (original !== undefined && fallback !== undefined) {
          this.show({ kind: "notice", severity: "warning", title: t("{original} declined this request, so retrying with {fallback}.", { original, fallback }) });
        }
        return;
      }
      case "model_refusal_no_fallback": {
        const text = jstr(message.content);
        const original = jstr(message.original_model);
        this.show({
          kind: "notice", severity: "warning", title: original === undefined
            ? t("The model declined this request.")
            : t("{original} declined this request.", { original }),
          ...(text !== undefined && text.trim() !== "" ? { description: text.trim() } : {}),
        });
        return;
      }
      case "memory_recall": {
        const memories = jarr(message.memories) ?? [];
        if (memories.length === 0) return;
        const names = memories.flatMap((memory) => {
          const path = jstr(jget(memory, "path"));
          return path === undefined || path.startsWith("<") ? [] : [path.split("/").at(-1) ?? path];
        });
        this.show({
          kind: "notice", severity: "info", title: t("Loaded {memoriesCount, plural, one {# memory} other {# memories}}.", { memoriesCount: memories.length }),
          ...(names.length > 0 ? { description: names.slice(0, 8).join(" · ") } : {}),
        });
        return;
      }
      case "notification": {
        const text = jstr(message.text);
        const priority = jstr(message.priority);
        if (text === undefined || text.trim() === "" || priority === "low") return;
        this.show({ kind: "notice", severity: priority === "immediate" ? "warning" : "info", title: text.trim() });
        return;
      }
      case "plugin_install": {
        if (jstr(message.status) !== "failed") return;
        const name = jstr(message.name);
        const error = jstr(message.error);
        this.show({
          kind: "notice", severity: "warning", title: name === undefined
            ? t("Couldn't install a plugin.")
            : t("Couldn't install the plugin · {name}", { name }),
          ...(error !== undefined && error.trim() !== "" ? { description: error.trim() } : {}),
        });
        return;
      }
      case "session_writes_lost": {
        const lost = (jarr(message.lost) ?? []).filter((item): item is string => typeof item === "string");
        const what = lost.includes("transcript") ? t("conversation history") : t("settings");
        this.show({
          kind: "notice", severity: "error", title: t("The disk is full, so the {what} couldn't be saved.", { what }),
          description: lost.includes("transcript")
            ? t("Part of this conversation may be missing when you reopen it. Free up disk space and try again.")
            : t("Free up disk space and try again."),
        });
        return;
      }
      case "api_retry":
        this.apiRetry(message);
        return;
      case "permission_denied":
        this.permissionDenied(message);
        return;
      case "session_title_changed": {
        const title = jstr(message.title);
        if (title !== undefined) this.sink.update({ kind: "sessionInfo", title });
        return;
      }
      case "task_started":
      case "task_updated":
      case "task_notification": {
        this.agentTask(message);
        const update = decodeTask(message);
        if (update !== undefined) this.sink.backgroundTask(update);
        return;
      }
      case "background_tasks_changed":
        this.backgroundTasksChanged(message);
        return;
      case "task_progress":
        this.taskProgress(message);
        return;
      default:
        return;
    }
  }

  private launchedInBackground(toolID: string, structured: JSONValue | undefined): boolean {
    if (jstr(jget(structured, "status")) !== "async_launched") return false;
    const taskID = jstr(jget(structured, "agentId")) ?? this.agentTasks.get(toolID);
    if (taskID === undefined) return false;
    this.launched.set(taskID, { toolID, settled: false });
    return true;
  }

  private agentTask(message: JSONObject): void {
    const taskID = jstr(message.task_id);
    if (taskID === undefined) return;
    const subtype = jstr(message.subtype);
    if (subtype === "task_started") {
      const toolID = jstr(message.tool_use_id);
      if (toolID !== undefined && isAgentTask(message)) this.agentTasks.set(toolID, taskID);
      return;
    }
    const launched = this.launched.get(taskID);
    if (launched === undefined) return;
    const notified = subtype === "task_notification";
    const state = TASK_STATES[jstr(notified ? message.status : jget(message.patch, "status")) ?? ""];
    if (state === undefined || state === "running") return;
    if (notified) this.launched.delete(taskID);
    else launched.settled = true;
    const report = notified ? jstr(message.summary)?.trim() : undefined;
    this.show({
      kind: "toolCall", created: false,
      update: {
        toolCallId: launched.toolID, status: state === "completed" ? "completed" : "failed",
        ...(report !== undefined && report !== "" ? { text: report } : {}),
      },
    });
  }

  private backgroundTasksChanged(message: JSONObject): void {
    if (this.launched.size === 0) return;
    const alive = new Set((jarr(message.tasks) ?? []).flatMap((task) => jstr(jget(task, "task_id")) ?? []));
    for (const [taskID, launched] of [...this.launched]) {
      if (alive.has(taskID)) continue;
      this.launched.delete(taskID);
      if (!launched.settled) this.show({ kind: "toolCall", created: false, update: { toolCallId: launched.toolID, status: "completed" } });
    }
  }

  private taskProgress(message: JSONObject): void {
    const toolID = jstr(message.tool_use_id);
    if (toolID === undefined || !this.tools.has(toolID)) return;
    const activity = jstr(message.summary) ?? jstr(message.description);
    const toolUses = jnum(jget(message.usage, "tool_uses"));
    const tokens = jnum(jget(message.usage, "total_tokens"));
    this.sink.update({
      kind: "toolCall", created: false,
      update: {
        toolCallId: toolID,
        progress: {
          ...(activity !== undefined && activity.trim() !== "" ? { activity: activity.trim() } : {}),
          ...(toolUses !== undefined ? { toolUses } : {}),
          ...(tokens !== undefined ? { tokens } : {}),
        },
      },
    });
  }

  private apiRetry(message: JSONObject): void {
    const attempt = jnum(message.attempt) ?? 0;
    const silent = jobj(message.no_response) !== undefined;
    if (this.retrying || (attempt < 2 && !silent)) return;
    this.retrying = true;
    const status = jnum(message.error_status);
    const limit = jnum(message.max_retries);
    const cause = silent ? t("because it isn't responding")
      : status === 529 ? t("because the server is busy")
      : status === 429 ? t("after hitting the rate limit")
      : status !== undefined ? t("after an error ({status})", { status })
      : t("after a connection error");
    this.show({
      kind: "notice", severity: "warning", title: t("Retrying the API {cause}", { cause }),
      ...(limit !== undefined && limit > 0 ? { description: t("Attempt {attempt}/{limit}", { attempt, limit }) } : {}),
    });
  }

  private permissionDenied(message: JSONObject): void {
    const type = jstr(message.decision_reason_type);
    if (type === "hook") return;
    const tool = jstr(message.tool_name);
    if (tool === undefined) return;
    const reason = jstr(message.decision_reason) ?? jstr(message.message);
    const source = denialSources()[type ?? ""] ?? t("Permission settings");
    this.show({
      kind: "notice", severity: "warning", title: t("{source} denied the {tool} call", { source, tool: canonicalToolName(tool) }),
      ...(reason !== undefined && reason.trim() !== "" ? { description: reason.trim().split("\n")[0]!.slice(0, 300) } : {}),
    });
  }

  private result(message: JSONObject): void {
    this.retrying = false;
    const cost = jnum(message.total_cost_usd);
    if (cost !== undefined) this.cost = cost;
    let window = 0;
    for (const usage of Object.values(jobj(message.modelUsage) ?? {})) window = Math.max(window, jnum(jget(usage, "contextWindow")) ?? 0);
    if (window > 0) this.size = window;
    this.open.clear();
    for (const [id, parent] of this.composing) {
      if (parent !== undefined) continue;
      this.composing.delete(id);
      this.sink.update({ kind: "toolCall", created: false, update: { toolCallId: id, status: "failed" } });
    }
    this.emitUsage();
  }
}

function isAgentTask(message: JSONObject): boolean {
  return (jstr(message.task_type) ?? "").includes("agent") || message.subagent_type !== undefined;
}

export function decodeTask(message: JSONObject): BackgroundTaskUpdate | undefined {
  const id = jstr(message.task_id);
  if (id === undefined) return undefined;
  switch (jstr(message.subtype)) {
    case "task_started": {
      if (isAgentTask(message) || message.skip_transcript === true) return undefined;
      const toolUseID = jstr(message.tool_use_id);
      return {
        id, title: (jstr(message.description) ?? t("Background task")).split("\n")[0]!.slice(0, 200), state: "running",
        backgrounded: message.is_backgrounded !== false,
        ...(toolUseID !== undefined ? { toolUseID } : {}),
      };
    }
    case "task_updated": {
      const patch = message.patch;
      const status = jstr(jget(patch, "status"));
      const state = status === undefined ? undefined : TASK_STATES[status];
      const backgrounded = jget(patch, "is_backgrounded");
      const error = jstr(jget(patch, "error"));
      if (state === undefined && typeof backgrounded !== "boolean" && error === undefined) return undefined;
      return {
        id, ...(state !== undefined ? { state } : {}), ...(typeof backgrounded === "boolean" ? { backgrounded } : {}),
        ...(error !== undefined ? { summary: error.slice(0, 200) } : {}),
      };
    }
    case "task_notification": {
      const state = TASK_STATES[jstr(message.status) ?? ""];
      if (state === undefined) return undefined;
      const outputFile = jstr(message.output_file);
      const summary = jstr(message.summary);
      return {
        id, state,
        ...(outputFile !== undefined && outputFile !== "" ? { outputFile } : {}),
        ...(summary !== undefined && summary !== "" ? { summary: summary.slice(0, 200) } : {}),
      };
    }
    default:
      return undefined;
  }
}

export { contentText };
