import type { AgentRunResult } from "../../../drivers/index.ts";
import type { SessionHead } from "../../../shared/protocol/sessions.ts";
import { agentLabel, canonicalModeID, SESSION_MODE, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import type { ConversationItem } from "../../../shared/session/conversation-model.ts";
import type { LiveSessionPhase } from "../../../shared/session/conversation-presentation.ts";
import {
  CONSULT_SYSTEM_PROMPT, CONSULT_TIMEOUT, delegateStartedText, workerResultBody, workerResultDisplay, workerResultPrompt, workerTaskDisplay, workerTaskPrompt,
  type ConsultQuestion, type DelegatedTask, type WorkerOutcome,
} from "../../../shared/session/delegate.ts";
import { errorMessage } from "../../../shared/strings.ts";
import type { AppHost } from "../../core/host/host.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { LiveSession } from "../../core/session/live-session.ts";

export interface OpenWorkerInput {
  parent: LiveSession;
  title: string;
  agent: AgentKind;
  model?: string;
  permissionMode: string;
  worktree: boolean;
}

export interface SessionWorkersInit {
  engine: SessionEngine;
  clients: AppHost["clients"];
  open(input: OpenWorkerInput): Promise<LiveSession>;
  limit(): number;
  publish(): void;
}

interface WorkerEntry {
  workerID: string;
  worker: LiveSession;
  parentID: string;
  parentSessionID?: string;
  awaiting: boolean;
  muted?: boolean;
}

const MODEL_HINT_LIMIT = 8;

export interface WorkerReply {
  ok: boolean;
  text: string;
}

export function workerTurnResult(items: readonly ConversationItem[]): { outcome: WorkerOutcome; text: string } {
  const replies: string[] = [];
  const errors: string[] = [];
  let interrupted = false;
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index]!;
    if (item.parentToolUseID !== undefined) continue;
    if (item.content.kind === "user") break;
    if (item.content.kind === "assistant") {
      const text = item.content.text.trim();
      if (text !== "") replies.unshift(text);
    } else if (item.content.kind === "notice") {
      if (item.content.notice.kind === "interrupted") interrupted = true;
      else if (item.content.notice.kind === "error") errors.unshift(item.content.notice.text);
    }
  }
  const outcome: WorkerOutcome = errors.length > 0 ? "failed" : interrupted ? "stopped" : "finished";
  return { outcome, text: [...replies, ...errors.map((error) => `[Error] ${error}`)].join("\n\n") };
}

export class SessionWorkers {
  private readonly entries = new Map<string, WorkerEntry>();
  private readonly opening = new Map<string, number>();

  constructor(private readonly init: SessionWorkersInit) {
    init.engine.onPhaseChange((session, head, previous) => this.phaseChanged(session, head, previous));
  }

  outstanding(session: LiveSession): number {
    let count = this.opening.get(session.id) ?? 0;
    for (const entry of this.entries.values()) {
      if (entry.awaiting && this.owns(session, entry) && entry.worker.isRunning) count += 1;
    }
    return count;
  }

  relation(sessionID: string, viewerID: string | undefined): string {
    const entry = this.entries.get(sessionID);
    if (entry === undefined) return "";
    const viewer = viewerID === undefined ? undefined : this.init.engine.session(viewerID);
    if (viewer !== undefined && this.owns(viewer, entry)) return entry.awaiting ? "your worker (result pending)" : "your worker";
    return `worker of ${entry.parentID}`;
  }

  private owns(session: LiveSession, entry: WorkerEntry): boolean {
    if (entry.parentID === session.id) return true;
    return entry.parentSessionID !== undefined && session.sessionID === entry.parentSessionID && this.init.engine.session(entry.parentID)?.isRunning !== true;
  }

  private parentOf(entry: WorkerEntry): LiveSession | undefined {
    const { engine } = this.init;
    const direct = engine.session(entry.parentID);
    if (direct?.isRunning === true) return direct;
    if (entry.parentSessionID === undefined) return undefined;
    const reopened = engine.allSessions().find((session) => session.isRunning && session.id !== entry.workerID && session.sessionID === entry.parentSessionID);
    if (reopened === undefined) return undefined;
    entry.parentID = reopened.id;
    entry.worker.workerOf = reopened.id;
    return reopened;
  }

  async delegate(parentID: string | undefined, task: DelegatedTask): Promise<WorkerReply> {
    const { engine, clients } = this.init;
    const parent = parentID === undefined ? undefined : engine.session(parentID);
    if (parent === undefined || !parent.isRunning) return { ok: false, text: "This session is not open in the app, so it cannot start a worker." };
    if (parent.workerOf !== undefined) return { ok: false, text: "A worker session cannot delegate further. Do the task yourself and report back." };
    if (!parent.acceptsPeers) {
      return { ok: false, text: "This folder's settings refuse messages between sessions (crossSessionInbound: refuse), so a worker cannot be started here." };
    }
    const limit = this.init.limit();
    if (this.outstanding(parent) >= limit) {
      return { ok: false, text: `You already have ${limit} workers running (the limit). Wait for a result or stop one with stop_worker before starting another.` };
    }
    const agent = this.agentFor(task, parent.agent);
    const from = { id: parent.id, title: parent.title() };
    this.opening.set(parent.id, (this.opening.get(parent.id) ?? 0) + 1);
    let worker: LiveSession;
    try {
      worker = await this.init.open({
        parent, title: task.title, agent, permissionMode: inheritedMode(parent),
        worktree: task.isolation === "worktree",
        ...(task.model !== undefined ? { model: task.model } : {}),
      });
    } catch (error) {
      return { ok: false, text: `Could not start the ${agentLabel(agent)} worker: ${errorMessage(error)}` };
    } finally {
      const left = (this.opening.get(parent.id) ?? 1) - 1;
      if (left > 0) this.opening.set(parent.id, left);
      else this.opening.delete(parent.id);
    }
    if (worker.startError !== undefined) return { ok: false, text: `Could not start the ${agentLabel(agent)} worker: ${worker.startError}` };
    const parentSessionID = parent.sessionID;
    this.entries.set(worker.id, {
      workerID: worker.id, worker, parentID: parent.id, awaiting: true,
      ...(parentSessionID !== undefined ? { parentSessionID } : {}),
    });
    this.init.publish();
    const attended = clients.attended > 0;
    clients.whenAttended(() => { worker.wakeAutomatically(workerTaskPrompt(from, task.prompt), workerTaskDisplay(from.title, task.prompt)); });
    const started = delegateStartedText({ id: worker.id, agent, directory: worker.launchTarget.directory });
    return { ok: true, text: attended ? started : `${started} Queued: the soguem app is closed; the worker starts its task when the app is opened again.` };
  }

  private agentFor(pick: { agent?: AgentKind; model?: string }, own: AgentKind): AgentKind {
    if (pick.agent !== undefined) return pick.agent;
    return pick.model === undefined ? own : this.init.engine.resolveModel(pick.model, own).agent;
  }

  modelHint(): string {
    const { engine } = this.init;
    const lines = engine.agents.all().flatMap((definition) => {
      const models = engine.models.models(definition.kind).map((choice) => choice.value);
      return models.length === 0 ? [] : [`${definition.kind}: ${models.slice(0, MODEL_HINT_LIMIT).join(", ")}`];
    });
    return lines.length === 0 ? "" : `Known models — ${lines.join("; ")}.`;
  }

  stop(parentID: string | undefined, workerID: string): WorkerReply {
    const { engine } = this.init;
    const parent = parentID === undefined ? undefined : engine.session(parentID);
    const entry = this.entries.get(workerID);
    if (parent === undefined || entry === undefined || !this.owns(parent, entry)) {
      return { ok: false, text: `No worker of yours with id ${workerID}. Call list_sessions — your workers are marked "your worker".` };
    }
    entry.awaiting = false;
    const { worker } = entry;
    const working = worker.isRunning && worker.controller.snapshot.status.isTurnActive;
    if (working) {
      entry.muted = true;
      worker.interrupt();
    }
    this.init.publish();
    return { ok: true, text: working ? "Stopped. The worker session stays open for the user." : "The worker was not running a turn. You no longer wait for its result." };
  }

  messaged(fromID: string | undefined, toID: string): void {
    const entry = this.entries.get(toID);
    const from = fromID === undefined ? undefined : this.init.engine.session(fromID);
    if (entry === undefined || from === undefined || !this.owns(from, entry)) return;
    entry.muted = false;
    if (entry.awaiting) return;
    entry.awaiting = true;
    this.init.publish();
  }

  relink(worker: LiveSession, parentSessionID: string): void {
    const parent = this.init.engine.allSessions().find((session) => session.id !== worker.id && session.sessionID === parentSessionID);
    this.entries.set(worker.id, {
      workerID: worker.id, worker, parentID: parent?.id ?? worker.workerOf ?? "", parentSessionID, awaiting: false,
    });
    if (parent !== undefined) worker.workerOf = parent.id;
  }

  succeed(from: LiveSession, to: LiveSession): void {
    for (const entry of this.entries.values()) {
      if (!this.owns(from, entry)) continue;
      entry.parentID = to.id;
      const sessionID = to.sessionID;
      if (sessionID !== undefined) entry.parentSessionID = sessionID;
      else delete entry.parentSessionID;
      entry.worker.workerOf = to.id;
    }
    const own = this.entries.get(from.id);
    if (own === undefined) return;
    this.entries.delete(from.id);
    this.entries.set(to.id, { ...own, workerID: to.id, worker: to });
  }

  parentSessionOf(workerID: string): string | undefined {
    const entry = this.entries.get(workerID);
    if (entry === undefined) return undefined;
    return this.init.engine.session(entry.parentID)?.sessionID ?? entry.parentSessionID;
  }

  private phaseChanged(session: LiveSession, head: SessionHead, previous: LiveSessionPhase["kind"]): void {
    const entry = this.entries.get(session.id);
    if (entry === undefined) return;
    if (head.phase.kind === "exited") {
      if (!entry.awaiting) return;
      const { text } = workerTurnResult(session.model.items);
      this.deliver(entry, session, "ended", [text, session.startError ?? ""].filter((part) => part.trim() !== "").join("\n\n"));
      return;
    }
    if (head.phase.kind !== "ready" || previous === "ready" || head.queued.length > 0) return;
    if (entry.muted === true) {
      entry.muted = false;
      return;
    }
    if (!this.turnIsOurs(session)) return;
    const { outcome, text } = workerTurnResult(session.model.items);
    this.deliver(entry, session, outcome, text);
  }

  private turnIsOurs(session: LiveSession): boolean {
    const last = session.model.items.findLast((item) => item.parentToolUseID === undefined && item.content.kind === "user");
    return last !== undefined && session.controller.isAppTurn(last.id);
  }

  private deliver(entry: WorkerEntry, worker: LiveSession, outcome: WorkerOutcome, text: string, republish = true): void {
    entry.awaiting = false;
    const parent = this.parentOf(entry);
    if (republish) this.init.publish();
    if (parent === undefined) return;
    const body = workerResultBody(text, worker.id, outcome);
    const from = { id: worker.id, title: worker.title() };
    const prompt = workerResultPrompt({ ...from, agent: worker.agent }, outcome, body);
    const display = workerResultDisplay(from.title, outcome, body);
    const send = (): void => {
      this.parentOf(entry)?.receiveWorkerResult(from, prompt, display);
    };
    if (this.init.clients.attended === 0) this.init.clients.whenAttended(send);
    else send();
  }

  async consult(selfID: string | undefined, question: ConsultQuestion, timeoutSeconds: number | undefined): Promise<WorkerReply> {
    const { engine } = this.init;
    const self = selfID === undefined ? undefined : engine.session(selfID);
    if (self === undefined) return { ok: false, text: "This session is not open in the app, so it cannot consult another agent." };
    const agent = this.agentFor(question, self.agent);
    const timeout = Math.min(CONSULT_TIMEOUT.max, Math.max(CONSULT_TIMEOUT.min, Math.round(timeoutSeconds ?? CONSULT_TIMEOUT.default)));
    let result: AgentRunResult;
    try {
      result = await engine.consult({
        agent, prompt: question.prompt, systemPrompt: CONSULT_SYSTEM_PROMPT, timeoutSeconds: timeout,
        ...(question.model !== undefined ? { model: question.model } : {}),
      });
    } catch (error) {
      return { ok: false, text: `${agentLabel(agent)} did not answer: ${errorMessage(error)}` };
    }
    const answer = result.text.trim();
    if (result.failure !== undefined) return { ok: false, text: `${agentLabel(agent)} did not answer: ${result.failure}${answer === "" ? "" : `\n\n${answer}`}` };
    if (answer === "") return { ok: false, text: `${agentLabel(agent)} ended without a text answer.` };
    return { ok: true, text: `Answer from ${agentLabel(agent)}:\n\n${answer}` };
  }

  retain(ids: ReadonlySet<string>): void {
    for (const [id, entry] of [...this.entries]) {
      if (ids.has(id)) continue;
      this.entries.delete(id);
      if (!entry.awaiting) continue;
      const { text } = workerTurnResult(entry.worker.controller.snapshot.items);
      this.deliver(entry, entry.worker, "ended", ["(The worker session was closed before it finished.)", text].filter((part) => part !== "").join("\n\n"), false);
    }
  }
}

function inheritedMode(parent: LiveSession): string {
  const mode = parent.model.status.permissionMode;
  if (mode === undefined) return SESSION_MODE.default;
  const canonical = canonicalModeID(mode);
  return canonical === SESSION_MODE.plan ? SESSION_MODE.default : canonical;
}
