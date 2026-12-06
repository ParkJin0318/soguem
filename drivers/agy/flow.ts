import type { SessionUpdate } from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskState, BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { ContextUsage, ContextUsageCategory } from "../../shared/session/context-usage.ts";
import { jarr, jget, jint, jnum, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";

const STREAM_METHOD = "StreamAgentStateUpdates";
const VERBOSITY = "CLIENT_TRAJECTORY_VERBOSITY_PROD_UI";
const STEP_CHECKPOINT = "CORTEX_STEP_TYPE_CHECKPOINT";
const STATUS_DONE = "CORTEX_STEP_STATUS_DONE";
const STATUS_ERROR = "CORTEX_STEP_STATUS_ERROR";
const STATUS_CANCELED = "CORTEX_STEP_STATUS_CANCELED";
const RUN_RUNNING = "CASCADE_RUN_STATUS_RUNNING";

const MAX_CHILD_WATCHES = 16;
const MAX_RETRIES = 3;
const CHILD_IDLE_GRACE_MS = 15_000;

function toolTaskID(toolCallID: string): string {
  return `tool:${toolCallID}`;
}

const TOKEN_GROUP_NAMES: Record<string, string> = {
  TOKEN_TYPE_SYSTEM_PROMPT: "System prompt", TOKEN_TYPE_TOOLS: "System tools", TOKEN_TYPE_MCP_TOOLS: "MCP tools", TOKEN_TYPE_RULES: "Memory files",
  TOKEN_TYPE_SKILLS: "Skills", TOKEN_TYPE_SUBAGENTS: "Custom agents", TOKEN_TYPE_CHAT_MESSAGES: "Messages",
};

export function contextUsageFromFlow(usage: JSONValue | undefined): ContextUsage | undefined {
  const used = jint(jget(usage, "estimatedTokensUsed"));
  const max = jint(jget(usage, "maxContextTokens"));
  if (used === undefined || max === undefined || max <= 0) return undefined;
  const categories: ContextUsageCategory[] = [];
  for (const group of jarr(jget(usage, "tokenGroups")) ?? []) {
    const tokens = jint(jget(group, "numTokens"));
    const name = TOKEN_GROUP_NAMES[jstr(jget(group, "type")) ?? ""] ?? jstr(jget(group, "name"));
    if (tokens === undefined || name === undefined) continue;
    categories.push({ name, tokens, kind: "used" });
  }
  if (max > used) categories.push({ name: "Free space", tokens: max - used, kind: "free" });
  return { categories, totalTokens: used, maxTokens: max, isAutoCompactEnabled: false };
}

function filePath(uri: string | undefined): string | undefined {
  if (uri === undefined || !uri.startsWith("file://")) return undefined;
  try {
    return decodeURI(uri.slice("file://".length));
  } catch {
    return undefined;
  }
}

function finishedState(step: JSONValue): BackgroundTaskState | undefined {
  switch (jstr(jget(step, "status"))) {
    case STATUS_DONE: {
      const code = jnum(jget(step, "runCommand", "exitCode"));
      return code === undefined || code === 0 ? "completed" : "failed";
    }
    case STATUS_ERROR: return "failed";
    case STATUS_CANCELED: return "stopped";
    default: return undefined;
  }
}

export interface FlowChild {
  conversationID: string;
  stepIndex: number;
  toolCallID?: string;
}

export interface FlowEvents {
  children: FlowChild[];
  tasks: BackgroundTaskUpdate[];
  updates: SessionUpdate[];
  running: boolean;
  idle: boolean;
  first: boolean;
}

export class FlowReader {
  private readonly toolCalls = new Map<number, string>();
  private readonly children = new Set<string>();
  private readonly checkpoints = new Set<number>();
  private readonly tasks = new Map<string, string>();
  private primed = false;

  constructor(private readonly options: { main: boolean; past: boolean }) {}

  stepIndex(toolCallID: string): number | undefined {
    for (const [index, id] of this.toolCalls) if (id === toolCallID) return index;
    return undefined;
  }

  toolCallAt(stepIndex: number): string | undefined {
    return this.toolCalls.get(stepIndex);
  }

  learn(stepIndex: number, toolCallID: string): void {
    this.toolCalls.set(stepIndex, toolCallID);
  }

  read(frame: JSONValue): FlowEvents {
    const update = jget(frame, "update") ?? frame;
    const first = !this.primed;
    this.primed = true;
    const events: FlowEvents = {
      children: [], tasks: [], updates: [],
      running: jstr(jget(update, "status")) === RUN_RUNNING, idle: jget(update, "fullyIdle") === true, first,
    };
    const stepsUpdate = jget(update, "mainTrajectoryUpdate", "stepsUpdate");
    const indices = jarr(jget(stepsUpdate, "indices")) ?? [];
    const steps = jarr(jget(stepsUpdate, "steps")) ?? [];
    for (let position = 0; position < steps.length; position += 1) {
      const index = indices[position];
      if (typeof index !== "number") continue;
      this.step(index, steps[position]!, first, events);
    }
    if (!this.options.main) return events;
    const background = jobj(jget(update, "backgroundTasksUpdate"));
    if (background !== undefined) this.background(background, events);
    const usage = contextUsageFromFlow(jget(update, "contextWindowUsage"));
    if (usage !== undefined) events.updates.push({ kind: "usage", used: usage.totalTokens, size: usage.maxTokens, breakdown: usage });
    return events;
  }

  private step(index: number, step: JSONValue, first: boolean, events: FlowEvents): void {
    const toolCallID = jstr(jget(step, "metadata", "toolCall", "id"));
    if (toolCallID !== undefined) this.toolCalls.set(index, toolCallID);
    for (const result of jarr(jget(step, "invokeSubagent", "results")) ?? []) {
      const conversationID = jstr(jget(result, "conversationId"));
      if (conversationID === undefined || this.children.has(conversationID)) continue;
      this.children.add(conversationID);
      if (first && !this.options.past) continue;
      const parent = this.toolCalls.get(index);
      events.children.push({ conversationID, stepIndex: index, ...(parent !== undefined ? { toolCallID: parent } : {}) });
    }
    if (!this.options.main) return;
    if (jstr(jget(step, "type")) === STEP_CHECKPOINT && jstr(jget(step, "status")) === STATUS_DONE && !this.checkpoints.has(index)) {
      this.checkpoints.add(index);
      if (!first) events.updates.push({ kind: "compaction", id: `checkpoint-${index}`, status: "completed" });
    }
    const taskID = jstr(jget(step, "taskDetails", "id"));
    const known = taskID === undefined ? undefined : this.tasks.get(taskID);
    const state = known === undefined ? undefined : finishedState(step);
    if (taskID !== undefined && known !== undefined && state !== undefined) {
      this.tasks.delete(taskID);
      events.tasks.push({ id: known, state });
    }
  }

  private background(update: JSONObject, events: FlowEvents): void {
    const listed = jarr(update.backgroundTasks);
    if (listed === undefined || listed.length === 0) {
      for (const id of this.tasks.values()) events.tasks.push({ id, state: "completed" });
      this.tasks.clear();
      return;
    }
    for (const entry of listed) {
      const snapshot = jget(entry, "taskSnapshot");
      const taskID = jstr(jget(snapshot, "taskId"));
      const stepIndex = jint(jget(snapshot, "stepIndex"));
      const toolCallID = jstr(jget(entry, "step", "metadata", "toolCall", "id")) ?? (stepIndex === undefined ? undefined : this.toolCalls.get(stepIndex));
      if (taskID === undefined || toolCallID === undefined) continue;
      const id = toolTaskID(toolCallID);
      this.tasks.set(taskID, id);
      const title = jstr(jget(snapshot, "description")) ?? jstr(jget(snapshot, "toolSummary")) ?? t("Background task");
      const outputFile = filePath(jstr(jget(snapshot, "logUri")));
      events.tasks.push({
        id, title: title.split("\n")[0]!.slice(0, 200), state: "running", backgrounded: true, toolUseID: toolCallID,
        ...(outputFile !== undefined ? { outputFile } : {}),
      });
    }
  }
}

export interface FlowServer {
  call(method: string, body?: JSONObject, timeoutMs?: number): Promise<JSONValue>;
  stream(method: string, body: JSONObject, signal: AbortSignal): AsyncIterable<JSONValue>;
}

export interface AgyFlowSink {
  child(conversationID: string, parentToolCallID: string, historical: boolean): void;
  backgroundTask(update: BackgroundTaskUpdate): void;
  update(update: SessionUpdate): void;
  down(): void;
}

const sleep = (milliseconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));

export class AgyFlow {
  private readonly abort = new AbortController();
  private readonly readers = new Map<string, FlowReader>();
  private childWatches = 0;
  private alive = false;
  private stopped = false;
  private readonly received: Promise<boolean>;
  private readonly delivered: Promise<boolean>;
  private settleReceived: (attached: boolean) => void = () => undefined;
  private settleDelivered: (attached: boolean) => void = () => undefined;

  constructor(
    private readonly server: FlowServer, private readonly sink: AgyFlowSink,
    private readonly options: { past: boolean; retryDelayMs?: number; childIdleGraceMs?: number },
  ) {
    this.received = new Promise((resolve) => { this.settleReceived = resolve; });
    this.delivered = new Promise((resolve) => { this.settleDelivered = resolve; });
  }

  get live(): boolean {
    return this.alive;
  }

  async start(conversationID: string, timeoutMs: number): Promise<boolean> {
    void this.watchMain(conversationID);
    const received = await Promise.race([this.received, sleep(timeoutMs).then(() => false)]);
    if (!received) {
      this.stop();
      return false;
    }
    return this.delivered;
  }

  watchChild(conversationID: string, historical: boolean): void {
    if (this.stopped || this.readers.has(conversationID) || this.childWatches >= MAX_CHILD_WATCHES) return;
    this.childWatches += 1;
    void this.watchOnce(conversationID, new FlowReader({ main: false, past: true }), historical)
      .catch(() => undefined)
      .finally(() => { this.childWatches -= 1; });
  }

  stepIndex(conversationID: string, toolCallID: string): number | undefined {
    return this.readers.get(conversationID)?.stepIndex(toolCallID);
  }

  stop(): void {
    if (this.stopped) return;
    this.stopped = true;
    this.alive = false;
    this.settleReceived(false);
    this.settleDelivered(false);
    this.abort.abort();
  }

  private request(conversationID: string): JSONObject {
    return { conversationId: conversationID, subscriberId: crypto.randomUUID(), trajectoryVerbosity: VERBOSITY };
  }

  private async watchMain(conversationID: string): Promise<void> {
    const reader = new FlowReader({ main: true, past: this.options.past });
    this.readers.set(conversationID, reader);
    let failures = 0;
    while (!this.stopped) {
      try {
        for await (const frame of this.server.stream(STREAM_METHOD, this.request(conversationID), this.abort.signal)) {
          if (this.stopped) return;
          failures = 0;
          if (!this.alive) {
            this.alive = true;
            this.settleReceived(true);
          }
          await this.deliver(conversationID, reader, frame);
          this.settleDelivered(true);
        }
      } catch {
      }
      if (this.stopped) return;
      if (!this.alive) break;
      failures += 1;
      if (failures > MAX_RETRIES) break;
      await sleep((this.options.retryDelayMs ?? 500) * failures);
    }
    if (this.stopped) return;
    const wasLive = this.alive;
    this.stop();
    if (wasLive) this.sink.down();
  }

  private async watchOnce(conversationID: string, reader: FlowReader, historical: boolean): Promise<void> {
    this.readers.set(conversationID, reader);
    const abort = new AbortController();
    const outer = (): void => abort.abort();
    this.abort.signal.addEventListener("abort", outer, { once: true });
    let ran = false;
    let grace: ReturnType<typeof setTimeout> | undefined;
    try {
      for await (const frame of this.server.stream(STREAM_METHOD, this.request(conversationID), abort.signal)) {
        if (this.stopped) return;
        const events = await this.deliver(conversationID, reader, frame);
        ran = ran || events.running;
        if (historical || (ran && events.idle)) return;
        if (ran) {
          clearTimeout(grace);
          grace = undefined;
        } else if (events.idle && grace === undefined) {
          grace = setTimeout(() => abort.abort(), this.options.childIdleGraceMs ?? CHILD_IDLE_GRACE_MS);
        }
      }
    } finally {
      clearTimeout(grace);
      abort.abort();
      this.abort.signal.removeEventListener("abort", outer);
    }
  }

  private async deliver(conversationID: string, reader: FlowReader, frame: JSONValue): Promise<FlowEvents> {
    const events = reader.read(frame);
    const unresolved = events.children.filter((child) => child.toolCallID === undefined);
    if (unresolved.length > 0) await this.resolve(conversationID, reader, unresolved);
    for (const child of events.children) {
      const parent = child.toolCallID ?? reader.toolCallAt(child.stepIndex);
      if (parent !== undefined) this.sink.child(child.conversationID, parent, events.first);
    }
    for (const task of events.tasks) this.sink.backgroundTask(task);
    for (const update of events.updates) this.sink.update(update);
    return events;
  }

  private async resolve(conversationID: string, reader: FlowReader, children: readonly FlowChild[]): Promise<void> {
    const from = Math.min(...children.map((child) => child.stepIndex));
    try {
      const reply = await this.server.call("GetCascadeTrajectorySteps", { cascadeId: conversationID, stepOffset: from }, 60_000);
      const steps = jarr(jget(reply, "steps")) ?? [];
      for (const child of children) {
        const toolCallID = jstr(jget(steps[child.stepIndex - from], "metadata", "toolCall", "id"));
        if (toolCallID !== undefined) reader.learn(child.stepIndex, toolCallID);
      }
    } catch {
    }
  }
}
