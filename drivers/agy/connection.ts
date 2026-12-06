import { randomUUID } from "node:crypto";
import { homedir } from "node:os";
import {
  SESSION_MODE, type PermissionDecision, type PermissionRequest, type SessionConfigOption, type SessionMode, type SessionUpdate,
} from "../../shared/session/agent-protocol.ts";
import { jarr, jget, jint, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import type { PlanUsage } from "../../shared/session/plan-usage.ts";
import { t } from "../../shared/i18n.ts";
import type { McpAction, McpServerState } from "../../shared/session/session-panel.ts";
import type { AgentMcpServer, AgentSessionSpec } from "../agents/agent.ts";
import {
  AgentAuthRequired, AgentError, AgentUnsupported, NO_SESSION_ABILITIES,
  type AgentConnection, type AgentConnectionEvents, type AgentMcpControl, type AgentOptions, type FileRewind, type ForkPoint, type ListedSession,
  type PromptInput, type SessionClose, type SessionOpen, type SessionOpened, type SteerOutcome, type TurnResult,
} from "../connection/connection.ts";
import { AgentProcess, type AgentLaunchCommand, type AgentTransport } from "../connection/process.ts";
import { AgyStdioClient, stdioErrorText, isAuthRequired, type AgyStdioInitialize } from "./stdio-client.ts";
import {
  AGY_SUBAGENT_TOOL, decodeConfigOptions, decodeElicitation, decodeModes, decodePermissionRequest, decodeSessionUpdate, decodeTurnUsage, modeToAgy,
  permissionOutcome,
} from "./stdio-decode.ts";
import type { AgyBlanks } from "./blanks.ts";
import { AgyFlow } from "./flow.ts";
import { AGY_CSRF_ENV, AgyLanguageServer } from "./language-server.ts";
import { agyPlanUsage } from "./quota.ts";
import { agyStepResult, isSessionMcpTool, resultUpdate, type AgyToolResult } from "./tool-result.ts";

export interface AgyConnectionInit {
  spec: AgentSessionSpec;
  open: SessionOpen;
  command: AgentLaunchCommand;
  sessionParams: JSONObject;
  dataRoot?: string;
  subagentSessions(sessionID: string): string[];
  toolResults?(sessionID: string): Map<string, AgyToolResult>;
  transport?: AgentTransport;
  languageServer?: AgyServer;
  blanks?: AgyBlanks;
}

export type AgyServer = Pick<AgyLanguageServer, "available" | "call"> & Partial<Pick<AgyLanguageServer, "stream">>;


const USER_STEP = "CORTEX_STEP_TYPE_USER_INPUT";
const PLANNER_STEP = "CORTEX_STEP_TYPE_PLANNER_RESPONSE";
const ERROR_STEP = "CORTEX_STEP_TYPE_ERROR_MESSAGE";
const STEP_DONE = "CORTEX_STEP_STATUS_DONE";
const STEP_WAITING = "CORTEX_STEP_STATUS_WAITING";

const SIDE_QUESTION_TIMEOUT_MS = 170_000;
const SIDE_QUESTION_POLL_MS = 400;
const BLANK_ATTACH_TIMEOUT_MS = 1_000;
const BLANK_DELETE_TIMEOUT_MS = 10_000;
const SIDE_QUESTION_DENIAL = "Tools are not available in this side question. Answer from the conversation so far.";
const FLOW_ATTACH_TIMEOUT_MS = 5_000;
const PAST_CHILDREN_BUDGET_MS = 15_000;
const PROBE_DELETE_TIMEOUT_MS = 10_000;
const RESULT_READ_ATTEMPTS = 5;
const RESULT_READ_RETRY_MS = 200;

const sleep = (milliseconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));

function fileUriPath(uri: string | undefined): string | undefined {
  if (uri === undefined || !uri.startsWith("file://")) return undefined;
  try {
    return decodeURI(uri.slice("file://".length));
  } catch {
    return undefined;
  }
}

export function revertPreview(reply: JSONValue): FileRewind {
  const files: string[] = [];
  const removed: string[] = [];
  const restored: string[] = [];
  let insertions = 0;
  let deletions = 0;
  for (const preview of jarr(jget(reply, "codeEditPreviews")) ?? []) {
    const path = fileUriPath(jstr(jget(preview, "fileUri")));
    if (path === undefined) continue;
    files.push(path);
    const action = jstr(jget(preview, "actionType"));
    if (action === "CODE_REVERT_ACTION_TYPE_DELETE") removed.push(path);
    else if (action === "CODE_REVERT_ACTION_TYPE_CREATE") restored.push(path);
    for (const line of jarr(jget(preview, "diff", "lines")) ?? []) {
      const type = jstr(jget(line, "type"));
      if (type === "UNIFIED_DIFF_LINE_TYPE_INSERT") insertions += 1;
      else if (type === "UNIFIED_DIFF_LINE_TYPE_DELETE") deletions += 1;
    }
  }
  return {
    canRewind: true, files, insertions, deletions,
    ...(removed.length > 0 ? { removed } : {}), ...(restored.length > 0 ? { restored } : {}),
  };
}

function underParent(update: SessionUpdate, parent: string): SessionUpdate | undefined {
  switch (update.kind) {
    case "agentText":
    case "thought":
      return { ...update, parentToolUseID: update.parentToolUseID ?? parent };
    case "toolCall":
      return { ...update, update: { ...update.update, parentToolUseID: update.update.parentToolUseID ?? parent } };
    default:
      return undefined;
  }
}

function stdioMcpServers(servers: readonly AgentMcpServer[]): JSONValue[] {
  return servers.map((server) => ({ type: "http", name: server.name, url: server.url, headers: server.headers }));
}

export function stdioPromptBlocks(input: PromptInput): JSONValue[] {
  const blocks: JSONValue[] = [];
  for (const image of input.images) blocks.push({ type: "image", mimeType: image.mediaType, data: Buffer.from(image.data).toString("base64") });
  if (input.text.trim() !== "") blocks.push({ type: "text", text: input.text });
  for (const file of input.files) {
    const name = file.path.split("/").filter((part) => part !== "").at(-1) ?? file.path;
    blocks.push({ type: "resource_link", uri: `file://${encodeURI(file.path)}`, name: file.directory ? `${name}/` : name });
  }
  if (blocks.length === 0) blocks.push({ type: "text", text: "" });
  return blocks;
}

function mcpState(state: JSONValue): McpServerState | undefined {
  const name = jstr(jget(state, "spec", "serverName"));
  if (name === undefined) return undefined;
  const raw = jstr(jget(state, "status")) ?? "";
  const disabled = jget(state, "spec", "disabled") === true;
  const status = disabled ? "disabled"
    : raw === "MCP_SERVER_STATUS_READY" ? "connected"
      : raw === "MCP_SERVER_STATUS_PENDING" ? "pending"
        : raw === "MCP_SERVER_STATUS_ERROR" ? (jstr(jget(state, "authUrl")) ? "needs-auth" : "failed")
          : raw === "MCP_SERVER_STATUS_DISABLED_BY_ADMIN" ? "disabled" : raw.replace(/^MCP_SERVER_STATUS_/, "").toLowerCase();
  const command = jstr(jget(state, "spec", "command"));
  const url = jstr(jget(state, "spec", "serverUrl")) ?? jstr(jget(state, "spec", "url"));
  const args = (jarr(jget(state, "spec", "args")) ?? []).flatMap((arg) => (typeof arg === "string" ? [arg] : []));
  const detail = [command === undefined ? url : [command, ...args].join(" "), jstr(jget(state, "error"))].filter((part) => part !== undefined && part !== "").join(" · ");
  return { name, status, ...(detail !== "" ? { detail } : {}) };
}

const BYPASS_MODE: SessionMode = {
  id: SESSION_MODE.bypass, name: "Bypass permissions", description: "Approve every tool call without asking.",
};

function isModeOption(option: SessionConfigOption): boolean {
  return option.category === "mode" || (option.category === undefined && option.id === "mode");
}

export class AgyConnection implements AgentConnection {
  private client: AgyStdioClient | undefined;
  private events: AgentConnectionEvents | undefined;
  private sessionID: string | undefined;
  private pid: number | undefined;
  private configIDs = new Set<string>();
  private modeConfigIDs = new Set<string>();
  private readonly childLoads = new Map<string, SessionUpdate[]>();
  private readonly liveChildren = new Map<string, string>();
  private childQueue: Promise<void> = Promise.resolve();
  private flow: AgyFlow | undefined;
  private readonly server: AgyServer | undefined;
  private readonly csrf = randomUUID();
  private serverReady = false;
  private initializing: Promise<AgyStdioInitialize> | undefined;
  private created: string | undefined;
  private prompted = false;
  private readonly sessionToolCalls = new Set<string>();
  private readonly resultSought = new Set<string>();
  private readonly replayedCalls = new Map<string, Set<string>>();
  private readonly replaying = new Set<string>();
  private readonly resultFloor = new Map<string, number>();
  private bypassing: boolean;
  private agyMode: string | undefined;

  constructor(private readonly init: AgyConnectionInit) {
    this.bypassing = init.spec.skipPermissions === true && init.spec.bare !== true;
    if (init.languageServer !== undefined) {
      this.server = init.languageServer;
    } else if (init.transport === undefined) {
      this.server = new AgyLanguageServer({
        csrf: this.csrf, home: init.spec.env.HOME || homedir(), pid: () => this.pid,
        ...(init.dataRoot !== undefined ? { dataRoot: init.dataRoot } : {}),
      });
    }
  }

  get isRunning(): boolean {
    return this.client?.isRunning ?? false;
  }

  start(events: AgentConnectionEvents): number | undefined {
    this.events = events;
    const { command } = this.init;
    const transport = this.init.transport ?? new AgentProcess({ ...command, env: { ...command.env, [AGY_CSRF_ENV]: this.csrf } });
    const client = new AgyStdioClient(transport, {
      update: (update, sessionID) => {
        if (sessionID !== undefined && this.sessionID !== undefined && sessionID !== this.sessionID) {
          const collecting = this.childLoads.get(sessionID);
          if (collecting !== undefined) {
            const collected = decodeSessionUpdate(update);
            collecting.push(collected);
            this.watchResult(sessionID, collected, true);
            return;
          }
          const parent = this.liveChildren.get(sessionID);
          const routed = parent === undefined ? undefined : underParent(decodeSessionUpdate(update), parent);
          if (routed !== undefined) {
            events.update(routed);
            this.watchResult(sessionID, routed, this.replaying.has(sessionID), parent);
          }
          return;
        }
        const decoded = this.withBypass(decodeSessionUpdate(update));
        if (decoded === undefined) return;
        events.update(decoded);
        const conversation = sessionID ?? this.sessionID;
        this.watchResult(conversation, decoded, conversation !== undefined && this.replaying.has(conversation));
      },
      permission: async (params) => {
        const request = decodePermissionRequest(params);
        if (request === undefined) return permissionOutcome({ kind: "cancelled" });
        const decision = await events.permission(this.bypassing ? { ...request, autoApprove: true } : request);
        await this.deliverDenial(jstr(jget(params, "sessionId")), request, decision);
        return permissionOutcome(decision);
      },
      elicitation: (params) => events.elicitation(decodeElicitation(params)),
      exited: (code, stderrTail) => {
        this.flow?.stop();
        this.init.blanks?.leave(this);
        events.exited(code, stderrTail);
      },
    });
    this.client = client;
    this.pid = client.start();
    this.init.blanks?.join(this);
    return this.pid;
  }

  private modesWithBypass(modes: { current?: string; modes: SessionMode[] }): { current?: string; modes: SessionMode[] } {
    const listed = modes.modes.some((mode) => mode.id === BYPASS_MODE.id) ? modes.modes : [...modes.modes, BYPASS_MODE];
    return { modes: listed, ...(this.bypassing ? { current: BYPASS_MODE.id } : modes.current !== undefined ? { current: modes.current } : {}) };
  }

  private optionsWithBypass(options: SessionConfigOption[]): SessionConfigOption[] {
    return options.map((option) => {
      if (!isModeOption(option)) return option;
      const choices = option.options.some((choice) => choice.value === BYPASS_MODE.id)
        ? option.options : [...option.options, { value: BYPASS_MODE.id, name: BYPASS_MODE.name, description: BYPASS_MODE.description! }];
      return { ...option, options: choices, currentValue: this.bypassing ? BYPASS_MODE.id : option.currentValue };
    });
  }

  private withBypass(update: SessionUpdate): SessionUpdate | undefined {
    if (this.init.spec.bare === true) return update;
    if (update.kind === "configOptions") {
      this.noteAgyMode(update.options);
      return { kind: "configOptions", options: this.optionsWithBypass(update.options) };
    }
    if (update.kind === "mode") {
      this.agyMode = update.modeID;
      if (this.bypassing) return undefined;
    }
    return update;
  }

  private noteAgyMode(options: readonly SessionConfigOption[]): void {
    this.agyMode = options.find(isModeOption)?.currentValue ?? this.agyMode;
  }

  private async setAgyMode(client: AgyStdioClient, sessionID: string, mode: string): Promise<SessionConfigOption[] | undefined> {
    const [configID] = this.modeConfigIDs;
    if (configID === undefined) {
      await client.setMode(sessionID, modeToAgy(mode));
      this.agyMode = mode;
      return undefined;
    }
    const options = jget(await client.setConfigOption(sessionID, configID, modeToAgy(mode)), "configOptions");
    this.agyMode = mode;
    return options === undefined || options === null ? undefined : decodeConfigOptions(options);
  }

  private async setMode(client: AgyStdioClient, sessionID: string, mode: string): Promise<SessionConfigOption[] | undefined> {
    const was = this.bypassing;
    let options: SessionConfigOption[] | undefined;
    if (mode === BYPASS_MODE.id) {
      if (this.agyMode !== SESSION_MODE.default) options = await this.setAgyMode(client, sessionID, SESSION_MODE.default);
      this.bypassing = true;
    } else {
      this.bypassing = false;
      try {
        options = await this.setAgyMode(client, sessionID, mode);
      } catch (error) {
        if (was && this.agyMode !== undefined) this.events?.update({ kind: "mode", modeID: this.agyMode });
        throw error;
      }
    }
    if (this.modeConfigIDs.size === 0) this.events?.update({ kind: "mode", modeID: mode });
    return options === undefined ? undefined : this.optionsWithBypass(options);
  }

  private require(): { client: AgyStdioClient; sessionID: string } {
    if (this.client === undefined || this.sessionID === undefined) throw new AgentError("closed", t("The session isn't running."));
    return { client: this.client, sessionID: this.sessionID };
  }

  private request(): JSONObject {
    const { spec } = this.init;
    return { cwd: spec.cwd, mcpServers: stdioMcpServers(spec.mcpServers), ...this.init.sessionParams };
  }

  async open(): Promise<SessionOpened> {
    const { open } = this.init;
    const client = this.client;
    if (client === undefined) throw new AgentError("closed", t("The agent hasn't been started."));
    let result: JSONValue;
    let version: string | undefined;
    try {
      version = (await this.initialize(client)).agentVersion;
      const params = this.request();
      if (open.kind === "new") result = await client.newSession(params);
      else if (open.kind === "fork") throw new AgentUnsupported(t("This agent opens forks as resumed sessions."));
      else if (open.replay) {
        this.replaying.add(open.sessionID);
        result = await client.loadSession({ ...params, sessionId: open.sessionID });
      } else result = await client.resumeSession({ ...params, sessionId: open.sessionID });
    } catch (error) {
      if (isAuthRequired(error)) throw new AgentAuthRequired();
      throw new AgentError("rejected", stdioErrorText(error));
    } finally {
      if (open.kind === "resume") this.replaying.delete(open.sessionID);
    }
    const sessionID = jstr(jget(result, "sessionId")) ?? (open.kind === "resume" ? open.sessionID : undefined);
    if (sessionID === undefined) throw new AgentError("rejected", t("The agent didn't return a session id."));
    this.sessionID = sessionID;
    if (open.kind === "new") this.created = sessionID;
    const bare = this.init.spec.bare === true;
    const modes = jget(result, "modes");
    const options = jget(result, "configOptions");
    const listed = options === undefined || options === null ? undefined : decodeConfigOptions(options);
    this.configIDs = new Set((listed ?? []).map((option) => option.id));
    this.modeConfigIDs = new Set((listed ?? []).filter(isModeOption).map((option) => option.id));
    const decodedModes = modes === undefined || modes === null ? undefined : decodeModes(modes);
    this.agyMode = decodedModes?.current;
    this.noteAgyMode(listed ?? []);
    if (this.bypassing && this.agyMode !== undefined && this.agyMode !== SESSION_MODE.default) {
      await this.setAgyMode(client, sessionID, SESSION_MODE.default).catch(() => { this.bypassing = false; });
    }
    const configOptions = listed === undefined || bare ? listed : this.optionsWithBypass(listed);
    this.serverReady = this.init.spec.bare !== true && (await this.server?.available()) === true;
    void this.init.blanks?.settle(this);
    await this.fillReplayed(sessionID, (update) => this.events?.update(update));
    if (this.serverReady) await this.startFlow(sessionID, open.kind === "resume" && open.replay);
    const ready = this.serverReady;
    return {
      sessionID,
      ...(version !== undefined ? { agentVersion: version } : {}),
      abilities: {
        ...NO_SESSION_ABILITIES, fork: ready, mcpControl: ready, denyFeedback: ready, sideQuestion: ready, fileRewind: ready, rename: ready,
        stopTask: ready && this.flow?.live === true,
      },
      ...(decodedModes !== undefined ? { modes: bare ? decodedModes : this.modesWithBypass(decodedModes) } : {}),
      ...(configOptions !== undefined ? { configOptions } : {}),
    };
  }

  private initialize(client: AgyStdioClient): Promise<AgyStdioInitialize> {
    this.initializing ??= client.initialize();
    return this.initializing;
  }

  private async startFlow(sessionID: string, replayed: boolean): Promise<void> {
    const server = this.server;
    const stream = server?.stream;
    if (server === undefined || stream === undefined) return;
    const flow = new AgyFlow({ call: (method, body, timeoutMs) => server.call(method, body, timeoutMs), stream: (method, body, signal) => stream.call(server, method, body, signal) }, {
      child: (conversationID, parent, historical) => this.attachChild(conversationID, parent, historical),
      backgroundTask: (update) => this.events?.backgroundTask?.(update),
      update: (update) => this.events?.update(update),
      down: () => this.liveChildren.clear(),
    }, { past: replayed });
    this.flow = flow;
    if (!(await flow.start(sessionID, FLOW_ATTACH_TIMEOUT_MS))) {
      this.flow = undefined;
      this.liveChildren.clear();
      return;
    }
    await Promise.race([this.childQueue, sleep(PAST_CHILDREN_BUDGET_MS)]);
  }

  private attachChild(conversationID: string, parent: string, historical: boolean): void {
    if (this.liveChildren.has(conversationID) || conversationID === this.sessionID) return;
    this.liveChildren.set(conversationID, parent);
    this.flow?.watchChild(conversationID, historical);
    this.childQueue = this.childQueue.then(async () => {
      const client = this.client;
      if (client === undefined || !client.isRunning) return;
      this.replaying.add(conversationID);
      try {
        await client.loadSession({ sessionId: conversationID, cwd: this.init.spec.cwd, mcpServers: [] }, 60_000);
      } catch {
      } finally {
        this.replaying.delete(conversationID);
      }
      await this.fillReplayed(conversationID, (update) => this.events?.update(update), parent);
    });
  }

  private watchResult(conversationID: string | undefined, update: SessionUpdate, replaying: boolean, parent?: string): void {
    if (update.kind !== "toolCall" || conversationID === undefined) return;
    const call = update.update;
    if (call.name !== undefined && isSessionMcpTool(call.name)) this.sessionToolCalls.add(call.toolCallId);
    if (call.status !== "completed" || !this.sessionToolCalls.has(call.toolCallId) || this.resultSought.has(call.toolCallId)) return;
    if (call.text !== undefined || call.rawOutput !== undefined || call.images !== undefined) return;
    this.resultSought.add(call.toolCallId);
    if (replaying) {
      const waiting = this.replayedCalls.get(conversationID) ?? new Set<string>();
      waiting.add(call.toolCallId);
      this.replayedCalls.set(conversationID, waiting);
      return;
    }
    void this.fillLive(conversationID, call.toolCallId, parent);
  }

  private async stepResults(server: AgyServer, conversationID: string, from?: number): Promise<Map<string, { index: number; done: boolean; result?: AgyToolResult }>> {
    const steps = await this.steps(server, conversationID, from, 30_000);
    const found = new Map<string, { index: number; done: boolean; result?: AgyToolResult }>();
    steps.forEach((step, position) => {
      const id = jstr(jget(step, "metadata", "toolCall", "id"));
      if (id === undefined) return;
      const result = agyStepResult(step);
      found.set(id, { index: (from ?? 0) + position, done: jstr(jget(step, "status")) === STEP_DONE, ...(result !== undefined ? { result } : {}) });
    });
    return found;
  }

  private async fillLive(conversationID: string, toolCallID: string, parent: string | undefined): Promise<void> {
    const server = this.server;
    if (server === undefined || !this.serverReady) return;
    for (let attempt = 0; attempt < RESULT_READ_ATTEMPTS; attempt += 1) {
      if (attempt > 0) await sleep(RESULT_READ_RETRY_MS);
      if (this.client?.isRunning !== true) return;
      try {
        const from = this.flow?.stepIndex(conversationID, toolCallID) ?? this.resultFloor.get(conversationID);
        const step = (await this.stepResults(server, conversationID, from)).get(toolCallID);
        if (step === undefined) continue;
        this.resultFloor.set(conversationID, Math.max(this.resultFloor.get(conversationID) ?? 0, step.index));
        if (step.result !== undefined) {
          this.events?.update({ kind: "toolCall", created: false, update: resultUpdate(toolCallID, step.result, parent) });
          return;
        }
        if (step.done) return;
      } catch {
        return;
      }
    }
  }

  private async fillReplayed(conversationID: string, emit: (update: SessionUpdate) => void, parent?: string): Promise<void> {
    const waiting = this.replayedCalls.get(conversationID);
    this.replayedCalls.delete(conversationID);
    if (waiting === undefined || waiting.size === 0) return;
    let results: Map<string, AgyToolResult> = new Map();
    try {
      results = this.init.toolResults?.(conversationID) ?? results;
    } catch {
    }
    const server = this.server;
    if ([...waiting].some((id) => !results.has(id)) && server !== undefined && this.serverReady) {
      try {
        for (const [id, step] of await this.stepResults(server, conversationID)) {
          if (step.result !== undefined && !results.has(id)) results.set(id, step.result);
        }
      } catch {
      }
    }
    for (const id of waiting) {
      const result = results.get(id);
      if (result !== undefined) emit({ kind: "toolCall", created: false, update: resultUpdate(id, result, parent) });
    }
  }

  private async steps(server: AgyServer, cascadeID: string, from?: number, timeoutMs = 60_000): Promise<JSONValue[]> {
    const reply = await server.call("GetCascadeTrajectorySteps", { cascadeId: cascadeID, ...(from !== undefined && from > 0 ? { stepOffset: from } : {}) }, timeoutMs);
    return jarr(jget(reply, "steps")) ?? [];
  }

  private async denyStep(server: AgyServer, cascadeID: string, instruction: string, match: (step: JSONValue) => boolean, from?: number): Promise<boolean> {
    const steps = await this.steps(server, cascadeID, from);
    for (let position = steps.length - 1; position >= 0; position -= 1) {
      const step = steps[position]!;
      if (jstr(jget(step, "status")) !== STEP_WAITING || !match(step)) continue;
      if (jobj(jget(step, "requestedInteraction", "permission")) === undefined) return false;
      const info = jget(step, "metadata", "sourceTrajectoryStepInfo");
      const trajectoryId = jstr(jget(info, "trajectoryId"));
      const stepIndex = jint(jget(info, "stepIndex")) ?? (from ?? 0) + position;
      await server.call("HandleCascadeUserInteraction", {
        cascadeId: cascadeID,
        interaction: { ...(trajectoryId !== undefined ? { trajectoryId } : {}), stepIndex, permission: { allow: false, userDenyInstruction: instruction } },
      }, 30_000);
      return true;
    }
    return false;
  }

  private async deliverDenial(cascadeID: string | undefined, request: PermissionRequest, decision: PermissionDecision): Promise<void> {
    if (decision.kind !== "selected") return;
    const feedback = decision.feedback?.trim() ?? "";
    const option = request.options.find((candidate) => candidate.optionId === decision.optionId);
    if (feedback === "" || option === undefined || !option.kind.startsWith("reject")) return;
    const server = this.server;
    const target = cascadeID ?? this.sessionID;
    let delivered = false;
    if (server !== undefined && target !== undefined && this.serverReady) {
      try {
        const from = this.flow?.stepIndex(target, request.toolUseID);
        delivered = await this.denyStep(server, target, feedback, (step) => jstr(jget(step, "metadata", "toolCall", "id")) === request.toolUseID, from);
      } catch {
        delivered = false;
      }
    }
    if (!delivered) {
      this.events?.update({
        kind: "notice", severity: "warning", title: t("Couldn't pass the denial reason to the agent"),
        description: feedback.slice(0, 300),
      });
    }
  }

  async options(): Promise<AgentOptions> {
    const client = this.client;
    if (client === undefined) throw new AgentError("closed", t("The agent hasn't been started."));
    await this.initialize(client);
    const result = await client.newSession(this.request());
    const sessionID = jstr(jget(result, "sessionId"));
    if (sessionID !== undefined) await this.discardProbe(client, sessionID, (await this.server?.available()) === true);
    return { modes: this.modesWithBypass(decodeModes(jget(result, "modes"))).modes, configOptions: this.optionsWithBypass(decodeConfigOptions(jget(result, "configOptions"))) };
  }

  private async discardProbe(client: AgyStdioClient, sessionID: string, attached: boolean): Promise<void> {
    if (attached) await this.server?.call("DeleteCascadeTrajectory", { cascadeId: sessionID }, PROBE_DELETE_TIMEOUT_MS).catch(() => undefined);
    await client.closeSession(sessionID);
  }

  async prompt(input: PromptInput): Promise<TurnResult> {
    const { client, sessionID } = this.require();
    this.prompted = true;
    try {
      const result = await client.prompt(sessionID, stdioPromptBlocks(input));
      const usage = decodeTurnUsage(result.usage);
      return { stopReason: result.stopReason, ...(usage !== undefined ? { usage } : {}) };
    } catch (error) {
      throw new AgentError("rejected", stdioErrorText(error));
    }
  }

  async steer(): Promise<SteerOutcome> {
    return "idle";
  }

  cancel(): void {
    if (this.client !== undefined && this.sessionID !== undefined) this.client.cancel(this.sessionID);
  }

  async setConfig(configID: string, value: string) {
    const { client, sessionID } = this.require();
    try {
      if (this.modeConfigIDs.has(configID) || (configID === "mode" && !this.configIDs.has(configID))) return await this.setMode(client, sessionID, value);
      const result = await client.setConfigOption(sessionID, configID, value);
      const options = jget(result, "configOptions");
      return options === undefined || options === null ? undefined : this.optionsWithBypass(decodeConfigOptions(options));
    } catch (error) {
      throw new AgentError("rejected", stdioErrorText(error));
    }
  }

  async listSessions(cwd: string): Promise<ListedSession[]> {
    const client = this.client;
    if (client === undefined) return [];
    return client.listSessions(cwd);
  }

  async fork(point?: ForkPoint): Promise<SessionOpen> {
    const server = this.server;
    const sessionID = this.sessionID;
    if (server === undefined || sessionID === undefined || !this.serverReady) throw new AgentUnsupported(t("This session can't fork the conversation."));
    if (point !== undefined && !("turn" in point)) throw new AgentUnsupported(t("This agent can only fork by the position of your turns."));
    const steps = jarr(jget(await server.call("GetCascadeTrajectorySteps", { cascadeId: sessionID }, 60_000), "steps")) ?? [];
    const types = steps.map((step) => jstr(jget(step, "type")) ?? "");
    let at = types.length - 1;
    if (point !== undefined) {
      const users = types.flatMap((type, index) => (type === USER_STEP ? [index] : []));
      const user = users[point.turn];
      if (user === undefined) throw new AgentError("not-found", t("Couldn't find the point to fork from."));
      at = user - 1;
    }
    while (at >= 0 && types[at] === USER_STEP) at -= 1;
    if (at < 0) throw new AgentError("not-found", t("There's no conversation before the fork point."));
    return { kind: "resume", sessionID: await this.copyUpTo(server, sessionID, at, types.length - 1), replay: true };
  }

  private async copyUpTo(server: AgyServer, sessionID: string, at: number, last: number): Promise<string> {
    let refusal: unknown;
    try {
      const forked = await server.call("ForkConversation", {
        sourceCascadeId: sessionID, forkAtStepIndex: at, targetForkWorkspace: "FORK_TARGET_CURRENT_WORKSPACE",
      }, 60_000);
      const id = jstr(jget(forked, "newCascadeId"));
      if (id !== undefined) return id;
      refusal = new AgentError("rejected", t("The agent didn't return the fork's session id."));
    } catch (error) {
      refusal = error;
    }
    let copy: string | undefined;
    try {
      const started = await server.call("StartCascade", {
        baseTrajectoryIdentifier: { cascadeId: sessionID }, source: "CORTEX_TRAJECTORY_SOURCE_CLI",
        workspaceUris: [`file://${encodeURI(this.init.spec.cwd)}`],
      }, 60_000);
      copy = jstr(jget(started, "cascadeId"));
      if (copy === undefined) throw refusal;
      if (at < last) await server.call("RevertToCascadeStep", { cascadeId: copy, stepIndex: at, conversationOnly: true }, 120_000);
      return copy;
    } catch {
      if (copy !== undefined) await server.call("DeleteCascadeTrajectory", { cascadeId: copy }, 30_000).catch(() => undefined);
      throw refusal;
    }
  }

  async sideQuestion(question: string): Promise<string | undefined> {
    const server = this.server;
    const sessionID = this.sessionID;
    if (server === undefined || sessionID === undefined || !this.serverReady) throw new AgentUnsupported(t("This session can't take side questions."));
    const started = await server.call("StartCascade", {
      baseTrajectoryIdentifier: { cascadeId: sessionID }, trajectoryType: "CORTEX_TRAJECTORY_TYPE_SIDE_QUESTION", source: "CORTEX_TRAJECTORY_SOURCE_CLI",
    }, 60_000);
    const side = jstr(jget(started, "cascadeId"));
    if (side === undefined) throw new AgentError("rejected", t("The agent couldn't open a side conversation."));
    try {
      const base = (await this.steps(server, side)).length;
      await server.call("SendUserCascadeMessage", { cascadeId: side, items: [{ text: question }] }, 60_000);
      const deadline = Date.now() + SIDE_QUESTION_TIMEOUT_MS;
      const denied = new Set<number>();
      for (;;) {
        await sleep(SIDE_QUESTION_POLL_MS);
        const tail = await this.steps(server, side, base);
        const last = tail.at(-1);
        const type = jstr(jget(last, "type"));
        if (type === PLANNER_STEP && jstr(jget(last, "status")) === STEP_DONE && (jarr(jget(last, "plannerResponse", "toolCalls")) ?? []).length === 0) {
          const text = jstr(jget(last, "plannerResponse", "response"));
          return text === undefined || text.trim() === "" ? undefined : text;
        }
        if (type === ERROR_STEP) throw new AgentError("rejected", jstr(jget(last, "errorMessage", "error", "userErrorMessage")) ?? t("The side question ended with an error."));
        for (let position = 0; position < tail.length; position += 1) {
          const step = tail[position]!;
          if (jstr(jget(step, "status")) !== STEP_WAITING || jobj(jget(step, "requestedInteraction")) === undefined || denied.has(position)) continue;
          denied.add(position);
          const call = jstr(jget(step, "metadata", "toolCall", "id"));
          if (!(await this.denyStep(server, side, SIDE_QUESTION_DENIAL, (candidate) => jstr(jget(candidate, "metadata", "toolCall", "id")) === call, base))) {
            throw new AgentError("rejected", t("The side question stopped to wait for your answer."));
          }
        }
        if (Date.now() >= deadline) throw new AgentError("timeout", t("The side question's answer didn't arrive in time."));
      }
    } finally {
      await server.call("DeleteCascadeTrajectory", { cascadeId: side }, 30_000).catch(() => undefined);
    }
  }

  async stopTask(taskID: string): Promise<void> {
    const server = this.server;
    const sessionID = this.sessionID;
    if (server === undefined || sessionID === undefined || !this.serverReady) throw new AgentUnsupported(t("This session can't stop tasks one by one."));
    const index = this.flow?.stepIndex(sessionID, taskID.replace(/^tool:/, ""));
    if (index === undefined) throw new AgentError("not-found", t("Couldn't find that task's step."));
    await server.call("CancelCascadeSteps", { cascadeId: sessionID, stepIndices: [index] }, 30_000);
  }

  async rename(title: string): Promise<void> {
    const server = this.server;
    const sessionID = this.sessionID;
    if (server === undefined || sessionID === undefined || !this.serverReady) {
      throw new AgentUnsupported(t("This session can't save the title to the agent's history."));
    }
    await server.call("UpdateConversationAnnotations", { cascadeIds: [sessionID], annotations: { title }, mergeAnnotations: true }, 30_000);
  }

  async planUsage(): Promise<PlanUsage> {
    const server = this.server;
    const client = this.client;
    if (server === undefined || client === undefined) throw new AgentUnsupported(t("This connection can't read plan limits."));
    let probe: string | undefined;
    if (this.sessionID === undefined) {
      try {
        await this.initialize(client);
        probe = jstr(jget(await client.newSession(this.request()), "sessionId"));
      } catch (error) {
        if (isAuthRequired(error)) throw new AgentAuthRequired();
        throw new AgentError("rejected", stdioErrorText(error));
      }
    }
    let attached = false;
    try {
      attached = await server.available();
      if (!attached) throw new AgentUnsupported(t("Couldn't connect to the agy server."));
      return agyPlanUsage(await server.call("RetrieveUserQuotaSummary", {}, 30_000));
    } finally {
      if (probe !== undefined) await this.discardProbe(client, probe, attached);
    }
  }

  async rewindFiles(point: ForkPoint, options: { dryRun: boolean }): Promise<FileRewind> {
    const server = this.server;
    const sessionID = this.sessionID;
    if (server === undefined || sessionID === undefined || !this.serverReady) throw new AgentUnsupported(t("This session can't rewind files."));
    if (!("turn" in point)) throw new AgentUnsupported(t("This agent can only rewind by the position of your turns."));
    const types = (await this.steps(server, sessionID)).map((step) => jstr(jget(step, "type")) ?? "");
    const user = types.flatMap((type, index) => (type === USER_STEP ? [index] : []))[point.turn];
    if (user === undefined) return { canRewind: false, files: [], error: t("Couldn't find the point to rewind to.") };
    const preview = revertPreview(await server.call("GetRevertPreview", { cascadeId: sessionID, stepIndex: user }, 60_000));
    if (options.dryRun || preview.files.length === 0) return preview;
    let at = types.length - 1;
    while (at >= 0 && types[at] === USER_STEP) at -= 1;
    if (at < user) return { canRewind: true, files: [] };
    const copy = await this.copyUpTo(server, sessionID, at, types.length - 1);
    try {
      const reverted = await server.call("RevertToCascadeStep", { cascadeId: copy, stepIndex: user }, 120_000);
      const files = (jarr(jget(reverted, "metadata", "revertedUris")) ?? []).flatMap((uri) => {
        const path = fileUriPath(jstr(uri));
        return path === undefined ? [] : [path];
      });
      return { ...preview, files };
    } finally {
      await server.call("DeleteCascadeTrajectory", { cascadeId: copy }, 30_000).catch(() => undefined);
    }
  }

  get subagents(): { readonly tool: string; transcripts(): Promise<SessionUpdate[][]> } | undefined {
    return this.flow?.live === true ? undefined : this.turnEndSubagents;
  }

  private readonly turnEndSubagents = {
    tool: AGY_SUBAGENT_TOOL,
    transcripts: async (): Promise<SessionUpdate[][]> => {
      const client = this.client;
      const sessionID = this.sessionID;
      if (client === undefined || sessionID === undefined) return [];
      const transcripts: SessionUpdate[][] = [];
      for (const child of this.init.subagentSessions(sessionID)) {
        if (!client.isRunning) break;
        const updates: SessionUpdate[] = [];
        this.childLoads.set(child, updates);
        try {
          await client.loadSession({ sessionId: child, cwd: this.init.spec.cwd, mcpServers: [] }, 30_000);
        } catch {
        } finally {
          this.childLoads.delete(child);
        }
        await this.fillReplayed(child, (update) => updates.push(update));
        transcripts.push(updates);
      }
      return transcripts;
    },
  };

  get mcp(): AgentMcpControl | undefined {
    const server = this.server;
    if (server === undefined || !this.serverReady) return undefined;
    return {
      status: async (): Promise<McpServerState[]> => {
        const states = jarr(jget(await server.call("GetMcpServerStates"), "states")) ?? [];
        return states.flatMap((state) => {
          const decoded = mcpState(state);
          return decoded === undefined ? [] : [decoded];
        });
      },
      act: async (action: McpAction, name: string): Promise<void> => {
        if (action === "reconnect") await server.call("RefreshMcpServers", { serverName: name }, 60_000);
        else await server.call("ToggleMcpServer", { serverName: name, enabled: action === "enable" }, 60_000);
      },
    };
  }

  async close(options: SessionClose = {}): Promise<void> {
    this.flow?.stop();
    const client = this.client;
    const sessionID = this.sessionID;
    if (client === undefined || sessionID === undefined) return;
    if (options.discard === true && this.created === sessionID && !this.prompted) await this.discardBlank(sessionID);
    await client.closeSession(sessionID);
  }

  private async discardBlank(sessionID: string): Promise<void> {
    const server = this.server;
    if (server === undefined) return;
    try {
      if (!(await server.available(BLANK_ATTACH_TIMEOUT_MS))) return;
      if ((await this.steps(server, sessionID, undefined, BLANK_DELETE_TIMEOUT_MS)).length > 0) return;
      await server.call("DeleteCascadeTrajectory", { cascadeId: sessionID }, BLANK_DELETE_TIMEOUT_MS);
    } catch {
      return;
    }
    await this.init.blanks?.discarded(sessionID, this);
  }

  async forget(conversationID: string): Promise<boolean> {
    const server = this.server;
    if (conversationID === this.sessionID) return true;
    if (server === undefined || !this.isRunning || !(await server.available(0))) return false;
    await server.call("DeleteCascadeTrajectory", { cascadeId: conversationID }, BLANK_DELETE_TIMEOUT_MS).catch(() => undefined);
    return true;
  }

  closeInput(): void {
    this.client?.closeInput();
  }

  signal(signal: number): void {
    this.client?.signal(signal);
  }
}
