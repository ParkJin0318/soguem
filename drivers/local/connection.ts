import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname } from "node:path";
import {
  SESSION_MODE,
  type PermissionOption, type SessionConfigOption, type SessionMode, type ToolCallUpdate, type TurnUsage,
} from "../../shared/session/agent-protocol.ts";
import { jobj, jstr, parseJSON, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import {
  NO_SESSION_ABILITIES,
  type AgentConnection, type AgentConnectionEvents, type AgentOptions, type ListedSession, type PromptInput, type SessionClose, type SessionOpen,
  type SessionOpened, type SteerOutcome, type TurnResult,
} from "../connection/connection.ts";
import { AgentError, AgentUnsupported, connectionErrorText } from "../connection/errors.ts";
import { ContextOverflow, DEFAULT_CONTEXT_SIZE, modelDisplayName, type ChatMessage, type ChatOutcome, type ChatTool, type ChatToolCall, type ModelEndpoint } from "./endpoint.ts";
import { McpTools, type McpTool } from "./mcp.ts";
import { localEnvironment, localSystemPrompt } from "./prompt.ts";
import type { LocalModelServers, ModelLaunch } from "./server.ts";
import { messageText, replayUpdates, storedTool, type LocalSessionFiles, type StoredLine, type StoredTool } from "./store.ts";
import { packSkills, skillTool } from "./skills.ts";
import { estimateTokens } from "./tokens.ts";
import { CALL_TOOL, callToolTool, chatTool, searchResultText, searchTools, shouldDefer, TOOL_SEARCH, toolSearchTool } from "./tool-search.ts";
import { BUILTIN_TOOLS, clip, type BuiltinTool, type ToolShape } from "./tools.ts";

export interface LocalConnectionInit {
  spec: AgentSessionSpec;
  open: SessionOpen;
  endpoint: ModelEndpoint;
  servers: LocalModelServers;
  files: LocalSessionFiles;
  launch?: ModelLaunch;
  modelsCache?: string;
  fetcher?: typeof fetch;
  now?: () => Date;
}

export const LOCAL_MODES: readonly SessionMode[] = [
  { id: SESSION_MODE.default, name: "Default", description: "Ask before edits and commands." },
  { id: SESSION_MODE.acceptEdits, name: "Accept edits", description: "Edit files without asking. Ask before commands." },
  { id: SESSION_MODE.plan, name: "Plan", description: "Read and plan. Don't edit files." },
  { id: SESSION_MODE.bypass, name: "Bypass permissions", description: "Approve every tool call without asking." },
];

const MODEL_CONFIG = "model";
const THINKING_CONFIG = "thinking";
const MODE_CONFIG = "mode";
const ALLOW_ONCE = "allow";
const ALLOW_SESSION = "allow-session";
const REJECT = "reject";
const MAX_STEPS = 60;
const TOOL_RESULT_LIMIT = 12_000;
const DISPLAY_LIMIT = 60_000;
const SHRUNK_RESULT = 400;
const CONTEXT_SHARE = 0.75;
const MESSAGE_OVERHEAD = 6;
const COMPACT_COMMAND = /^\/compact(\s|$)/;
const PLAN_NOTE = "(지금은 계획 모드입니다. 파일을 고치거나 상태를 바꾸는 명령을 실행하지 말고, 읽고 조사해 계획만 세워 답합니다.)";
const DEFERRED_NOTE = "MCP 도구 일부는 컨텍스트를 아끼려고 이름만 ToolSearch 설명에 둡니다. 그런 도구는 ToolSearch 로 정의를 읽고 CallTool 로 부릅니다.";
const TRIMMED_NOTE = "(앞선 대화 일부는 컨텍스트 한도 때문에 생략되었습니다.)";

type Verdict = { allowed: true } | { allowed: false; reason: string; cancelled?: boolean };

interface ToolRun {
  message: ChatMessage;
  tool: StoredTool;
  cancelled: boolean;
}

function messageTokens(message: ChatMessage): number {
  const toolCalls = message.role === "assistant" ? JSON.stringify(message.tool_calls ?? []) : "";
  const reasoning = message.role === "assistant" ? message.reasoning_content ?? "" : "";
  return MESSAGE_OVERHEAD + estimateTokens(messageText(message) + reasoning + toolCalls);
}

function parseArguments(raw: string): JSONObject | undefined {
  const parsed = parseJSON(raw.trim() === "" ? "{}" : raw);
  return jobj(parsed);
}

function innerArguments(outer: JSONObject | undefined): JSONObject | undefined {
  if (outer === undefined) return undefined;
  const value = outer.arguments;
  if (value === undefined || value === null) return {};
  return typeof value === "string" ? parseArguments(value) : jobj(value);
}

function newID(prefix: string): string {
  return `${prefix}-${crypto.randomUUID()}`;
}

export class LocalConnection implements AgentConnection {
  private events: AgentConnectionEvents | undefined;
  private running = false;
  private sessionID: string | undefined;
  private persisted = false;
  private system = "";
  private environment = "";
  private context: ChatMessage[] = [];
  private models: string[] = [];
  private model: string | undefined;
  private thinking = true;
  private mode: string;
  private contextSize = DEFAULT_CONTEXT_SIZE;
  private calibration = 1;
  private fixedTokens: number | undefined;
  private build: string | undefined;
  private turn: AbortController | undefined;
  private queue: Promise<unknown> = Promise.resolve();
  private release: (() => void) | undefined;
  private readonly mcpTools: McpTools;
  private readonly sessionAllowed = new Set<string>();
  private deferring = false;
  private readonly builtins: readonly BuiltinTool[];
  private readonly now: () => Date;

  constructor(private readonly init: LocalConnectionInit) {
    this.mcpTools = new McpTools(init.spec.bare === true ? [] : init.spec.mcpServers, init.fetcher);
    const { spec } = init;
    this.mode = spec.skipPermissions === true ? SESSION_MODE.bypass : SESSION_MODE.default;
    this.thinking = spec.thinkingOff !== true;
    const skills = skillTool(spec.bare === true ? [] : packSkills(spec.packs));
    const denied = new Set(spec.deniedTools ?? []);
    this.builtins = spec.noBuiltinTools === true ? [] : [...BUILTIN_TOOLS, ...(skills !== undefined ? [skills] : [])].filter((tool) => !denied.has(tool.name));
    this.now = init.now ?? (() => new Date());
  }

  get isRunning(): boolean {
    return this.running;
  }

  start(events: AgentConnectionEvents): number | undefined {
    this.events = events;
    this.running = true;
    return undefined;
  }

  private require(): string {
    if (!this.running || this.sessionID === undefined) throw new AgentError("closed", t("The session isn't running."));
    return this.sessionID;
  }

  async open(): Promise<SessionOpened> {
    const { open, spec, files } = this.init;
    if (open.kind === "fork") throw new AgentUnsupported(t("Local model sessions can't fork the conversation."));
    let stored: StoredLine[] | undefined;
    if (open.kind === "resume") {
      stored = files.read(open.sessionID);
      if (stored === undefined) throw new AgentError("not-found", t("Couldn't find the local model session {id}.", { id: open.sessionID }));
    }
    await this.acquireServer();
    await this.readServer();
    await this.mcpTools.load();
    this.deferring = shouldDefer(this.mcpOffered(), this.contextSize);
    this.system = [localSystemPrompt(spec), ...(this.deferring ? [DEFERRED_NOTE] : [])].join("\n\n");
    this.environment = localEnvironment(spec, this.now());
    if (open.kind === "resume" && stored !== undefined) {
      this.sessionID = open.sessionID;
      this.persisted = true;
      this.context = stored.flatMap((line) => (line.type === "message" ? [line.message] : []));
      if (open.replay) for (const update of replayUpdates(stored)) this.events?.update(update);
    } else {
      this.sessionID = crypto.randomUUID();
    }
    return {
      sessionID: this.sessionID,
      abilities: { ...NO_SESSION_ABILITIES, denyFeedback: true, rename: true },
      modes: { current: this.mode, modes: [...LOCAL_MODES] },
      configOptions: this.configOptions(),
      ...(this.build !== undefined ? { agentVersion: this.build } : {}),
    };
  }

  private async acquireServer(): Promise<void> {
    if (this.release !== undefined) return;
    this.release = await this.init.servers.acquire(this.init.endpoint, this.init.launch, () => {
      this.events?.update({ kind: "notice", severity: "info", title: t("Starting the local model server. A large model can take a minute to load.") });
    });
    if (!this.running) this.releaseServer();
  }

  private releaseServer(): void {
    const release = this.release;
    this.release = undefined;
    release?.();
  }

  private async readServer(): Promise<void> {
    const { endpoint } = this.init;
    const [models, facts] = await Promise.all([endpoint.models(), endpoint.facts()]);
    if (models.length === 0) throw new AgentError("rejected", t("The local model server at {url} lists no models.", { url: endpoint.baseURL }));
    this.models = models;
    if (this.model === undefined || !models.includes(this.model)) this.model = models[0];
    if (facts.contextSize !== undefined) this.contextSize = facts.contextSize;
    if (facts.build !== undefined) this.build = facts.build;
    this.saveModels(models);
  }

  private saveModels(models: readonly string[]): void {
    const path = this.init.modelsCache;
    if (path === undefined) return;
    try {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, `${JSON.stringify({ models }, null, 2)}\n`);
    } catch {
    }
  }

  private cachedModels(): string[] {
    const path = this.init.modelsCache;
    if (path !== undefined) {
      try {
        const parsed = JSON.parse(readFileSync(path, "utf8")) as { models?: unknown };
        if (Array.isArray(parsed.models)) {
          const models = parsed.models.filter((model): model is string => typeof model === "string" && model !== "");
          if (models.length > 0) return models;
        }
      } catch {
      }
    }
    const launcher = basename(this.init.launch?.executable ?? "").trim();
    return [launcher === "" ? "local" : launcher];
  }

  private configOptions(): SessionConfigOption[] {
    return [
      {
        id: MODEL_CONFIG, name: t("Model"), category: "model", currentValue: this.model ?? this.models[0] ?? "",
        options: this.models.map((model) => ({ value: model, name: modelDisplayName(model) })),
      },
      {
        id: THINKING_CONFIG, name: t("Thinking"), category: "thought_level", currentValue: this.thinking ? "on" : "off",
        options: [{ value: "on", name: t("Thinking on") }, { value: "off", name: t("Thinking off") }],
      },
      {
        id: MODE_CONFIG, name: t("Mode"), category: "mode", currentValue: this.mode,
        options: LOCAL_MODES.map((mode) => ({ value: mode.id, name: mode.name, ...(mode.description !== undefined ? { description: mode.description } : {}) })),
      },
    ];
  }

  async options(): Promise<AgentOptions> {
    const { endpoint } = this.init;
    let models: string[] = [];
    if (await endpoint.reachable()) {
      models = await endpoint.models().catch((): string[] => []);
      if (models.length > 0) this.saveModels(models);
    }
    this.models = models.length > 0 ? models : this.cachedModels();
    this.model = this.models[0];
    return { modes: [...LOCAL_MODES], configOptions: this.configOptions() };
  }

  async setConfig(configID: string, value: string): Promise<SessionConfigOption[]> {
    if (configID === MODEL_CONFIG) {
      if (!this.models.includes(value)) throw new AgentError("rejected", t("The local model server doesn't offer {model}.", { model: value }));
      this.model = value;
    } else if (configID === THINKING_CONFIG) {
      this.thinking = value !== "off";
    } else if (configID === MODE_CONFIG) {
      if (!LOCAL_MODES.some((mode) => mode.id === value)) throw new AgentError("rejected", t("Unknown mode: {mode}", { mode: value }));
      this.mode = value;
    } else {
      throw new AgentUnsupported(t("Local model sessions don't have the setting {id}.", { id: configID }));
    }
    return this.configOptions();
  }

  async listSessions(cwd: string): Promise<ListedSession[]> {
    return this.init.files.list(cwd);
  }

  async fork(): Promise<SessionOpen> {
    throw new AgentUnsupported(t("Local model sessions can't fork the conversation."));
  }

  async rename(title: string): Promise<void> {
    const sessionID = this.require();
    this.persist(sessionID);
    this.init.files.rename(sessionID, title);
  }

  async steer(): Promise<SteerOutcome> {
    return "idle";
  }

  cancel(): void {
    this.turn?.abort();
  }

  prompt(input: PromptInput): Promise<TurnResult> {
    const run = this.queue.then(() => this.runTurn(input));
    this.queue = run.catch(() => undefined);
    return run;
  }

  async close(_options: SessionClose = {}): Promise<void> {
    this.turn?.abort();
    this.releaseServer();
  }

  closeInput(): void {
    this.stop();
  }

  signal(_signal: number): void {
    this.stop();
  }

  private stop(): void {
    if (!this.running) return;
    this.running = false;
    this.turn?.abort();
    this.releaseServer();
    this.events?.exited(0, "");
  }

  private persist(sessionID: string): void {
    if (this.persisted) return;
    this.init.files.create(sessionID, this.init.spec.cwd);
    this.persisted = true;
  }

  private record(line: StoredLine): void {
    const sessionID = this.sessionID;
    if (sessionID === undefined) return;
    this.persist(sessionID);
    this.init.files.append(sessionID, line);
  }

  private stamp(): string {
    return this.now().toISOString();
  }

  private userMessage(input: PromptInput): ChatMessage {
    const notes: string[] = [];
    if (input.files.length > 0) notes.push(`첨부한 경로:\n${input.files.map((file) => `- ${file.path}${file.directory ? " (폴더)" : ""}`).join("\n")}`);
    if (input.images.length > 0) notes.push(`(이미지 ${input.images.length}개가 첨부됐지만 이 모델은 이미지를 보지 못합니다.)`);
    if (this.mode === SESSION_MODE.plan) notes.push(PLAN_NOTE);
    return { role: "user", content: [input.text, ...notes].filter((part) => part.trim() !== "").join("\n\n") };
  }

  private async runTurn(input: PromptInput): Promise<TurnResult> {
    this.require();
    if (COMPACT_COMMAND.test(input.text.trim())) {
      this.compact(true);
      return { stopReason: "end_turn" };
    }
    const user = this.userMessage(input);
    this.context.push(user);
    this.record({
      type: "message", at: this.stamp(), id: newID("user"), message: user, display: input.text,
      ...(input.files.length > 0 ? { files: input.files.map((file) => ({ path: file.path, directory: file.directory })) } : {}),
    });
    const abort = new AbortController();
    this.turn = abort;
    const totals = { input: 0, output: 0, cached: 0 };
    const result = (stopReason: string): TurnResult => {
      const usage: TurnUsage = { inputTokens: totals.input, outputTokens: totals.output, totalTokens: totals.input + totals.output, ...(totals.cached > 0 ? { cachedReadTokens: totals.cached } : {}) };
      return { stopReason, usage };
    };
    try {
      for (let step = 0; step < MAX_STEPS; step += 1) {
        this.fit();
        const outcome = await this.step(abort.signal);
        if (outcome.usage !== undefined) {
          totals.input += outcome.usage.prompt;
          totals.output += outcome.usage.completion;
          totals.cached += outcome.usage.cached ?? 0;
        }
        const cancelled = abort.signal.aborted;
        const calls = cancelled ? [] : outcome.toolCalls;
        if (cancelled) for (const id of outcome.started) this.emitTool({ toolCallId: id, status: "failed", text: "사용자가 턴을 멈췄습니다." }, false);
        const assistant: ChatMessage = {
          role: "assistant", content: outcome.text === "" ? null : outcome.text,
          ...(outcome.reasoning !== "" ? { reasoning_content: outcome.reasoning } : {}),
          ...(calls.length > 0 ? { tool_calls: calls } : {}),
        };
        if (assistant.content !== null || calls.length > 0 || outcome.reasoning !== "") {
          this.context.push(assistant);
          this.record({ type: "message", at: this.stamp(), id: outcome.messageID, message: assistant });
        }
        if (cancelled) return this.interrupted(result);
        if (calls.length === 0) return result(outcome.finishReason === "length" ? "max_tokens" : "end_turn");
        for (const [index, call] of calls.entries()) {
          const run = abort.signal.aborted ? this.skipped(call) : await this.runTool(call, abort.signal);
          this.context.push(run.message);
          this.record({ type: "message", at: this.stamp(), message: run.message, tool: storedTool(run.tool) });
          if (run.cancelled) {
            for (const rest of calls.slice(index + 1)) {
              const skipped = this.skipped(rest);
              this.context.push(skipped.message);
              this.record({ type: "message", at: this.stamp(), message: skipped.message, tool: storedTool(skipped.tool) });
            }
            return this.interrupted(result);
          }
        }
        if (abort.signal.aborted) return this.interrupted(result);
      }
      return result("max_turn_requests");
    } catch (error) {
      if (abort.signal.aborted) return this.interrupted(result);
      throw error;
    } finally {
      if (this.turn === abort) this.turn = undefined;
    }
  }

  private interrupted(result: (stopReason: string) => TurnResult): TurnResult {
    this.record({ type: "interrupted", at: this.stamp() });
    return result("cancelled");
  }

  private mcpOffered(): McpTool[] {
    const denied = new Set(this.init.spec.deniedTools ?? []);
    return this.mcpTools.tools.filter((tool) => !denied.has(tool.fullName));
  }

  private deferred(): McpTool[] {
    return this.deferring ? this.mcpOffered().filter((tool) => !tool.alwaysLoad) : [];
  }

  private tools(): ChatTool[] {
    const deferred = this.deferred();
    const shown = this.mcpOffered().filter((tool) => !this.deferring || tool.alwaysLoad);
    return [
      ...this.builtins.map((tool): ChatTool => ({ type: "function", function: { name: tool.name, description: tool.description, parameters: tool.parameters } })),
      ...(deferred.length > 0 ? [toolSearchTool(deferred), callToolTool()] : []),
      ...shown.map(chatTool),
    ];
  }

  private builtin(name: string): BuiltinTool | undefined {
    return this.builtins.find((tool) => tool.name === name);
  }

  private budget(): number {
    return Math.floor(this.contextSize * CONTEXT_SHARE);
  }

  private estimate(messages: readonly ChatMessage[]): number {
    this.fixedTokens ??= estimateTokens(this.system) + estimateTokens(this.environment) + estimateTokens(JSON.stringify(this.tools()));
    return Math.ceil((this.fixedTokens + messages.reduce((sum, message) => sum + messageTokens(message), 0)) * this.calibration);
  }

  private lastHuman(): number {
    for (let index = this.context.length - 1; index >= 0; index -= 1) if (this.context[index]!.role === "user") return index;
    return 0;
  }

  private fit(): void {
    if (this.estimate(this.context) > this.budget()) this.compact(false);
  }

  private compact(forced: boolean): void {
    const budget = forced ? Math.floor(this.budget() / 2) : this.budget();
    const before = this.context.length;
    let changed = false;
    const over = (): boolean => this.estimate(this.context) > budget;
    const current = this.lastHuman();
    for (let index = 0; index < current && (over() || forced); index += 1) {
      const message = this.context[index]!;
      if (message.role === "assistant" && message.reasoning_content !== undefined) {
        const { reasoning_content: _dropped, ...rest } = message;
        this.context[index] = rest;
        changed = true;
      }
    }
    for (let index = 0; index < this.lastHuman() && over(); index += 1) {
      const message = this.context[index]!;
      if (message.role === "tool" && message.content.length > SHRUNK_RESULT) {
        this.context[index] = { ...message, content: `${message.content.slice(0, SHRUNK_RESULT)}\n… (앞선 출력 줄임)` };
        changed = true;
      }
    }
    while (over()) {
      const users = this.context.flatMap((message, index) => (message.role === "user" ? [index] : []));
      if (users.length < 2) break;
      this.context.splice(0, users[1]!);
      changed = true;
    }
    if (over()) {
      const tools = this.context.flatMap((message, index) => (message.role === "tool" ? [index] : []));
      for (const index of tools.slice(0, -2)) {
        if (!over()) break;
        const message = this.context[index]!;
        if (message.role === "tool" && message.content.length > SHRUNK_RESULT) {
          this.context[index] = { ...message, content: `${message.content.slice(0, SHRUNK_RESULT)}\n… (앞선 출력 줄임)` };
          changed = true;
        }
      }
    }
    if (this.context.length < before) {
      const first = this.context[0];
      if (first?.role === "user" && typeof first.content === "string" && !first.content.startsWith(TRIMMED_NOTE)) {
        this.context[0] = { ...first, content: `${TRIMMED_NOTE}\n\n${first.content}` };
      }
    }
    if (!changed && !forced) return;
    const id = newID("compact");
    this.events?.update({ kind: "compaction", id, status: "completed" });
    this.record({ type: "compacted", at: this.stamp(), id });
  }

  private requestMessages(): ChatMessage[] {
    const first = this.context.findIndex((message) => message.role === "user");
    return [{ role: "system", content: this.system }, ...this.context.map((message, index) => (index === first ? this.withEnvironment(message) : message))];
  }

  private withEnvironment(message: ChatMessage): ChatMessage {
    if (message.role !== "user" || this.environment === "") return message;
    if (typeof message.content === "string") return { role: "user", content: `${this.environment}\n\n${message.content}` };
    return { role: "user", content: [{ type: "text", text: this.environment }, ...message.content] };
  }

  private async step(signal: AbortSignal): Promise<ChatOutcome & { messageID: string; started: string[] }> {
    const messageID = newID("msg");
    let retried = false;
    for (;;) {
      let text = "";
      let reasoning = "";
      const started: string[] = [];
      try {
        const messages = this.requestMessages();
        const outcome = await this.init.endpoint.chat(
          { model: this.model ?? this.models[0] ?? "", messages, tools: this.tools(), thinking: this.thinking },
          (delta) => {
            if (delta.kind === "reasoning") {
              reasoning += delta.text;
              this.events?.update({ kind: "thought", text: delta.text });
            } else if (delta.kind === "text") {
              text += delta.text;
              this.events?.update({ kind: "agentText", text: delta.text, messageID });
            } else {
              started.push(delta.id);
              this.emitTool({ toolCallId: delta.id, name: delta.name, title: delta.name, kind: this.builtin(delta.name)?.kind ?? "other", status: "pending" }, true);
            }
          },
          signal,
        );
        if (outcome.usage !== undefined) {
          const estimated = this.estimate(this.context) / this.calibration;
          if (estimated > 0 && outcome.usage.prompt > 0) this.calibration = Math.min(Math.max(outcome.usage.prompt / estimated, 0.5), 3);
          this.events?.update({ kind: "usage", used: outcome.usage.prompt + outcome.usage.completion, size: this.contextSize });
        }
        return { ...outcome, messageID, started };
      } catch (error) {
        if (signal.aborted) return { text, reasoning, toolCalls: [], finishReason: "cancelled", messageID, started };
        for (const id of started) this.emitTool({ toolCallId: id, status: "failed", text: connectionErrorText(error) }, false);
        if (error instanceof ContextOverflow && !retried) {
          retried = true;
          if (error.contextSize !== undefined) this.contextSize = error.contextSize;
          this.calibration = Math.min(this.calibration * 1.5, 3);
          this.compact(true);
          continue;
        }
        throw error;
      }
    }
  }

  private skipped(call: ChatToolCall): ToolRun {
    return {
      message: { role: "tool", tool_call_id: call.id, content: "사용자가 턴을 멈춰 실행하지 않았습니다." },
      tool: { name: call.function.name, title: call.function.name, kind: "other", failed: true },
      cancelled: true,
    };
  }

  private emitTool(update: ToolCallUpdate, created: boolean): void {
    this.events?.update({ kind: "toolCall", update, created });
  }

  private async runTool(call: ChatToolCall, signal: AbortSignal): Promise<ToolRun> {
    const { spec } = this.init;
    const deferring = this.deferred().length > 0;
    const outer = parseArguments(call.function.arguments);
    const wrapped = deferring && call.function.name === CALL_TOOL && this.builtin(CALL_TOOL) === undefined;
    const name = wrapped ? jstr(outer?.name)?.trim() || CALL_TOOL : call.function.name;
    const input = wrapped ? innerArguments(outer) : outer;
    const builtin = this.builtin(name);
    const mcpTool = builtin === undefined ? this.mcpTools.find(name) : undefined;
    const search = builtin === undefined && name === TOOL_SEARCH && deferring;
    const shape: ToolShape = builtin !== undefined && input !== undefined
      ? builtin.shape(input, spec.cwd)
      : search
        ? { kind: "search", title: `${TOOL_SEARCH} ${typeof input?.query === "string" ? input.query : ""}`.trim() }
        : { kind: builtin?.kind ?? "other", title: name };
    const finish = (text: string, failed: boolean, cancelled = false): ToolRun => {
      this.emitTool({ toolCallId: call.id, status: failed ? "failed" : "completed", text: clip(text, DISPLAY_LIMIT) }, false);
      return {
        message: { role: "tool", tool_call_id: call.id, content: clip(text, TOOL_RESULT_LIMIT) },
        tool: {
          name, title: shape.title, kind: shape.kind, failed,
          ...(shape.locations !== undefined ? { locations: shape.locations } : {}),
          ...(shape.diffs !== undefined ? { diffs: shape.diffs } : {}),
        },
        cancelled,
      };
    };
    this.emitTool({
      toolCallId: call.id, name, title: shape.title, kind: shape.kind, status: "pending",
      rawInput: input ?? { arguments: call.function.arguments },
      ...(shape.locations !== undefined ? { locations: shape.locations } : {}),
      ...(shape.diffs !== undefined ? { diffs: shape.diffs } : {}),
    }, true);
    if (input === undefined) return finish(`인자를 JSON 오브젝트로 읽지 못했습니다: ${call.function.arguments.slice(0, 300)}`, true);
    if (wrapped && name === CALL_TOOL) return finish(`${CALL_TOOL} 의 name 에 부를 도구 이름을 넣습니다.`, true);
    if (search) return finish(searchResultText(searchTools(this.deferred(), input)), false);
    if (builtin === undefined && mcpTool === undefined) {
      const known = this.tools().map((tool) => tool.function.name).join(", ");
      return finish(`없는 도구입니다: ${name}. 쓸 수 있는 도구: ${known}`, true);
    }
    const verdict = await this.authorize(name, input, shape, call.id, builtin, signal);
    if (!verdict.allowed) return finish(verdict.reason, true, verdict.cancelled === true);
    this.emitTool({ toolCallId: call.id, status: "in_progress" }, false);
    try {
      if (builtin !== undefined) {
        const outcome = await builtin.run(input, { cwd: spec.cwd, env: spec.env, signal });
        return finish(outcome.text, outcome.failed, signal.aborted);
      }
      const outcome = await this.mcpTools.call(mcpTool!, input, signal);
      if (outcome.images.length > 0) this.emitTool({ toolCallId: call.id, images: outcome.images }, false);
      return finish(outcome.text === "" ? "(빈 결과)" : outcome.text, outcome.failed, signal.aborted);
    } catch (error) {
      return finish(`도구가 실패했습니다: ${error instanceof Error ? error.message : String(error)}`, true, signal.aborted);
    }
  }

  private policy(builtin: BuiltinTool | undefined): "allow" | "ask" | "deny" {
    if (this.mode === SESSION_MODE.bypass) return "allow";
    if (builtin === undefined) return "ask";
    if (builtin.edits) return this.mode === SESSION_MODE.plan ? "deny" : this.mode === SESSION_MODE.acceptEdits ? "allow" : "ask";
    return builtin.kind === "execute" ? "ask" : "allow";
  }

  private async authorize(name: string, input: JSONObject, shape: ToolShape, toolUseID: string, builtin: BuiltinTool | undefined, signal: AbortSignal): Promise<Verdict> {
    const { spec } = this.init;
    let guard: { kind: "ask" | "deny"; reason: string } | undefined;
    try {
      guard = spec.gate?.({ toolName: name, input, cwd: spec.cwd, mode: this.mode });
    } catch {
      guard = { kind: "ask", reason: t("The gate couldn't judge this call, so asking.") };
    }
    if (guard?.kind === "deny") return { allowed: false, reason: guard.reason };
    const policy = this.policy(builtin);
    if (policy === "deny") return { allowed: false, reason: "계획 모드에서는 파일을 고치지 않습니다. 계획을 먼저 답하고, 사용자가 모드를 바꾸면 고칩니다." };
    if (guard === undefined && (policy === "allow" || this.sessionAllowed.has(name))) return { allowed: true };
    const events = this.events;
    if (events === undefined) return { allowed: false, reason: "권한을 물을 곳이 없습니다.", cancelled: true };
    const options: PermissionOption[] = [
      { optionId: ALLOW_ONCE, name: t("Allow"), kind: "allow_once" },
      ...(guard === undefined ? [{ optionId: ALLOW_SESSION, name: t("Allow for this session"), kind: "allow_always" as const }] : []),
      { optionId: REJECT, name: t("Deny"), kind: "reject_once" },
    ];
    const decision = await events.permission({
      toolUseID, toolName: name, title: shape.title, kind: shape.kind, input: input as JSONValue, options,
      ...(shape.diffs !== undefined ? { diffs: shape.diffs } : {}),
      ...(guard !== undefined ? { guardReason: guard.reason } : {}),
    }, signal);
    if (decision.kind === "cancelled") return { allowed: false, reason: "권한 요청이 취소되었습니다.", cancelled: true };
    if (decision.optionId === ALLOW_ONCE) return { allowed: true };
    if (decision.optionId === ALLOW_SESSION) {
      this.sessionAllowed.add(name);
      return { allowed: true };
    }
    const feedback = decision.feedback?.trim();
    return {
      allowed: false,
      reason: feedback !== undefined && feedback !== ""
        ? `사용자가 이 호출을 거절하고 이렇게 말했습니다: ${feedback}`
        : "사용자가 이 호출을 거절했습니다. 다른 방법을 찾거나 사용자에게 어떻게 할지 묻습니다.",
    };
  }
}
