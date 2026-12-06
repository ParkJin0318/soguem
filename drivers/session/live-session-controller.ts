import { newID } from "../../shared/time.ts";
import {
  configByCategory,
  type AgentKind, type ImageAttachment, type PeerOrigin, type PermissionDecision, type PromptOrigin, type SessionMode, type SessionUpdate,
} from "../../shared/session/agent-protocol.ts";
import { splitAttachments, composeAttachments } from "../../shared/session/attachments.ts";
import { stopBackgroundDisplay, stopBackgroundPrompt } from "../../shared/session/background-task.ts";
import type { CommandCard } from "../../shared/session/command-card.ts";
import {
  cloneModel, hasExited, hasOwnUserTurn, mergedQueued, newConversationModel, newQueuedMessage,
  type ConversationItem, type ConversationModel, type LiveSessionStatus, type Notice, type QueuedMessage, type StoredImage, type ToolCall,
} from "../../shared/session/conversation-model.ts";
import { ConversationReducer, type ConversationEvent } from "../../shared/session/conversation-reducer.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import { denialFeedbackPrompt, type PendingInteraction } from "../../shared/session/pending-interaction.ts";
import type { McpAction, McpServerState } from "../../shared/session/session-panel.ts";
import { sideQuestionPrompt } from "../../shared/session/side-question.ts";
import { trimWhitespacesAndNewlines } from "../../shared/strings.ts";
import { t } from "../../shared/i18n.ts";
import type { AgentDefinition, AgentSessionSpec } from "../agents/agent.ts";
import { versionSection } from "../agents/versions.ts";
import type {
  AgentConnection, AgentInspectTopic, AgentMcpControl, FileRewind, ForkPoint, InspectSection, McpSignIn, PromptInput, ReloadOutcome, SessionAbilities, SessionClose,
  SessionOpen, TaskOutput,
} from "../connection/connection.ts";
import { AgentError, AgentUnsupported, agentErrorCode, connectionErrorText } from "../connection/errors.ts";
import type { AgentRunner } from "../run/agent-runner.ts";
import { AgentSession, type PromptSettle, type SessionEvent, type SessionPreferences } from "./agent-session.ts";
import {
  branchCarry, branchPlan, featureFidelity, humanTurnPoint, isAppTrackedTask, outputFileTail, outputTail,
  type Branch, type BranchPlan, type Fidelity, type SessionFeature,
} from "./features.ts";
import { LiveSessionStartError, SessionClaims } from "./session-claims.ts";
import type { SessionServerSwitch } from "./wiring.ts";

export type { PromptOutcome, PromptSettle, SessionPreferences } from "./agent-session.ts";

const sleep = (seconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, seconds * 1000));

interface Observer {
  dirty: boolean;
  finished: boolean;
  waiter?: (result: IteratorResult<ConversationModel>) => void;
}

export interface AgentSessionStart {
  agent: AgentDefinition;
  spec: AgentSessionSpec;
  open?: SessionOpen;
  preferences?: SessionPreferences;
  autoAllow?: (toolName: string, input: JSONValue) => boolean;
  connection?: AgentConnection;
}

export interface LiveSessionControllerInit {
  id: string;
  start: AgentSessionStart;
  claims?: SessionClaims;
  onUserTurn?: (itemID: string) => void;
  runner?: AgentRunner;
  beforeSend?: () => void;
  cli?: (argv: string[]) => Promise<{ exitCode: number; stdout: string; stderr: string }>;
  sessionServers?: SessionServerSwitch;
}

export interface CarriedConversation {
  items: readonly ConversationItem[];
  images?: ReadonlyMap<string, StoredImage>;
  appTurns?: readonly string[];
}

const SIDE_QUESTION_TIMEOUT_SECONDS = 120;

export type McpReach = "live" | "next-session" | "none";

export interface McpSignInWatch {
  pollMs: number;
  watchMs: number;
}
const MCP_SIGN_IN_WATCH: McpSignInWatch = { pollMs: 2_000, watchMs: 10 * 60_000 };

interface Outgoing {
  text: string;
  images: ImageAttachment[];
  display?: string;
  origin?: "auto-continuation" | PeerOrigin;
  settles: PromptSettle[];
  shown?: boolean;
}

export class LiveSessionController {
  readonly id: string;
  readonly agent: AgentKind;
  readonly definition: AgentDefinition;
  readonly session: AgentSession;
  private readonly open: SessionOpen;
  private model: ConversationModel;
  private observers = new Set<Observer>();
  private started = false;
  private readonly onUserTurn: ((itemID: string) => void) | undefined;
  private ended = false;
  private refreshingSubagents = false;

  private onPendingChange: ((pending: PendingInteraction[]) => void) | undefined;
  private onTurnEnd: ((status: LiveSessionStatus) => void) | undefined;

  private queuedSettles = new Map<string, PromptSettle[]>();
  private peerQueue: { text: string; origin: PeerOrigin | "auto-continuation"; display: string }[] = [];
  private readonly appTurns = new Set<string>();
  readonly exited: Promise<void>;
  private readonly spec: AgentSessionSpec;
  private readonly runner: AgentRunner | undefined;
  private readonly beforeSend: (() => void) | undefined;
  private readonly cli: LiveSessionControllerInit["cli"];
  private readonly sessionServers: SessionServerSwitch | undefined;

  constructor(init: LiveSessionControllerInit) {
    this.id = init.id;
    this.spec = init.start.spec;
    this.runner = init.runner;
    this.beforeSend = init.beforeSend;
    this.cli = init.cli;
    this.sessionServers = init.sessionServers;
    this.open = init.start.open ?? { kind: "new" };
    this.definition = init.start.agent;
    this.agent = this.definition.kind;
    this.onUserTurn = init.onUserTurn;
    this.session = new AgentSession({
      id: init.id, agent: init.start.agent, spec: init.start.spec, open: this.open,
      ...(init.start.preferences !== undefined ? { preferences: init.start.preferences } : {}),
      ...(init.start.autoAllow !== undefined ? { autoAllow: init.start.autoAllow } : {}),
      ...(init.start.connection !== undefined ? { connection: init.start.connection } : {}),
      ...(init.claims !== undefined ? { claims: init.claims } : {}),
    });
    this.exited = this.session.exited;
    this.session.listen((event) => this.receive(event));
    this.model = newConversationModel();
    this.model.status.agent = this.agent;
    this.model.status.cwd = init.start.spec.cwd;
    if (this.open.kind === "resume") this.model.status.sessionID = this.open.sessionID;
  }

  get pid(): number | undefined {
    return this.session.pid;
  }

  get stderrTail(): string {
    return this.session.stderrTail;
  }

  get sessionID(): string | undefined {
    return this.session.sessionID;
  }

  get abilities(): SessionAbilities {
    return this.session.abilities;
  }

  setObservers(
    onPendingChange: ((pending: PendingInteraction[]) => void) | undefined,
    onTurnEnd: ((status: LiveSessionStatus) => void) | undefined,
  ): void {
    this.onPendingChange = onPendingChange;
    this.onTurnEnd = onTurnEnd;
  }

  get snapshot(): ConversationModel {
    return cloneModel(this.model);
  }

  snapshots(): AsyncIterableIterator<ConversationModel> {
    const observer: Observer = { dirty: true, finished: hasExited(this.model.status) };
    this.observers.add(observer);
    const done = (): IteratorResult<ConversationModel> => ({ done: true, value: undefined });
    const iterator: AsyncIterableIterator<ConversationModel> = {
      [Symbol.asyncIterator]: () => iterator,
      next: () => {
        if (observer.dirty) {
          observer.dirty = false;
          return Promise.resolve({ done: false, value: cloneModel(this.model) });
        }
        if (observer.finished) return Promise.resolve(done());
        return new Promise((resolve) => {
          observer.waiter = resolve;
        });
      },
      return: () => {
        observer.finished = true;
        this.observers.delete(observer);
        observer.waiter?.(done());
        observer.waiter = undefined;
        return Promise.resolve(done());
      },
    };
    return iterator;
  }

  private notifyObservers(): void {
    for (const observer of this.observers) {
      const waiter = observer.waiter;
      if (waiter !== undefined) {
        observer.waiter = undefined;
        waiter({ done: false, value: cloneModel(this.model) });
      } else {
        observer.dirty = true;
      }
    }
  }

  private finishObservers(): void {
    for (const observer of this.observers) {
      observer.finished = true;
      const waiter = observer.waiter;
      if (waiter !== undefined) {
        observer.waiter = undefined;
        waiter({ done: true, value: undefined });
      }
    }
    this.observers.clear();
  }

  private apply(event: ConversationEvent): void {
    if (this.ended && event.kind !== "processExited") return;
    const pendingBefore = this.model.pending.map((pending) => pending.requestID).join("\n");
    ConversationReducer.apply(event, this.model);
    if (this.model.pending.map((pending) => pending.requestID).join("\n") !== pendingBefore) this.onPendingChange?.([...this.model.pending]);
    this.notifyObservers();
  }

  start(initialPrompt?: string, automatic?: { display: string }, settle?: PromptSettle): void {
    if (this.started) return;
    try {
      this.session.start(() => {
        this.started = true;
        this.model.status.isStarting = true;
        if (initialPrompt !== undefined && initialPrompt.trim() !== "") {
          if (automatic === undefined) this.send(initialPrompt, [], undefined, settle);
          else this.deliver(initialPrompt, [], automatic.display, "auto-continuation", settle === undefined ? [] : [settle]);
        } else {
          settle?.("dropped");
        }
      });
    } catch (error) {
      if (!(error instanceof LiveSessionStartError)) settle?.("dropped");
      throw error;
    }
  }

  replayRecorded(updates: readonly SessionUpdate[]): void {
    this.apply({ kind: "replay", active: true });
    for (const update of updates) this.applyUpdate(update);
    this.apply({ kind: "replay", active: false });
  }

  carry(conversation: CarriedConversation): void {
    if (this.started || conversation.items.length === 0) return;
    for (const id of conversation.appTurns ?? []) this.appTurns.add(id);
    this.apply({ kind: "carried", items: conversation.items, ...(conversation.images !== undefined ? { images: conversation.images } : {}) });
  }

  get conversation(): CarriedConversation {
    return { items: [...this.model.items], images: this.model.images, appTurns: [...this.appTurns] };
  }

  carryRecorded(updates: readonly SessionUpdate[]): void {
    const shown = this.spec.thinkingDisplay === "omitted" ? updates.filter((update) => update.kind !== "thought") : [...updates];
    const recorded = ConversationReducer.replay(shown);
    this.carry({ items: recorded.items, images: recorded.images });
  }

  private applyUpdate(update: SessionUpdate): void {
    if (update.kind === "thought" && this.spec.thinkingDisplay === "omitted") return;
    this.apply({ kind: "update", update });
  }

  private receive(event: SessionEvent): void {
    switch (event.kind) {
      case "replay":
        this.apply({ kind: "replay", active: event.active });
        return;
      case "opened": {
        const { opened } = event;
        this.apply({
          kind: "sessionReady",
          ready: {
            sessionID: opened.sessionID, agent: this.agent,
            ...(opened.modes !== undefined ? { modes: opened.modes } : {}),
            ...(opened.configOptions !== undefined ? { configOptions: opened.configOptions } : {}),
          },
        });
        return;
      }
      case "ready":
        if (this.open.kind !== "new") void this.refreshSubagents();
        return;
      case "failed":
        this.addNotice({ kind: "error", text: event.message });
        return;
      case "update":
        this.applyUpdate(event.update);
        return;
      case "backgroundTask":
        this.apply({ kind: "backgroundTask", update: event.update });
        return;
      case "mcpServers":
        this.apply({ kind: "mcpServers", servers: event.servers });
        return;
      case "turnStarted":
        if (this.ended || hasExited(this.model.status)) return;
        this.apply({ kind: "turnStarted" });
        return;
      case "turnEnded":
      case "turnFailed":
        this.closeTurn(event);
        return;
      case "permission":
        this.apply({ kind: "permission", requestID: event.requestID, request: event.request });
        return;
      case "elicitation":
        this.apply({ kind: "elicitation", requestID: event.requestID, elicitation: event.elicitation });
        return;
      case "withdrawn":
        if (event.interaction === "permission") this.respond(event.requestID, { kind: "cancelled" });
        else this.answer(event.requestID, { action: "cancel" });
        return;
      case "exited":
        this.processExited(event.code);
        return;
    }
  }

  announced(name: string, timeoutMs = 3_000): Promise<boolean> {
    return this.session.announced(name, timeoutMs);
  }

  noteGuard(toolName: string, command: string | undefined, reason: string): void {
    this.session.noteGuard(toolName, command, reason);
  }

  notePassed(toolName: string, command: string | undefined): void {
    this.session.notePassed(toolName, command);
  }

  private processExited(code: number): void {
    if (this.ended) return;
    for (const settles of this.queuedSettles.values()) for (const settle of settles) settle("dropped");
    this.queuedSettles.clear();
    this.apply({ kind: "processExited", code });
    this.ended = true;
    this.finishObservers();
  }

  send(text: string, images: ImageAttachment[] = [], display?: string, settle?: PromptSettle): void {
    const trimmed = trimWhitespacesAndNewlines(text);
    if ((trimmed === "" && images.length === 0) || hasExited(this.model.status)) {
      settle?.("dropped");
      return;
    }
    if (this.model.status.isTurnActive) {
      const message = newQueuedMessage({ text: trimmed, images });
      if (settle !== undefined) this.queuedSettles.set(message.id, [settle]);
      this.apply({ kind: "queue", message });
      return;
    }
    this.deliver(trimmed, images, display, undefined, settle === undefined ? [] : [settle]);
  }

  sendNow(text: string, images: ImageAttachment[] = [], display?: string): void {
    const trimmed = trimWhitespacesAndNewlines(text);
    if ((trimmed === "" && images.length === 0) || hasExited(this.model.status)) return;
    this.deliver(trimmed, images, display, undefined, [], true);
  }

  sendFrom(text: string, origin: PeerOrigin | "auto-continuation", display: string): boolean {
    const trimmed = trimWhitespacesAndNewlines(text);
    if (trimmed === "" || hasExited(this.model.status)) return false;
    if (this.model.status.isTurnActive) {
      this.peerQueue.push({ text: trimmed, origin, display });
      return true;
    }
    this.deliver(trimmed, [], display, origin);
    return true;
  }

  isAppTurn(itemID: string): boolean {
    return this.appTurns.has(itemID);
  }

  private deliver(
    text: string, images: ImageAttachment[], display?: string, origin?: "auto-continuation" | PeerOrigin, settles: PromptSettle[] = [],
    now = false,
  ): void {
    const outgoing: Outgoing = { text, images, settles, ...(display !== undefined ? { display } : {}), ...(origin !== undefined ? { origin } : {}) };
    if (!this.session.isReady) {
      this.show(outgoing);
      this.session.dispatch(inputOf(outgoing), settleAll(outgoing));
      return;
    }
    if (now && this.session.abilities.steering && this.session.openPrompts > 0) {
      void this.steer(outgoing);
      return;
    }
    this.dispatch(outgoing);
  }

  private async steer(outgoing: Outgoing): Promise<void> {
    if (!this.session.isOpen || hasExited(this.model.status)) {
      for (const settle of outgoing.settles) settle("dropped");
      return;
    }
    this.show(outgoing);
    if (await this.session.steer(inputOf(outgoing)) === "injected") {
      for (const settle of outgoing.settles) settle("accepted");
      return;
    }
    this.dispatch({ ...outgoing, shown: true });
  }

  private show(outgoing: Outgoing): void {
    const id = `local-${newID()}`;
    if (outgoing.origin !== undefined) this.appTurns.add(id);
    try {
      this.onUserTurn?.(id);
    } catch {
    }
    this.apply({ kind: "localUser", id, text: outgoing.display ?? outgoing.text, imageCount: outgoing.images.length, images: outgoing.images });
  }

  private dispatch(outgoing: Outgoing): void {
    if (!this.session.isOpen || hasExited(this.model.status)) {
      for (const settle of outgoing.settles) settle("dropped");
      return;
    }
    if (outgoing.shown !== true) this.show(outgoing);
    this.session.dispatch(inputOf(outgoing), settleAll(outgoing));
  }

  private closeTurn(event: Extract<SessionEvent, { kind: "turnEnded" | "turnFailed" }>): void {
    this.apply(event);
    this.onTurnEnd?.({ ...this.model.status });
    this.flushQueue();
    void this.refreshSubagents();
  }

  async subagentItems(toolUseID: string): Promise<ConversationItem[]> {
    const existing = this.model.items.filter((item) => item.parentToolUseID === toolUseID);
    if (existing.length > 0) return existing;
    await this.refreshSubagents();
    return this.model.items.filter((item) => item.parentToolUseID === toolUseID);
  }

  async refreshSubagents(): Promise<void> {
    const subagents = this.session.subagents;
    if (subagents === undefined || !this.session.isOpen || this.refreshingSubagents || hasExited(this.model.status)) return;
    const calls = this.model.items.flatMap((item) =>
      (item.content.kind === "tool" && item.parentToolUseID === undefined && item.carried !== true && item.content.call.name === subagents.tool
        ? [item.id] : []));
    if (calls.length === 0) return;
    this.refreshingSubagents = true;
    try {
      const transcripts = await subagents.transcripts();
      if (hasExited(this.model.status)) return;
      for (let index = 0; index < Math.min(calls.length, transcripts.length); index += 1) {
        const updates = transcripts[index]!;
        if (updates.length > 0) this.apply({ kind: "subagentReplay", parentToolUseID: calls[index]!, updates });
      }
    } catch {
    } finally {
      this.refreshingSubagents = false;
    }
  }

  sendQueuedNow(id: string): void {
    const taken = this.unqueue(id);
    if (taken === undefined) return;
    this.deliver(taken.message.text, taken.message.images, undefined, undefined, taken.settles, true);
  }

  takeQueued(id: string): QueuedMessage | undefined {
    const taken = this.unqueue(id);
    if (taken === undefined) return undefined;
    for (const settle of taken.settles) settle("dropped");
    return taken.message;
  }

  private unqueue(id: string): { message: QueuedMessage; settles: PromptSettle[] } | undefined {
    const message = this.model.queued.find((queued) => queued.id === id);
    if (message === undefined) return undefined;
    const settles = this.queuedSettles.get(id) ?? [];
    this.queuedSettles.delete(id);
    this.apply({ kind: "unqueue", id });
    return { message, settles };
  }

  private flushQueue(): void {
    const peer = this.peerQueue.shift();
    if (peer !== undefined && !this.model.status.isTurnActive && !hasExited(this.model.status)) {
      this.deliver(peer.text, [], peer.display, peer.origin);
      return;
    }
    if (this.model.queued.length === 0 || this.model.status.isTurnActive || hasExited(this.model.status)) return;
    const taken = [...this.model.queued].map((message) => this.unqueue(message.id)!);
    const merged = mergedQueued(taken.map((each) => each.message));
    this.deliver(merged.text, merged.images, undefined, undefined, taken.flatMap((each) => each.settles));
  }

  respond(requestID: string, decision: PermissionDecision): void {
    const pending = this.model.pending.find((candidate) => candidate.requestID === requestID);
    if (pending === undefined || pending.kind !== "permission") return;
    const feedback = decision.kind === "selected" ? decision.feedback?.trim() ?? "" : "";
    const carried = feedback !== "" && this.session.abilities.denyFeedback;
    const { feedback: _dropped, ...bare } = decision.kind === "selected" ? decision : { ...decision, feedback: undefined };
    this.session.respond(requestID, carried ? decision : bare as PermissionDecision);
    this.apply({ kind: "resolved", requestID });
    if (feedback !== "" && !carried) {
      this.beforeSend?.();
      this.sendNow(denialFeedbackPrompt(feedback), [], feedback);
    }
  }

  answer(requestID: string, response: JSONValue): void {
    const pending = this.model.pending.find((candidate) => candidate.requestID === requestID);
    if (pending === undefined || pending.kind !== "elicitation") return;
    this.session.answer(requestID, response);
    this.apply({ kind: "resolved", requestID });
  }

  interrupt(): void {
    if (!this.model.status.isTurnActive || !this.session.isOpen) return;
    for (const pending of [...this.model.pending]) {
      this.session.respond(pending.requestID, { kind: "cancelled" });
      this.session.answer(pending.requestID, { action: "cancel" });
      this.apply({ kind: "resolved", requestID: pending.requestID });
    }
    this.session.cancel();
  }

  private change(
    category: "model" | "thought_level", value: string,
    notices: { unsupported: () => string; failed: (error: string) => string },
  ): void {
    const option = configByCategory(this.model.status.configOptions, category);
    if (option === undefined) {
      this.addNotice({ kind: "info", text: notices.unsupported() });
      return;
    }
    void this.session.setConfig(option.id, value).catch((error: unknown) => {
      this.addNotice({ kind: "error", text: notices.failed(connectionErrorText(error)) });
    });
  }

  setModel(value: string): void {
    this.change("model", value, {
      unsupported: () => t("This agent can't change the model."),
      failed: (error) => t("Couldn't change the model · {error}", { error }),
    });
  }

  setEffort(value: string): void {
    this.change("thought_level", value, {
      unsupported: () => t("This agent can't change the effort."),
      failed: (error) => t("Couldn't change the effort · {error}", { error }),
    });
  }

  setOption(configID: string, value: string): void {
    const option = this.model.status.configOptions.find((candidate) => candidate.id === configID);
    if (option === undefined || !option.options.some((choice) => choice.value === value)) {
      this.addNotice({ kind: "info", text: t("This agent doesn't have that setting.") });
      return;
    }
    void this.session.setConfig(configID, value).catch((error: unknown) => {
      this.addNotice({
        kind: "error",
        text: t("Couldn't change the {name} setting · {error}", { name: option.name, error: connectionErrorText(error) }),
      });
    });
  }

  setPermissionMode(modeID: string): void {
    const option = configByCategory(this.model.status.configOptions, "mode");
    void this.session.setConfig(option?.id ?? "mode", modeID).catch((error: unknown) => {
      this.addNotice({ kind: "error", text: t("Couldn't change the mode · {error}", { error: connectionErrorText(error) }) });
    });
  }

  get modes(): readonly SessionMode[] {
    return this.model.status.modes;
  }

  async listSessions(cwd: string): Promise<{ sessionID: string; title?: string; updatedAt?: string; cwd?: string }[]> {
    if (hasExited(this.model.status)) return [];
    return this.session.listSessions(cwd);
  }

  fidelity(feature: SessionFeature): Fidelity {
    return featureFidelity(feature, {
      running: this.session.isRunning && !hasExited(this.model.status), abilities: this.session.abilities,
      runner: this.runner !== undefined, cli: this.cli !== undefined,
    });
  }

  fork(point?: ForkPoint): Promise<SessionOpen> {
    return this.session.fork(point);
  }

  branchPlan(beforeItemID?: string): BranchPlan {
    return branchPlan(this.model, this.fidelity("branch") === "native", beforeItemID);
  }

  async branch(beforeItemID?: string): Promise<Branch> {
    const plan = this.branchPlan(beforeItemID);
    if (plan.kind === "empty") return plan;
    const carried = branchCarry(this.model, plan, beforeItemID);
    if (plan.kind === "handoff") return { ...plan, carried };
    return { kind: "native", open: await this.session.fork(plan.point), carried };
  }

  async sideQuestion(question: string): Promise<string> {
    if (this.fidelity("sideQuestion") === "native") return (await this.session.sideQuestion(question)) ?? "";
    const runner = this.runner;
    if (runner === undefined) throw new AgentUnsupported(t("This session can't take side questions."));
    const result = await runner.run({
      runID: `aside-${newID()}`, executable: this.spec.executable, cwd: this.spec.cwd, timeout: SIDE_QUESTION_TIMEOUT_SECONDS,
      plan: {
        agent: this.agent, prompt: sideQuestionPrompt(this.model.items, question),
        model: this.model.status.model ?? "", builtinTools: [], pluginDirs: [], addDirs: [],
      },
    });
    if (result.failure !== undefined) throw new AgentError("rejected", result.failure);
    return result.text;
  }

  stopTask(taskID: string): Promise<void> {
    return this.session.stopTask(taskID);
  }

  stopBackground(taskID: string): void {
    const task = this.model.background.find((candidate) => candidate.id === taskID);
    if (task === undefined || task.state !== "running") return;
    const ask = (): void => {
      this.beforeSend?.();
      const display = stopBackgroundDisplay(task.title);
      if (this.model.status.isTurnActive) this.sendNow(stopBackgroundPrompt(task), [], display);
      else this.send(stopBackgroundPrompt(task), [], display);
    };
    if (this.fidelity("stopTask") !== "native") {
      ask();
      return;
    }
    void this.session.stopTask(task.id).catch((error: unknown) => {
      if (agentErrorCode(error) === "not-found" || agentErrorCode(error) === "unsupported") ask();
      else {
        this.addNotice({
          kind: "error",
          text: t("Couldn't stop the background task · {error}", { error: connectionErrorText(error) }),
        });
      }
    });
  }

  taskOutput(taskID: string): Promise<TaskOutput | undefined> {
    return this.session.taskOutput(taskID);
  }

  async backgroundOutput(taskID: string): Promise<TaskOutput> {
    const task = this.model.background.find((candidate) => candidate.id === taskID);
    if (task === undefined) return { text: "", truncated: false };
    if (!isAppTrackedTask(task.id)) {
      const asked = await this.session.taskOutput(task.id).catch(() => undefined);
      if (asked !== undefined && asked.text !== "") return outputTail(asked.text, asked.truncated);
    }
    const file = task.outputFile === undefined ? undefined : outputFileTail(task.outputFile);
    if (file !== undefined) return file;
    const item = task.toolUseID === undefined ? undefined : this.model.items.find((candidate) => candidate.id === task.toolUseID);
    return outputTail(item?.content.kind === "tool" ? item.content.call.result ?? "" : "");
  }

  rewindFiles(point: ForkPoint, options: { dryRun: boolean }): Promise<FileRewind> {
    return this.session.rewindFiles(point, options);
  }

  async agentRewind(itemID: string, options: { dryRun: boolean }): Promise<FileRewind | undefined> {
    if (this.fidelity("fileRewind") !== "native") return undefined;
    const point = humanTurnPoint(this.model, itemID);
    if (point === undefined) return undefined;
    return this.session.rewindFiles(point, options);
  }

  async reload(): Promise<ReloadOutcome | undefined> {
    if (this.fidelity("reload") !== "native") return undefined;
    return this.session.reload();
  }

  sendToBackground(toolUseID?: string): Promise<void> {
    return this.session.sendToBackground(toolUseID);
  }

  async rename(title: string): Promise<boolean> {
    if (this.fidelity("rename") !== "native") return false;
    try {
      await this.session.rename(title);
      return true;
    } catch {
      return false;
    }
  }

  async inspect(topic: AgentInspectTopic): Promise<InspectSection[]> {
    const sections = await this.session.inspect(topic);
    const version = this.session.version;
    return topic === "status" && version !== undefined ? [...sections, versionSection(version)] : sections;
  }

  get mcp(): AgentMcpControl | undefined {
    return this.session.mcp;
  }

  async mcpServers(): Promise<McpServerState[] | undefined> {
    const listed = await this.listMcpServers();
    const switched = this.sessionServers;
    if (listed === undefined || switched === undefined) return listed;
    const servers = listed.map((server) => (switched.names.includes(server.name) && !switched.enabled(server.name) ? { ...server, status: "disabled" } : server));
    if (!this.session.isRunning) return servers;
    const missing = switched.names.filter((name) => !servers.some((server) => server.name === name));
    return [
      ...servers,
      ...missing.map((name): McpServerState => ({ name, status: !switched.enabled(name) ? "disabled" : switched.reached(name) ? "connected" : "pending" })),
    ];
  }

  private async listMcpServers(): Promise<McpServerState[] | undefined> {
    const control = this.session.mcp;
    if (control !== undefined) {
      try {
        return await control.status();
      } catch {
      }
    }
    const live = this.model.status.mcpServers;
    if (live !== undefined) return live;
    const list = this.definition.mcp.list;
    if (list === undefined) return undefined;
    try {
      return await list({ executable: this.spec.executable, env: this.spec.env, cwd: this.spec.cwd });
    } catch {
      return [];
    }
  }

  private switchSessionServer(action: McpAction, server: string): boolean {
    if (action === "reconnect" || this.sessionServers === undefined || !this.session.isRunning) return false;
    return this.sessionServers.set(server, action === "enable");
  }

  mcpReach(action: McpAction, server: string): McpReach {
    if (this.session.mcp !== undefined) return "live";
    if (action !== "reconnect" && this.session.isRunning && this.sessionServers?.names.includes(server) === true) return "live";
    return this.cli !== undefined && this.definition.mcp.action(action, server) !== undefined ? "next-session" : "none";
  }

  async mcpAct(action: McpAction, server: string, options: { liveOnly?: boolean } = {}): Promise<McpReach> {
    const control = this.session.mcp;
    if (control !== undefined) {
      try {
        await control.act(action, server);
      } catch (error) {
        if (!this.switchSessionServer(action, server)) throw error;
        return "live";
      }
      if (action === "enable") this.sessionServers?.set(server, true);
      return "live";
    }
    if (this.switchSessionServer(action, server)) return "live";
    if (options.liveOnly === true) return "none";
    const way = this.definition.mcp.action(action, server);
    if (way === undefined || this.cli === undefined) throw new AgentUnsupported(t("This agent can't do that."));
    const result = await this.cli(way.argv);
    if (result.exitCode !== 0) throw new AgentError("rejected", (result.stderr || result.stdout).trim().split("\n").at(-1) ?? t("The command failed."));
    return "next-session";
  }

  get mcpCanSignIn(): boolean {
    return this.session.mcp?.signIn !== undefined;
  }

  async mcpSignIn(server: string, watch: McpSignInWatch = MCP_SIGN_IN_WATCH): Promise<McpSignIn> {
    const control = this.session.mcp;
    if (control?.signIn === undefined) throw new AgentUnsupported(t("You can't sign in to that server from this session."));
    const opened = await control.signIn(server);
    if (opened.reconnects) void this.watchMcpSignIn(server, watch);
    return opened;
  }

  private readonly mcpSignIns = new Map<string, number>();

  private async watchMcpSignIn(server: string, watch: McpSignInWatch): Promise<void> {
    const turn = (this.mcpSignIns.get(server) ?? 0) + 1;
    this.mcpSignIns.set(server, turn);
    const deadline = Date.now() + watch.watchMs;
    try {
      while (Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, watch.pollMs));
        const control = this.session.mcp;
        if (control === undefined || this.ended || this.mcpSignIns.get(server) !== turn) return;
        let servers: McpServerState[];
        try {
          servers = await control.status();
        } catch {
          continue;
        }
        const status = servers.find((candidate) => candidate.name === server)?.status;
        if (status === "needs-auth" || status === "pending") continue;
        this.apply({ kind: "mcpServers", servers });
        if (status === "connected") {
          this.addNotice({ kind: "info", text: t("MCP server {server} · Signed in and attached to this session.", { server }) });
        } else if (status === "failed") {
          this.addNotice({ kind: "error", text: t("MCP server {server} · Signed in but couldn't attach · /mcp", { server }) });
        }
        return;
      }
    } finally {
      if (this.mcpSignIns.get(server) === turn) this.mcpSignIns.delete(server);
    }
  }

  addNotice(notice: Notice): void {
    this.apply({ kind: "localNotice", notice });
  }

  addLocalTool(call: ToolCall): void {
    this.apply({ kind: "localTool", call });
  }

  showCard(id: string, card: CommandCard): void {
    this.apply({ kind: "localCard", id, card });
  }

  addPending(pending: PendingInteraction): void {
    this.apply({ kind: "pending", pending });
  }

  resolvePending(requestID: string): void {
    this.apply({ kind: "resolved", requestID });
  }

  private get blank(): boolean {
    return !this.session.turnActive && !hasOwnUserTurn(this.model.items);
  }

  async close(options: SessionClose = {}): Promise<void> {
    if (!this.session.isRunning) return;
    const discard = options.discard === true && this.blank;
    if (this.model.status.isTurnActive) {
      this.interrupt();
      await sleep(0.3);
    }
    await this.session.shutdown({ discard });
  }

  terminateNow(): void {
    this.session.terminateNow();
  }

  async closeBlank(): Promise<void> {
    if (this.session.isRunning && this.blank) await this.session.closeConversation({ discard: true });
  }
}

export function promptInput(text: string, images: readonly ImageAttachment[], origin?: PromptOrigin): PromptInput {
  const split = splitAttachments(text);
  return {
    text: composeAttachments(split.text.replace(/^\s*\n/, ""), [], split.snippets), images, files: split.files,
    ...(origin !== undefined ? { origin } : {}),
  };
}

function originOf(outgoing: Outgoing): PromptOrigin {
  if (outgoing.origin === "auto-continuation") return { kind: "auto-continuation" };
  return outgoing.origin ?? { kind: "human" };
}

function inputOf(outgoing: Outgoing): PromptInput {
  return promptInput(outgoing.text, outgoing.images, originOf(outgoing));
}

function settleAll(outgoing: Outgoing): PromptSettle {
  return (outcome) => {
    for (const settle of outgoing.settles) settle(outcome);
  };
}
