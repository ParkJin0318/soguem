import { constants } from "node:os";
import {
  canonicalModeID, configByCategory, optionOf,
  type AgentKind, type ElicitationRequest, type PermissionDecision, type PermissionRequest, type SessionConfigOption, type SessionMode, type SessionUpdate,
  type TurnUsage,
} from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import type { McpServerState } from "../../shared/session/session-panel.ts";
import { t } from "../../shared/i18n.ts";
import type { AgentDefinition, AgentSessionSpec } from "../agents/agent.ts";
import { versionStatus, type AgentVersionStatus } from "../agents/versions.ts";
import {
  NO_SESSION_ABILITIES,
  type AgentConnection, type AgentInspectTopic, type AgentMcpControl, type AgentTurnEvent, type FileRewind, type ForkPoint, type InspectSection,
  type ListedSession, type PromptInput, type ReloadOutcome, type SessionAbilities, type SessionClose, type SessionOpen, type SessionOpened, type SteerOutcome,
  type TaskOutput, type TurnResult,
} from "../connection/connection.ts";
import { AgentAuthRequired, AgentError, AgentUnsupported, connectionErrorText } from "../connection/errors.ts";
import { SessionClaims } from "./session-claims.ts";

const SIGTERM: number = constants.signals.SIGTERM;
const SIGKILL: number = constants.signals.SIGKILL;

const GRACE_SECONDS = 3;
const ASK_GRACE_SECONDS = 2;

const sleep = (seconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, seconds * 1000));

export type PromptOutcome = "accepted" | "dropped";
export type PromptSettle = (outcome: PromptOutcome) => void;

export interface SessionPreferences {
  mode?: string;
  model?: string;
  effort?: string;
}

export interface SessionPolicy {
  permission?(request: PermissionRequest): PermissionDecision | Promise<PermissionDecision>;
  elicitation?(request: ElicitationRequest): JSONValue | Promise<JSONValue>;
}

export interface AgentSessionInit {
  id: string;
  agent: AgentDefinition;
  spec: AgentSessionSpec;
  open?: SessionOpen;
  preferences?: SessionPreferences;
  autoAllow?: (toolName: string, input: JSONValue) => boolean;
  policy?: SessionPolicy;
  claims?: SessionClaims;
  connection?: AgentConnection;
}

export type SessionEvent =
  | { kind: "replay"; active: boolean }
  | { kind: "opened"; opened: SessionOpened }
  | { kind: "ready" }
  | { kind: "failed"; message: string; error: unknown }
  | { kind: "update"; update: SessionUpdate }
  | { kind: "backgroundTask"; update: BackgroundTaskUpdate }
  | { kind: "mcpServers"; servers: McpServerState[] }
  | { kind: "turnStarted" }
  | { kind: "turnOpened"; origin: "prompt" | "agent" }
  | { kind: "turnEnded"; stopReason: string; usage?: TurnUsage; durationMS?: number }
  | { kind: "turnFailed"; message: string }
  | { kind: "permission"; requestID: string; request: PermissionRequest }
  | { kind: "elicitation"; requestID: string; elicitation: ElicitationRequest }
  | { kind: "withdrawn"; requestID: string; interaction: "permission" | "elicitation" }
  | { kind: "answered"; requestID: string; interaction: "permission" | "elicitation"; decision?: PermissionDecision; response?: JSONValue; withdrawn: boolean }
  | { kind: "exited"; code: number; stderrTail: string };

export type SessionListener = (event: SessionEvent) => void;

interface PassNote {
  toolName: string;
  command?: string;
  at: number;
}

interface GuardNote {
  toolName: string;
  command?: string;
  reason: string;
  at: number;
}

interface Dispatch {
  input: PromptInput;
  settle?: PromptSettle;
  resolve?: (result: TurnResult) => void;
  reject?: (error: Error) => void;
}

type TurnClose = { kind: "turnEnded"; stopReason: string; usage?: TurnUsage } | { kind: "turnFailed"; message: string };

export class AgentSession {
  readonly id: string;
  readonly agent: AgentKind;
  readonly definition: AgentDefinition;
  readonly spec: AgentSessionSpec;
  readonly open: SessionOpen;
  private readonly init: AgentSessionInit;
  private readonly claims: SessionClaims;
  private connection: AgentConnection | undefined;
  private listeners = new Set<SessionListener>();
  private started = false;
  private readyValue = false;
  private exitedValue = false;
  private replayingValue = false;
  private pidValue: number | undefined;
  private stderrTailValue = "";
  private sessionIDValue: string | undefined;
  private abilitiesValue: SessionAbilities = NO_SESSION_ABILITIES;
  private versionValue: AgentVersionStatus | undefined;
  private modesValue: SessionMode[] = [];
  private modeValue: string | undefined;
  private configOptionsValue: SessionConfigOption[] = [];

  private inFlight = 0;
  private agentTurn = false;
  private turnStartedAt: number | undefined;
  private turnOpen = false;
  private waiting: Dispatch[] = [];
  private readonly decisions = new Map<string, (decision: PermissionDecision) => void>();
  private readonly forms = new Map<string, (response: JSONValue) => void>();
  private requestCounter = 0;
  private readonly withdrawn = new Set<string>();
  private guardNotes: GuardNote[] = [];
  private passNotes: PassNote[] = [];
  private readonly announcedCalls = new Map<string, { name: string; at: number }>();
  private announceWaiters: { name: string; resolve: (ok: boolean) => void }[] = [];

  private resolveExited: () => void = () => undefined;
  readonly exited: Promise<void> = new Promise((resolve) => {
    this.resolveExited = resolve;
  });
  private settleOpened: { resolve: (opened: SessionOpened) => void; reject: (error: unknown) => void } | undefined;
  private openedPromise: Promise<SessionOpened> | undefined;

  constructor(init: AgentSessionInit) {
    this.init = init;
    this.id = init.id;
    this.definition = init.agent;
    this.agent = this.definition.kind;
    this.spec = init.spec;
    this.open = init.open ?? { kind: "new" };
    this.claims = init.claims ?? SessionClaims.shared;
  }

  get pid(): number | undefined {
    return this.pidValue;
  }

  get stderrTail(): string {
    return this.stderrTailValue;
  }

  get sessionID(): string | undefined {
    return this.sessionIDValue ?? (this.open.kind === "resume" ? this.open.sessionID : undefined);
  }

  get abilities(): SessionAbilities {
    return this.abilitiesValue;
  }

  get version(): AgentVersionStatus | undefined {
    return this.versionValue;
  }

  get isReady(): boolean {
    return this.readyValue;
  }

  get isOpen(): boolean {
    return this.connection !== undefined && this.sessionIDValue !== undefined && !this.exitedValue;
  }

  get hasExited(): boolean {
    return this.exitedValue;
  }

  get isRunning(): boolean {
    return this.connection?.isRunning ?? false;
  }

  get turnActive(): boolean {
    return this.inFlight > 0 || this.agentTurn;
  }

  get openPrompts(): number {
    return this.inFlight;
  }

  get replaying(): boolean {
    return this.replayingValue;
  }

  get modes(): readonly SessionMode[] {
    return this.modesValue;
  }

  get mode(): string | undefined {
    return this.modeValue;
  }

  get configOptions(): readonly SessionConfigOption[] {
    return this.configOptionsValue;
  }

  listen(listener: SessionListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private emit(event: SessionEvent): void {
    for (const listener of [...this.listeners]) listener(event);
  }

  start(spawned?: () => void): void {
    if (this.started) return;
    const { open } = this;
    if (open.kind === "resume") {
      try {
        this.claims.claim(open.sessionID, this.id);
      } catch (error) {
        this.resolveExited();
        throw error;
      }
    }
    this.started = true;
    const connection = this.launch();
    spawned?.();
    void this.boot(connection);
  }

  private launch(): AgentConnection {
    try {
      this.definition.validate(this.spec);
      const connection = this.init.connection ?? this.definition.connect(this.spec, this.open);
      this.connection = connection;
      this.pidValue = connection.start({
        update: (update) => this.receiveUpdate(update),
        permission: (request, withdrawn) => this.receivePermission(request, withdrawn),
        elicitation: (request, withdrawn) => this.receiveElicitation(request, withdrawn),
        backgroundTask: (update) => this.emit({ kind: "backgroundTask", update }),
        mcpServers: (servers) => this.emit({ kind: "mcpServers", servers }),
        agentTurn: (event) => this.receiveAgentTurn(event),
        exited: (code, stderrTail) => this.processExited(code, stderrTail),
      });
      return connection;
    } catch (error) {
      this.claims.releaseAll(this.id);
      this.resolveExited();
      throw error;
    }
  }

  async ask<Answer>(ask: (connection: AgentConnection) => Promise<Answer>, timeout: { ms: number; message: string }): Promise<Answer> {
    if (this.started) throw new AgentError("busy", t("This session has already started."));
    this.started = true;
    const connection = this.launch();
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      return await Promise.race([
        ask(connection),
        new Promise<never>((_resolve, reject) => {
          timer = setTimeout(() => reject(new AgentError("timeout", timeout.message)), timeout.ms);
        }),
      ]);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
      connection.closeInput();
      if (!(await this.waitForExit(connection, ASK_GRACE_SECONDS))) connection.signal(SIGTERM);
    }
  }

  opened(): Promise<SessionOpened> {
    this.openedPromise ??= new Promise<SessionOpened>((resolve, reject) => {
      this.settleOpened = { resolve, reject };
    });
    this.openedPromise.catch(() => undefined);
    return this.openedPromise;
  }

  private async boot(connection: AgentConnection): Promise<void> {
    const { open } = this;
    const waiter = this.opened();
    void waiter;
    const replays = (open.kind === "resume" && open.replay) || open.kind === "fork";
    try {
      if (replays) this.setReplaying(true);
      let opened: SessionOpened;
      try {
        opened = await connection.open();
      } finally {
        if (replays) this.setReplaying(false);
      }
      this.abilitiesValue = opened.abilities;
      this.sessionIDValue = opened.sessionID;
      this.versionValue = versionStatus(this.agent, opened.agentVersion);
      if (open.kind !== "resume") this.claims.adopt(opened.sessionID, this.id);
      if (opened.modes !== undefined) {
        this.modesValue = opened.modes.modes;
        if (opened.modes.current !== undefined) this.modeValue = opened.modes.current;
      }
      if (opened.configOptions !== undefined) this.trackConfig(opened.configOptions);
      this.emit({ kind: "opened", opened });
      this.settleOpened?.resolve(opened);
      await this.applyPreferences(this.init.preferences);
      this.readyValue = true;
      this.emit({ kind: "ready" });
      for (const dispatch of this.waiting.splice(0)) this.send(dispatch);
    } catch (error) {
      const message = error instanceof AgentAuthRequired ? this.definition.loginHint : t("Couldn't start the session: {error}", { error: connectionErrorText(error) });
      this.emit({ kind: "failed", message, error });
      this.settleOpened?.reject(error);
      this.dropWaiting(error instanceof Error ? error : new Error(message));
      void this.close();
    }
  }

  private setReplaying(active: boolean): void {
    this.replayingValue = active;
    this.emit({ kind: "replay", active });
  }

  private trackConfig(options: SessionConfigOption[]): void {
    this.configOptionsValue = options;
    const mode = configByCategory(options, "mode");
    if (mode !== undefined) this.modeValue = mode.currentValue;
  }

  private async applyPreferences(preferences: SessionPreferences | undefined): Promise<void> {
    if (preferences === undefined) return;
    const mode = preferences.mode === undefined ? undefined : canonicalModeID(preferences.mode);
    const wanted: [string, string | undefined][] = [["model", preferences.model], ["thought_level", preferences.effort], ["mode", mode]];
    for (const [category, value] of wanted) {
      if (value === undefined) continue;
      const option = configByCategory(this.configOptionsValue, category);
      if (option !== undefined) {
        if (option.currentValue === value || !option.options.some((choice) => choice.value === value)) continue;
        await this.setConfig(option.id, value).catch(() => undefined);
      } else if (category === "mode" && this.modesValue.some((candidate) => candidate.id === value) && this.modeValue !== value) {
        await this.setConfig("mode", value).catch(() => undefined);
      }
    }
  }

  private receiveUpdate(update: SessionUpdate): void {
    if (update.kind === "toolCall" && update.update.name !== undefined) this.announce(update.update.toolCallId, update.update.name);
    if (update.kind === "configOptions") this.trackConfig(update.options);
    else if (update.kind === "mode") this.modeValue = update.modeID;
    else if (update.kind === "conversationReset") {
      this.sessionIDValue = update.sessionID;
      this.claims.adopt(update.sessionID, this.id);
    }
    this.emit({ kind: "update", update });
  }

  private receiveAgentTurn(event: AgentTurnEvent): void {
    if (this.exitedValue) return;
    if (event.kind === "began") {
      if (this.agentTurn || this.inFlight > 0) return;
      this.agentTurn = true;
      this.turnStartedAt = Date.now();
      this.turnOpen = true;
      this.emit({ kind: "turnStarted" });
      this.emit({ kind: "turnOpened", origin: "agent" });
      return;
    }
    this.agentTurn = false;
    if (this.inFlight > 0) return;
    const { result } = event;
    this.closeTurn(event.failure !== undefined
      ? { kind: "turnFailed", message: event.failure }
      : { kind: "turnEnded", stopReason: result.stopReason, ...(result.usage !== undefined ? { usage: result.usage } : {}) });
  }

  private announce(toolCallID: string, name: string): void {
    if (!name.startsWith("mcp__") || this.replayingValue || this.announcedCalls.has(toolCallID)) return;
    this.announcedCalls.set(toolCallID, { name, at: Date.now() });
    const index = this.announceWaiters.findIndex((waiter) => waiter.name === name);
    if (index === -1) return;
    const [waiter] = this.announceWaiters.splice(index, 1);
    this.consumeAnnounced(name);
    waiter!.resolve(true);
  }

  private consumeAnnounced(name: string): boolean {
    const now = Date.now();
    for (const [id, entry] of this.announcedCalls) {
      if (now - entry.at > 120_000) {
        this.announcedCalls.delete(id);
        continue;
      }
      if (entry.name !== name) continue;
      this.announcedCalls.delete(id);
      return true;
    }
    return false;
  }

  announced(name: string, timeoutMs = 3_000): Promise<boolean> {
    if (this.consumeAnnounced(name)) return Promise.resolve(true);
    return new Promise((resolve) => {
      const waiter = { name, resolve };
      this.announceWaiters.push(waiter);
      setTimeout(() => {
        const index = this.announceWaiters.indexOf(waiter);
        if (index === -1) return;
        this.announceWaiters.splice(index, 1);
        resolve(false);
      }, timeoutMs);
    });
  }

  private nextRequestID(prefix: string): string {
    this.requestCounter += 1;
    return `${prefix}-${this.requestCounter}`;
  }

  private whenWithdrawn(withdrawn: AbortSignal | undefined, settle: () => void): void {
    if (withdrawn === undefined) return;
    if (withdrawn.aborted) settle();
    else withdrawn.addEventListener("abort", settle, { once: true });
  }

  private receivePermission(decoded: PermissionRequest, withdrawn?: AbortSignal): Promise<PermissionDecision> {
    if (this.exitedValue) return Promise.resolve({ kind: "cancelled" });
    this.announce(decoded.toolUseID, decoded.toolName);
    if (this.init.autoAllow?.(decoded.toolName, decoded.input) === true || this.spec.allowedTools?.includes(decoded.toolName) === true) {
      const option = optionOf(decoded.options, "allow");
      if (option !== undefined) return Promise.resolve({ kind: "selected", optionId: option.optionId });
    }
    const request = this.withGuardReason(decoded);
    if (request.autoApprove === true && request.guardReason === undefined && (this.spec.gateCommand === undefined || this.takePass(request))) {
      const option = optionOf(request.options, "allow");
      if (option !== undefined) return Promise.resolve({ kind: "selected", optionId: option.optionId });
    }
    const decide = this.init.policy?.permission;
    if (decide !== undefined) return Promise.resolve(decide(request));
    const requestID = this.nextRequestID("perm");
    return new Promise((resolve) => {
      this.decisions.set(requestID, resolve);
      this.emit({ kind: "permission", requestID, request });
      this.whenWithdrawn(withdrawn, () => this.withdraw(requestID, "permission"));
    });
  }

  private receiveElicitation(elicitation: ElicitationRequest, withdrawn?: AbortSignal): Promise<JSONValue> {
    if (this.exitedValue) return Promise.resolve({ action: "cancel" });
    const answer = this.init.policy?.elicitation;
    if (answer !== undefined) return Promise.resolve(answer(elicitation));
    const requestID = this.nextRequestID("ask");
    return new Promise((resolve) => {
      this.forms.set(requestID, resolve);
      this.emit({ kind: "elicitation", requestID, elicitation });
      this.whenWithdrawn(withdrawn, () => this.withdraw(requestID, "elicitation"));
    });
  }

  private withdraw(requestID: string, interaction: "permission" | "elicitation"): void {
    if (!this.decisions.has(requestID) && !this.forms.has(requestID)) return;
    this.withdrawn.add(requestID);
    this.emit({ kind: "withdrawn", requestID, interaction });
    if (interaction === "permission") this.respond(requestID, { kind: "cancelled" });
    else this.answer(requestID, { action: "cancel" });
  }

  private withGuardReason(request: PermissionRequest): PermissionRequest {
    if (request.guardReason !== undefined) return request;
    const now = Date.now();
    this.guardNotes = this.guardNotes.filter((note) => now - note.at < 60_000);
    const command = this.definition.gate.command(request.input);
    const toolName = this.definition.gate.toolName(request.toolName);
    const index = this.guardNotes.findIndex((note) => note.toolName === toolName && (note.command === undefined || note.command === command));
    if (index === -1) return request;
    const [note] = this.guardNotes.splice(index, 1);
    return { ...request, guardReason: note!.reason };
  }

  noteGuard(toolName: string, command: string | undefined, reason: string): void {
    this.guardNotes.push({ toolName, reason, at: Date.now(), ...(command !== undefined ? { command } : {}) });
  }

  notePassed(toolName: string, command: string | undefined): void {
    const now = Date.now();
    this.passNotes = this.passNotes.filter((note) => now - note.at < 60_000);
    this.passNotes.push({ toolName, at: now, ...(command !== undefined ? { command } : {}) });
  }

  private takePass(request: PermissionRequest): boolean {
    const now = Date.now();
    const command = this.definition.gate.command(request.input);
    const toolName = this.definition.gate.toolName(request.toolName);
    const index = this.passNotes.findIndex((note) => now - note.at < 60_000 && note.toolName === toolName && note.command === command);
    if (index === -1) return false;
    this.passNotes.splice(index, 1);
    return true;
  }

  private processExited(code: number, stderrTail: string): void {
    if (this.exitedValue) return;
    this.resolveExited();
    this.stderrTailValue = stderrTail;
    this.claims.releaseAll(this.id);
    this.dropWaiting(new AgentError("closed", t("The session has ended.")));
    for (const decide of this.decisions.values()) decide({ kind: "cancelled" });
    this.decisions.clear();
    for (const answer of this.forms.values()) answer({ action: "cancel" });
    this.forms.clear();
    this.exitedValue = true;
    this.settleOpened?.reject(new AgentError("closed", stderrTail.trim() === "" ? t("The session has ended.") : stderrTail.trim().split("\n").at(-1)!));
    this.emit({ kind: "exited", code, stderrTail });
  }

  private dropWaiting(error: Error): void {
    for (const dispatch of this.waiting.splice(0)) {
      dispatch.settle?.("dropped");
      dispatch.reject?.(error);
    }
  }

  dispatch(input: PromptInput, settle?: PromptSettle): void {
    this.enqueue({ input, ...(settle !== undefined ? { settle } : {}) });
  }

  prompt(input: PromptInput): Promise<TurnResult> {
    return new Promise<TurnResult>((resolve, reject) => this.enqueue({ input, resolve, reject }));
  }

  private enqueue(dispatch: Dispatch): void {
    if (this.inFlight === 0) this.turnStartedAt = Date.now();
    if (!this.readyValue) {
      if (this.exitedValue) {
        dispatch.settle?.("dropped");
        dispatch.reject?.(new AgentError("closed", t("The session has ended.")));
        return;
      }
      this.waiting.push(dispatch);
      return;
    }
    this.send(dispatch);
  }

  private send(dispatch: Dispatch): void {
    const connection = this.connection;
    if (connection === undefined || this.sessionIDValue === undefined || this.exitedValue) {
      dispatch.settle?.("dropped");
      dispatch.reject?.(new AgentError("closed", t("The session isn't running.")));
      return;
    }
    this.inFlight += 1;
    if (!this.turnOpen) {
      this.turnOpen = true;
      this.emit({ kind: "turnOpened", origin: "prompt" });
    }
    void connection.prompt(dispatch.input).then((result) => {
      dispatch.settle?.("accepted");
      dispatch.resolve?.(result);
      this.promptSettled({ kind: "turnEnded", stopReason: result.stopReason, ...(result.usage !== undefined ? { usage: result.usage } : {}) });
    }, (error: unknown) => {
      dispatch.settle?.("dropped");
      dispatch.reject?.(error instanceof Error ? error : new Error(connectionErrorText(error)));
      if (this.exitedValue) {
        this.inFlight = Math.max(0, this.inFlight - 1);
        return;
      }
      this.promptSettled({ kind: "turnFailed", message: connectionErrorText(error) });
    });
  }

  private promptSettled(event: TurnClose): void {
    this.inFlight = Math.max(0, this.inFlight - 1);
    if (this.inFlight > 0) return;
    this.agentTurn = false;
    this.closeTurn(event);
  }

  private closeTurn(event: TurnClose): void {
    const duration = this.turnStartedAt === undefined ? undefined : Date.now() - this.turnStartedAt;
    this.turnStartedAt = undefined;
    this.turnOpen = false;
    this.emit(event.kind === "turnEnded" && duration !== undefined ? { ...event, durationMS: duration } : event);
  }

  async steer(input: PromptInput): Promise<SteerOutcome> {
    const connection = this.connection;
    if (connection === undefined || !this.abilitiesValue.steering || this.exitedValue) return "idle";
    if (this.inFlight === 0) this.turnStartedAt = Date.now();
    try {
      return await connection.steer(input);
    } catch {
      return "idle";
    }
  }

  cancel(): void {
    if (this.connection === undefined || this.sessionIDValue === undefined) return;
    this.connection.cancel();
  }

  private withdrawPending(): void {
    for (const decide of this.decisions.values()) decide({ kind: "cancelled" });
    this.decisions.clear();
    for (const answer of this.forms.values()) answer({ action: "cancel" });
    this.forms.clear();
  }

  respond(requestID: string, decision: PermissionDecision): boolean {
    const decide = this.decisions.get(requestID);
    if (decide === undefined) return false;
    this.decisions.delete(requestID);
    decide(decision);
    this.emit({ kind: "answered", requestID, interaction: "permission", decision, withdrawn: this.withdrawn.delete(requestID) });
    return true;
  }

  answer(requestID: string, response: JSONValue): boolean {
    const settle = this.forms.get(requestID);
    if (settle === undefined) return false;
    this.forms.delete(requestID);
    settle(response);
    this.emit({ kind: "answered", requestID, interaction: "elicitation", response, withdrawn: this.withdrawn.delete(requestID) });
    return true;
  }

  async setConfig(configID: string, value: string): Promise<void> {
    const connection = this.connection;
    if (connection === undefined || this.sessionIDValue === undefined) return;
    const options = await connection.setConfig(configID, value);
    const next = options ?? this.configOptionsValue.map((option) => (option.id === configID ? { ...option, currentValue: value } : option));
    this.receiveUpdate({ kind: "configOptions", options: next });
  }

  async listSessions(cwd: string): Promise<ListedSession[]> {
    const connection = this.connection;
    if (connection === undefined || this.exitedValue) return [];
    try {
      return await connection.listSessions(cwd);
    } catch {
      return [];
    }
  }

  private live(): AgentConnection {
    const connection = this.connection;
    if (connection === undefined || this.sessionIDValue === undefined || this.exitedValue) throw new AgentError("closed", t("The session isn't running."));
    return connection;
  }

  async fork(point?: ForkPoint): Promise<SessionOpen> {
    const connection = this.live();
    if (!this.abilitiesValue.fork) throw new AgentUnsupported(t("This agent can't fork the conversation."));
    return connection.fork(point);
  }

  async sideQuestion(question: string): Promise<string | undefined> {
    const ask = this.connection?.sideQuestion;
    if (ask === undefined || !this.abilitiesValue.sideQuestion || this.exitedValue) throw new AgentUnsupported(t("This session can't take side questions."));
    return ask.call(this.connection, question);
  }

  async stopTask(taskID: string): Promise<void> {
    const stop = this.connection?.stopTask;
    if (stop === undefined || !this.abilitiesValue.stopTask || this.exitedValue) throw new AgentUnsupported(t("This session can't stop tasks one by one."));
    await stop.call(this.connection, taskID);
  }

  async taskOutput(taskID: string): Promise<TaskOutput | undefined> {
    const read = this.connection?.taskOutput;
    if (read === undefined || !this.abilitiesValue.taskOutput || this.exitedValue) return undefined;
    return read.call(this.connection, taskID);
  }

  async rewindFiles(point: ForkPoint, options: { dryRun: boolean }): Promise<FileRewind> {
    const rewind = this.connection?.rewindFiles;
    if (rewind === undefined || !this.abilitiesValue.fileRewind || this.exitedValue) {
      throw new AgentUnsupported(t("This session can't rewind files to the agent's checkpoints."));
    }
    return rewind.call(this.connection, point, options);
  }

  async reload(): Promise<ReloadOutcome> {
    const reload = this.connection?.reload;
    if (reload === undefined || !this.abilitiesValue.reload || this.exitedValue) {
      throw new AgentUnsupported(t("This session can't reload mid-session. Changes load in new sessions."));
    }
    return reload.call(this.connection);
  }

  async inspect(topic: AgentInspectTopic): Promise<InspectSection[]> {
    const inspect = this.connection?.inspect;
    if (inspect === undefined || !this.abilitiesValue.inspect || this.exitedValue) return [];
    try {
      return await inspect.call(this.connection, topic);
    } catch {
      return [];
    }
  }

  async sendToBackground(toolUseID?: string): Promise<void> {
    const send = this.connection?.sendToBackground;
    if (send === undefined || !this.abilitiesValue.background || this.exitedValue) {
      throw new AgentUnsupported(t("This session can't send running work to the background."));
    }
    await send.call(this.connection, toolUseID);
  }

  async rename(title: string): Promise<void> {
    const rename = this.connection?.rename;
    if (rename === undefined || !this.abilitiesValue.rename || this.exitedValue) {
      throw new AgentUnsupported(t("This session can't save the title to the agent's history."));
    }
    await rename.call(this.connection, title);
  }

  get mcp(): AgentMcpControl | undefined {
    return this.abilitiesValue.mcpControl && !this.exitedValue ? this.connection?.mcp : undefined;
  }

  get subagents(): AgentConnection["subagents"] {
    return this.exitedValue ? undefined : this.connection?.subagents;
  }

  async close(options: SessionClose = {}): Promise<void> {
    const connection = this.connection;
    if (connection === undefined || !connection.isRunning) return;
    if (this.turnActive) {
      this.withdrawPending();
      this.cancel();
      await sleep(0.3);
    }
    await this.shutdown(options);
  }

  async closeConversation(options: SessionClose = {}): Promise<void> {
    const connection = this.connection;
    if (connection === undefined || !connection.isRunning) return;
    await connection.close(options).catch(() => undefined);
  }

  async shutdown(options: SessionClose = {}): Promise<void> {
    const connection = this.connection;
    if (connection === undefined || !connection.isRunning) return;
    await connection.close(options).catch(() => undefined);
    connection.closeInput();
    try {
      if (await this.waitForExit(connection, GRACE_SECONDS)) return;
      connection.signal(SIGTERM);
      if (await this.waitForExit(connection, GRACE_SECONDS)) return;
      connection.signal(SIGKILL);
      await this.waitForExit(connection, 1);
    } finally {
      if (!connection.isRunning) this.claims.releaseAll(this.id);
    }
  }

  async dismiss(): Promise<void> {
    const connection = this.connection;
    if (connection === undefined) return;
    if (this.sessionIDValue !== undefined) await connection.close().catch(() => undefined);
    connection.closeInput();
    connection.signal(SIGTERM);
  }

  terminateNow(): void {
    this.connection?.closeInput();
    this.connection?.signal(SIGTERM);
  }

  private async waitForExit(connection: AgentConnection, seconds: number): Promise<boolean> {
    const deadline = Date.now() + seconds * 1000;
    while (connection.isRunning && Date.now() < deadline) await sleep(0.1);
    return !connection.isRunning;
  }
}
