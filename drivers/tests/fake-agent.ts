import type { PermissionDecision, SessionConfigOption, SessionUpdate } from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";
import type { McpAction, McpServerState } from "../../shared/session/session-panel.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import {
  decodeConfigOptions, decodeElicitation, decodeModes, decodePermissionRequest, decodeSessionUpdate, permissionOutcome,
} from "../agy/stdio-decode.ts";
import {
  AgentAuthRequired, NO_SESSION_ABILITIES,
  type AgentConnection, type AgentConnectionEvents, type AgentInspectTopic, type AgentMcpControl, type AgentOptions, type AgentTurnEvent, type FileRewind,
  type ForkPoint, type InspectSection, type ListedSession, type McpSignIn, type PromptInput, type ReloadOutcome, type SessionAbilities, type SessionClose, type SessionOpen,
  type SessionOpened, type SteerOutcome, type TaskOutput, type TurnResult,
} from "../connection/connection.ts";

export type FakeUpdate = JSONObject | SessionUpdate;

function neutral(update: FakeUpdate): SessionUpdate {
  return "sessionUpdate" in update ? decodeSessionUpdate(update) : update as SessionUpdate;
}

export interface FakeAgentInit {
  sessionID?: string;
  modes?: { current: string; ids: string[] };
  configOptions?: JSONObject[];
  newSessionError?: { code: number; message: string };
  fork?: boolean;
  steering?: boolean;
  abilities?: Partial<SessionAbilities>;
  openDelayMs?: number;
  spec?: AgentSessionSpec;
  open?: SessionOpen;
  subagentTool?: string;
  agentVersion?: string;
}

export type PromptScript = (agent: FakeAgent, input: { sessionID: string; prompt: JSONValue[]; text: string }) => Promise<string | void> | string | void;

export interface FakeOpen {
  kind: "new" | "load" | "resume" | "fork";
  sessionID?: string;
  at?: string;
  cwd?: string;
}

const DEFAULT_MODES = { current: "default", ids: ["default", "acceptEdits", "plan", "bypassPermissions"] };

function defaultConfig(modes: { current: string; ids: string[] }): JSONObject[] {
  return [
    {
      id: "model", name: "Model", category: "model", type: "select", currentValue: "sonnet",
      options: [{ value: "sonnet", name: "Sonnet" }, { value: "haiku", name: "Haiku" }],
    },
    {
      id: "effort", name: "Effort", category: "thought_level", type: "select", currentValue: "medium",
      options: [{ value: "low", name: "Low" }, { value: "medium", name: "Medium" }, { value: "high", name: "High" }],
    },
    {
      id: "mode", name: "Mode", category: "mode", type: "select", currentValue: modes.current,
      options: modes.ids.map((id) => ({ value: id, name: id })),
    },
  ];
}

export class FakeAgent implements AgentConnection {
  readonly calls: string[] = [];
  readonly opens: FakeOpen[] = [];
  readonly prompts: { sessionID: string; text: string; input: PromptInput }[] = [];
  readonly configChanges: { configId: string; value: string }[] = [];
  readonly forks: (ForkPoint | undefined)[] = [];
  readonly steered: string[] = [];
  readonly discards: boolean[] = [];
  readonly asked: string[] = [];
  readonly stoppedTasks: string[] = [];
  stopTaskError: Error | undefined;
  readonly backgrounded: (string | undefined)[] = [];
  readonly renamed: string[] = [];
  configError: { configID: string; error: Error } | undefined;
  readonly mcpActions: { action: McpAction; server: string }[] = [];
  subagentReads = 0;
  private running_ = 0;
  cancelled = 0;
  replay: FakeUpdate[] = [];
  listed: JSONObject[] = [];
  subagentTranscripts: FakeUpdate[][] = [];
  mcpServerStates: McpServerState[] = [];
  sideAnswer: string | undefined = "곁가지 답";
  taskOutputs: Record<string, string> = {};
  taskOutputTruncated = false;
  fileRewind: FileRewind | undefined;
  readonly fileRewinds: { point: ForkPoint; dryRun: boolean }[] = [];
  reloadOutcome: ReloadOutcome | Error = { summary: "플러그인 1개를 다시 읽었습니다" };
  reloads = 0;
  inspected: Partial<Record<AgentInspectTopic, InspectSection[]>> = {};
  mcpFailing: string | undefined;
  mcpSignIn: McpSignIn | undefined;
  readonly mcpSignIns: string[] = [];
  script: PromptScript | undefined;

  opening: SessionOpen;
  private events: AgentConnectionEvents | undefined;
  private running = false;
  private config: JSONObject[];
  private forkCount = 0;
  private openedID: string | undefined;

  constructor(private readonly init: FakeAgentInit = {}) {
    this.config = init.configOptions ?? defaultConfig(init.modes ?? DEFAULT_MODES);
    this.opening = init.open ?? { kind: "new" };
  }

  get spec(): AgentSessionSpec | undefined {
    return this.init.spec;
  }

  get isRunning(): boolean {
    return this.running;
  }

  start(events: AgentConnectionEvents): number | undefined {
    this.events = events;
    this.running = true;
    return undefined;
  }

  closeInput(): void {
    this.exit(0);
  }

  signal(_signal: number): void {
    this.exit(143);
  }

  exit(code: number, stderrTail = ""): void {
    if (!this.running) return;
    this.running = false;
    queueMicrotask(() => this.events?.exited(code, stderrTail));
  }

  emit(update: SessionUpdate): void {
    queueMicrotask(() => this.events?.update(update));
  }

  update(sessionID: string, update: JSONObject): void {
    if (this.openedID !== undefined && sessionID !== this.openedID) return;
    this.emit(decodeSessionUpdate(update));
  }

  say(sessionID: string, text: string): void {
    this.update(sessionID, { sessionUpdate: "agent_message_chunk", content: { type: "text", text } });
  }

  backgroundTask(update: BackgroundTaskUpdate): void {
    queueMicrotask(() => this.events?.backgroundTask?.(update));
  }

  mcpServers(servers: McpServerState[]): void {
    this.mcpServerStates = servers;
    queueMicrotask(() => this.events?.mcpServers?.(servers));
  }

  agentTurn(event: AgentTurnEvent): void {
    queueMicrotask(() => this.events?.agentTurn?.(event));
  }

  async request(method: string, params: JSONObject, withdrawn?: AbortSignal): Promise<JSONValue> {
    const events = this.events;
    if (events === undefined) throw new Error("fake: 띄우지 않았습니다");
    await Promise.resolve();
    if (method === "session/request_permission") {
      const request = decodePermissionRequest(params);
      if (request === undefined) return permissionOutcome({ kind: "cancelled" });
      const decision = await events.permission(request, withdrawn);
      this.decisions.push(decision);
      return permissionOutcome(decision);
    }
    if (method === "elicitation/create") return events.elicitation(decodeElicitation(params), withdrawn);
    throw new Error(`fake: ${method}`);
  }

  readonly decisions: PermissionDecision[] = [];

  get sessionID(): string {
    return this.openedID ?? this.init.sessionID ?? "fake-session-1";
  }

  private abilities(): SessionAbilities {
    return { ...NO_SESSION_ABILITIES, fork: this.init.fork === true, steering: this.init.steering === true, ...this.init.abilities };
  }

  private options_(): AgentOptions & { current: string } {
    const modes = this.init.modes ?? DEFAULT_MODES;
    return {
      current: modes.current,
      modes: decodeModes({ availableModes: modes.ids.map((mode) => ({ id: mode, name: mode })) }).modes,
      configOptions: decodeConfigOptions(this.config),
    };
  }

  async open(): Promise<SessionOpened> {
    const open = this.opening;
    this.calls.push("open");
    if (this.init.openDelayMs !== undefined) await new Promise((resolve) => setTimeout(resolve, this.init.openDelayMs));
    const cwd = this.init.spec?.cwd;
    const where = cwd !== undefined ? { cwd } : {};
    if (open.kind === "new") {
      this.opens.push({ kind: "new", ...where });
      const error = this.init.newSessionError;
      if (error !== undefined) throw error.code === -32000 ? new AgentAuthRequired() : new Error(error.message);
      this.openedID = this.init.sessionID ?? "fake-session-1";
    } else if (open.kind === "fork") {
      this.opens.push({ kind: "fork", sessionID: open.sessionID, ...(open.at !== undefined ? { at: open.at } : {}), ...where });
      this.openedID = this.init.sessionID ?? `forked-${open.sessionID}`;
      for (const update of this.replay) this.events?.update(neutral(update));
    } else {
      this.opens.push({ kind: open.replay ? "load" : "resume", sessionID: open.sessionID, ...where });
      this.openedID = open.sessionID;
      if (open.replay) for (const update of this.replay) this.events?.update(neutral(update));
    }
    const options = this.options_();
    return {
      sessionID: this.openedID,
      modes: { current: options.current, modes: options.modes },
      configOptions: options.configOptions,
      abilities: this.abilities(),
      ...(this.init.agentVersion !== undefined ? { agentVersion: this.init.agentVersion } : {}),
    };
  }

  async options(): Promise<AgentOptions> {
    this.calls.push("options");
    const { modes, configOptions } = this.options_();
    return { modes, configOptions };
  }

  async prompt(input: PromptInput): Promise<TurnResult> {
    this.calls.push("prompt");
    const sessionID = this.sessionID;
    const blocks: JSONValue[] = input.text === "" ? [] : [{ type: "text", text: input.text }];
    this.prompts.push({ sessionID, text: input.text, input });
    let stop: string;
    this.running_ += 1;
    try {
      stop = (await this.script?.(this, { sessionID, prompt: blocks, text: input.text })) ?? "end_turn";
    } finally {
      this.running_ -= 1;
    }
    await Promise.resolve();
    return { stopReason: stop, usage: { inputTokens: 10, outputTokens: 5, totalTokens: 15 } };
  }

  async steer(input: PromptInput): Promise<SteerOutcome> {
    this.calls.push("steer");
    if (this.init.steering !== true) throw new Error("fake: 끼워 넣기를 받지 않는다");
    if (this.running_ === 0) return "idle";
    this.steered.push(input.text);
    return "injected";
  }

  cancel(): void {
    this.calls.push("cancel");
    this.cancelled += 1;
  }

  async setConfig(configID: string, value: string): Promise<SessionConfigOption[] | undefined> {
    this.calls.push("config");
    if (this.configError?.configID === configID) throw this.configError.error;
    this.configChanges.push({ configId: configID, value });
    this.config = this.config.map((option) => (option.id === configID ? { ...option, currentValue: value } : option));
    return decodeConfigOptions(this.config);
  }

  async listSessions(_cwd: string): Promise<ListedSession[]> {
    this.calls.push("list");
    return this.listed.flatMap((entry): ListedSession[] => {
      if (typeof entry.sessionId !== "string") return [];
      return [{
        sessionID: entry.sessionId,
        ...(typeof entry.title === "string" ? { title: entry.title } : {}),
        ...(typeof entry.updatedAt === "string" ? { updatedAt: entry.updatedAt } : {}),
        ...(typeof entry.cwd === "string" ? { cwd: entry.cwd } : {}),
      }];
    });
  }

  async fork(point?: ForkPoint): Promise<SessionOpen> {
    this.calls.push("fork");
    if (this.init.fork !== true) throw new Error("fake: 가르기를 받지 않는다");
    this.forks.push(point);
    this.forkCount += 1;
    return { kind: "resume", sessionID: `fork-${this.forkCount}`, replay: true };
  }

  get subagents(): { readonly tool: string; transcripts(): Promise<SessionUpdate[][]> } | undefined {
    const tool = this.init.subagentTool;
    if (tool === undefined) return undefined;
    return {
      tool,
      transcripts: async () => {
        this.subagentReads += 1;
        return this.subagentTranscripts.map((updates) => updates.map((update) => neutral(update)));
      },
    };
  }

  async sideQuestion(question: string): Promise<string | undefined> {
    this.asked.push(question);
    return this.sideAnswer;
  }

  async stopTask(taskID: string): Promise<void> {
    if (this.stopTaskError !== undefined) throw this.stopTaskError;
    this.stoppedTasks.push(taskID);
  }

  async sendToBackground(toolUseID?: string): Promise<void> {
    this.backgrounded.push(toolUseID);
  }

  async rename(title: string): Promise<void> {
    this.renamed.push(title);
  }

  async taskOutput(taskID: string): Promise<TaskOutput | undefined> {
    const text = this.taskOutputs[taskID];
    return text === undefined ? undefined : { text, truncated: this.taskOutputTruncated };
  }

  async rewindFiles(point: ForkPoint, options: { dryRun: boolean }): Promise<FileRewind> {
    this.fileRewinds.push({ point, dryRun: options.dryRun });
    return this.fileRewind ?? { canRewind: false, files: [], error: "지점이 없습니다." };
  }

  async reload(): Promise<ReloadOutcome> {
    this.reloads += 1;
    if (this.reloadOutcome instanceof Error) throw this.reloadOutcome;
    return this.reloadOutcome;
  }

  async inspect(topic: AgentInspectTopic): Promise<InspectSection[]> {
    return this.inspected[topic] ?? [];
  }

  get mcp(): AgentMcpControl {
    const signIn = this.mcpSignIn;
    return {
      status: async () => this.mcpServerStates,
      act: async (action, server) => {
        if (server === this.mcpFailing) throw new Error("Server not found");
        this.mcpActions.push({ action, server });
      },
      ...(signIn !== undefined ? {
        signIn: async (server: string) => {
          this.mcpSignIns.push(server);
          return signIn;
        },
      } : {}),
    };
  }

  async close(options: SessionClose = {}): Promise<void> {
    this.calls.push("close");
    this.discards.push(options.discard === true);
  }
}

export async function until(condition: () => boolean, timeoutMs = 3_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error("until: 시간 초과");
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}
