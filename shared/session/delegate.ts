import { AGENT_KINDS, agentLabel, isAgentKind, type AgentKind } from "./agent-protocol.ts";
import { jget, jstr, type JSONValue } from "./json-value.ts";
import { READ_SESSION_TOOL, SEND_MESSAGE_TOOL, SESSION_MCP_SERVER } from "./spawn-task.ts";
import { t } from "../i18n.ts";

export const DELEGATE_TOOL = "delegate";
export const STOP_WORKER_TOOL = "stop_worker";
export const CONSULT_TOOL = "consult";
export const DELEGATE_FULL_NAME = `mcp__${SESSION_MCP_SERVER}__${DELEGATE_TOOL}`;
export const STOP_WORKER_FULL_NAME = `mcp__${SESSION_MCP_SERVER}__${STOP_WORKER_TOOL}`;
export const CONSULT_FULL_NAME = `mcp__${SESSION_MCP_SERVER}__${CONSULT_TOOL}`;

export const WORKER_ISOLATIONS = ["shared", "worktree"] as const;
export type WorkerIsolation = (typeof WORKER_ISOLATIONS)[number];

export const WORKER_LIMIT = { min: 1, max: 8, default: 3 } as const;

export const WORKER_RESULT_LIMIT = 8_000;

export const CONSULT_TIMEOUT = { min: 30, max: 170, default: 120 } as const;

const AGENTS_LINE = `Agents: ${AGENT_KINDS.map((kind) => `"${kind}" (${agentLabel(kind)})`).join(", ")}.`;

export const DELEGATE_DESCRIPTION = [
  "Hand a task to an agent in this app: opens a new worker session with the agent you pick and sends your prompt as its first turn. Use it to have a different agent do real work (an implementation, an independent review, a second attempt) or to split work that can run side by side.",
  "",
  `${AGENTS_LINE} Omit agent to use the same agent as this session (or, when you name a model, the agent that offers it).`,
  "",
  "The call returns at once with the worker's session_id. Do not poll or wait in a loop: when the worker finishes, the app delivers its final answer to you as a new message in this conversation. Until then continue with other work or end your turn.",
  "",
  "The prompt must stand alone — the worker sees none of this conversation. Include file paths, what to do, what done looks like, and what to report back. The worker runs in this session's folder with this session's permission mode, and the user answers its permission prompts in its own tab. Pass isolation \"worktree\" when it will edit files while you or another worker edit the same tree.",
  "",
  `Follow up with ${SEND_MESSAGE_TOOL} to the worker's session_id (its next answer comes back the same way), look at its conversation with ${READ_SESSION_TOOL}, stop it with ${STOP_WORKER_TOOL}. A worker cannot delegate further.`,
].join("\n");

export const STOP_WORKER_DESCRIPTION = "Stop a worker session you started with delegate: interrupts its current turn and tells the app you no longer wait for its result. The session stays open for the user. Only your own workers can be stopped.";

export const CONSULT_DESCRIPTION = [
  "Ask another agent one question and get its answer as this call's result. The other agent runs once, without tools and without this conversation: it cannot read files, run commands or see anything you do not put in the prompt. Use it for a second opinion, a review of text or a diff you paste in, or a quick comparison between models.",
  "",
  `${AGENTS_LINE} Omit agent to ask the same agent as this session (or, when you name a model, the agent that offers it).`,
  "",
  `The call blocks until the answer arrives (up to timeout_seconds, default ${CONSULT_TIMEOUT.default}). When the other agent has to read or change the project, use ${DELEGATE_TOOL} instead.`,
].join("\n");

export const DELEGATE_SYSTEM_PROMPT = [
  `You can hand work to other agents in this app (${AGENT_KINDS.map(agentLabel).join(", ")}): ${DELEGATE_FULL_NAME} starts a worker session whose result comes back to you as a message, and ${CONSULT_FULL_NAME} asks another agent one tool-less question and returns its answer.`,
  "Delegate only when the user asks for another agent or when independent work clearly gains from it; do the rest yourself. After delegating, do not poll the worker — carry on or end your turn, and act on the result when it arrives.",
].join(" ");

export const WORKER_SYSTEM_PROMPT = "This session may be a worker started by another session in this app. When a message begins with \"Task from another session\", do that task and end the turn with a self-contained report (what you did, what you found, what is left): the app sends your final answer of that turn back to the session that asked. Do not message that session yourself, and ask the user (not that session) when you need a decision.";

export interface DelegatedTask {
  title: string;
  prompt: string;
  agent?: AgentKind;
  model?: string;
  isolation?: WorkerIsolation;
}

export function delegatedTask(input: JSONValue): DelegatedTask | undefined {
  const title = jstr(jget(input, "title"))?.trim();
  const prompt = jstr(jget(input, "prompt"))?.trim();
  if (title === undefined || title === "" || prompt === undefined || prompt === "") return undefined;
  const agent = jstr(jget(input, "agent"));
  const model = jstr(jget(input, "model"))?.trim();
  const isolation = jstr(jget(input, "isolation"));
  return {
    title, prompt,
    ...(isAgentKind(agent) ? { agent } : {}),
    ...(model !== undefined && model !== "" ? { model } : {}),
    ...(isolation === "worktree" || isolation === "shared" ? { isolation } : {}),
  };
}

export function delegateStartedText(worker: { id: string; agent: AgentKind; directory: string }): string {
  return `Worker started (session_id: ${worker.id}, agent: ${worker.agent}, folder: ${worker.directory}). Its final answer will be delivered to you as a message when it finishes — do not poll. Continue with other work or end your turn.`;
}

const WORKER_ID = /\bsession_id: ([0-9A-Za-z-]{8,})\b/;

export function delegatedWorkerID(result: string | undefined): string | undefined {
  return result === undefined || !result.startsWith("Worker started") ? undefined : WORKER_ID.exec(result)?.[1];
}

export function workerTaskPrompt(from: { id: string; title: string }, prompt: string): string {
  return `Task from another session in this app ("${from.title}", id ${from.id}). You are its worker: do the task below, then end your turn with a self-contained report — the app sends your final answer back to that session, so do not message it yourself.\n\n${prompt}`;
}

export function workerTaskDisplay(title: string, prompt: string): string {
  return t("↪ Delegated from {title}: {prompt}", { title, prompt });
}

const TASK_PROMPT = /^Task from another session in this app \("([\s\S]*?)", id [^)\n]*\)\. [^\n]*\n\n([\s\S]*)$/;

export const WORKER_OUTCOMES = ["finished", "stopped", "failed", "ended"] as const;
export type WorkerOutcome = (typeof WORKER_OUTCOMES)[number];

const outcomeLabels = (): Record<WorkerOutcome, string> => ({
  finished: t("result"), stopped: t("stopped"), failed: t("failed"), ended: t("ended"),
});

const EMPTY_RESULT: Record<WorkerOutcome, string> = {
  finished: `(The worker ended its turn without a text answer. Read its conversation with ${READ_SESSION_TOOL}.)`,
  stopped: `(The worker's turn was stopped before it gave an answer — by the user or by you. Its conversation so far is in ${READ_SESSION_TOOL}.)`,
  failed: `(The worker's turn failed without a text answer. Read its conversation with ${READ_SESSION_TOOL}.)`,
  ended: "(The worker session ended without a text answer.)",
};

export function workerResultBody(text: string, workerID: string, outcome: WorkerOutcome = "finished"): string {
  const trimmed = text.trim();
  if (trimmed === "") return EMPTY_RESULT[outcome];
  const characters = [...trimmed];
  if (characters.length <= WORKER_RESULT_LIMIT) return trimmed;
  return `${characters.slice(0, WORKER_RESULT_LIMIT).join("")}\n\n[Truncated at ${WORKER_RESULT_LIMIT} characters — read the rest with ${READ_SESSION_TOOL} (session_id ${workerID}).]`;
}

export function workerResultPrompt(worker: { id: string; title: string; agent: AgentKind }, outcome: WorkerOutcome, body: string): string {
  return `Result from worker session "${worker.title}" (id ${worker.id}, agent ${worker.agent}) — ${outcome}:\n\n${body}`;
}

export function workerResultDisplay(title: string, outcome: WorkerOutcome, body: string): string {
  return `↩ ${title} ${outcomeLabels()[outcome]}: ${body}`;
}

const RESULT_PROMPT = new RegExp(`^Result from worker session "([\\s\\S]*?)" \\(id [^)\\n]*\\) — (${WORKER_OUTCOMES.join("|")}):\\n\\n([\\s\\S]*)$`);

export function workerPromptDisplay(text: string): string | undefined {
  const task = TASK_PROMPT.exec(text);
  if (task !== null) return workerTaskDisplay(task[1]!, task[2]!);
  const result = RESULT_PROMPT.exec(text);
  return result === null ? undefined : workerResultDisplay(result[1]!, result[2] as WorkerOutcome, result[3]!);
}

export interface ConsultQuestion {
  prompt: string;
  agent?: AgentKind;
  model?: string;
}

export function consultQuestion(input: JSONValue): ConsultQuestion | undefined {
  const prompt = jstr(jget(input, "prompt"))?.trim();
  if (prompt === undefined || prompt === "") return undefined;
  const agent = jstr(jget(input, "agent"));
  const model = jstr(jget(input, "model"))?.trim();
  return { prompt, ...(isAgentKind(agent) ? { agent } : {}), ...(model !== undefined && model !== "" ? { model } : {}) };
}

export const CONSULT_SYSTEM_PROMPT = "You are answering one question from another AI agent's session. You have no tools and no access to its files or conversation — everything you get is in the message. Answer directly and completely in one reply; say plainly what you cannot judge from what was given.";
