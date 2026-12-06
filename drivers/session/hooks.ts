import type {
  CompactionStatus, ElicitationRequest, NoticeSeverity, PermissionDecision, PermissionRequest, SessionConfigOption, SubagentLaunch, ToolCallUpdate,
  ToolKind, TurnUsage,
} from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import type { SessionOpened } from "../connection/connection.ts";
import type { AgentSession, SessionEvent } from "./agent-session.ts";

export interface ObservedTool {
  toolCallId: string;
  name?: string;
  kind?: ToolKind;
  input?: JSONValue;
  result?: string;
  failed: boolean;
  parentToolUseID?: string;
}

export interface SessionHooks {
  sessionStarted?(opened: SessionOpened): void;
  sessionEnded?(exit: { code: number; stderrTail: string }): void;
  turnStarted?(turn: { origin: "prompt" | "agent" }): void;
  turnEnded?(turn: { stopReason?: string; usage?: TurnUsage; durationMS?: number; failure?: string }): void;
  toolEnded?(tool: ObservedTool): void;
  subagentStarted?(subagent: { toolCallId: string; launch: SubagentLaunch }): void;
  subagentEnded?(subagent: { toolCallId: string; launch: SubagentLaunch; failed: boolean }): void;
  compaction?(compaction: { id: string; status: CompactionStatus; summary?: string }): void;
  asked?(request: { requestID: string } & ({ kind: "permission"; permission: PermissionRequest } | { kind: "elicitation"; elicitation: ElicitationRequest })): void;
  answered?(answer: { requestID: string; kind: "permission" | "elicitation"; decision?: PermissionDecision; response?: JSONValue; withdrawn: boolean }): void;
  backgroundTask?(update: BackgroundTaskUpdate): void;
  configChanged?(options: readonly SessionConfigOption[]): void;
  notice?(notice: { severity: NoticeSeverity; title: string; description?: string }): void;
}

const FINISHED: ReadonlySet<string> = new Set(["completed", "failed"]);

export function observeSession(session: AgentSession, hooks: SessionHooks): () => void {
  const tools = new Map<string, ToolCallUpdate>();
  const ended = new Set<string>();
  const call = <Arguments extends unknown[]>(hook: ((...args: Arguments) => void) | undefined, ...args: Arguments): void => {
    if (hook === undefined) return;
    try {
      hook(...args);
    } catch {
    }
  };
  const tool = (update: ToolCallUpdate, replaying: boolean): void => {
    const known = tools.get(update.toolCallId);
    const merged: ToolCallUpdate = { ...known, ...update, ...(known?.subagent !== undefined || update.subagent !== undefined ? { subagent: { ...known?.subagent, ...update.subagent } } : {}) };
    tools.set(update.toolCallId, merged);
    if (replaying) return;
    if (known === undefined && merged.subagent !== undefined) call(hooks.subagentStarted, { toolCallId: merged.toolCallId, launch: merged.subagent });
    else if (known?.subagent === undefined && merged.subagent !== undefined) call(hooks.subagentStarted, { toolCallId: merged.toolCallId, launch: merged.subagent });
    if (merged.status === undefined || !FINISHED.has(merged.status) || ended.has(merged.toolCallId)) return;
    ended.add(merged.toolCallId);
    const failed = merged.status === "failed";
    call(hooks.toolEnded, {
      toolCallId: merged.toolCallId, failed,
      ...(merged.name !== undefined ? { name: merged.name } : {}),
      ...(merged.kind !== undefined ? { kind: merged.kind } : {}),
      ...(merged.rawInput !== undefined ? { input: merged.rawInput } : {}),
      ...(merged.text !== undefined ? { result: merged.text } : {}),
      ...(merged.parentToolUseID !== undefined ? { parentToolUseID: merged.parentToolUseID } : {}),
    });
    if (merged.subagent !== undefined) call(hooks.subagentEnded, { toolCallId: merged.toolCallId, launch: merged.subagent, failed });
  };
  return session.listen((event: SessionEvent) => {
    switch (event.kind) {
      case "opened":
        call(hooks.sessionStarted, event.opened);
        return;
      case "exited":
        call(hooks.sessionEnded, { code: event.code, stderrTail: event.stderrTail });
        return;
      case "turnOpened":
        call(hooks.turnStarted, { origin: event.origin });
        return;
      case "turnEnded":
        call(hooks.turnEnded, {
          stopReason: event.stopReason,
          ...(event.usage !== undefined ? { usage: event.usage } : {}), ...(event.durationMS !== undefined ? { durationMS: event.durationMS } : {}),
        });
        return;
      case "turnFailed":
        call(hooks.turnEnded, { failure: event.message });
        return;
      case "permission":
        call(hooks.asked, { requestID: event.requestID, kind: "permission", permission: event.request });
        return;
      case "elicitation":
        call(hooks.asked, { requestID: event.requestID, kind: "elicitation", elicitation: event.elicitation });
        return;
      case "answered":
        call(hooks.answered, {
          requestID: event.requestID, kind: event.interaction, withdrawn: event.withdrawn,
          ...(event.decision !== undefined ? { decision: event.decision } : {}), ...(event.response !== undefined ? { response: event.response } : {}),
        });
        return;
      case "backgroundTask":
        call(hooks.backgroundTask, event.update);
        return;
      case "update": {
        const { update } = event;
        if (update.kind === "toolCall") tool(update.update, session.replaying);
        else if (session.replaying) return;
        else if (update.kind === "compaction") call(hooks.compaction, { id: update.id, status: update.status, ...(update.summary !== undefined ? { summary: update.summary } : {}) });
        else if (update.kind === "configOptions") call(hooks.configChanged, update.options);
        else if (update.kind === "notice") call(hooks.notice, { severity: update.severity, title: update.title, ...(update.description !== undefined ? { description: update.description } : {}) });
        return;
      }
      default:
        return;
    }
  });
}
