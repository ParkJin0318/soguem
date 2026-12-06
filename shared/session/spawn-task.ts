import { jget, jstr, type JSONValue } from "./json-value.ts";

export const SESSION_MCP_SERVER = "session";
export const SPAWN_TASK_TOOL = "spawn_task";
export const DISMISS_TASK_TOOL = "dismiss_task";
export const SPAWN_TASK_FULL_NAME = `mcp__${SESSION_MCP_SERVER}__${SPAWN_TASK_TOOL}`;
export const DISMISS_TASK_FULL_NAME = `mcp__${SESSION_MCP_SERVER}__${DISMISS_TASK_TOOL}`;

export const SPAWN_TASK_DESCRIPTION = [
  "Flag an out-of-scope issue for a separate background task.",
  "",
  "Call this when you notice something worth fixing that would bloat the current change — dead code, stale docs, missing coverage, a confirmed TODO, or a security issue spotted in passing. Don't flag vague code-smell observations, trivial fixes you can do inline, or low-confidence hunches. A chip appears for the user; one click spins it off into its own session. Your current turn continues uninterrupted.",
  "",
  "The prompt must stand alone — include file paths and enough context to act without this conversation.",
  "",
  "The result includes a task_id; call dismiss_task with it if the suggestion later becomes stale.",
].join("\n");

export const DISMISS_TASK_DESCRIPTION = [
  "Withdraw a background-task chip you previously created with spawn_task.",
  "",
  "Call this when a suggestion you flagged is now stale, superseded, or irrelevant — e.g. you (or the user) already fixed it in this session, or you spawned a better-scoped replacement. To replace a chip: call spawn_task with the new suggestion first, then dismiss the old task_id.",
  "",
  "Only chips the user hasn't acted on can be withdrawn. If the user already started the task, the result says so — do not retry.",
].join("\n");

const TASK_ID = /\btask_[0-9a-z]{8}\b/;

export function spawnedTaskID(result: string | undefined): string | undefined {
  return result === undefined ? undefined : TASK_ID.exec(result)?.[0];
}

export interface SpawnedTask {
  title: string;
  prompt: string;
  tldr?: string;
}

export function spawnedTask(input: JSONValue): SpawnedTask | undefined {
  const title = jstr(jget(input, "title"))?.trim();
  const prompt = jstr(jget(input, "prompt"))?.trim();
  if (title === undefined || title === "" || prompt === undefined || prompt === "") return undefined;
  const tldr = jstr(jget(input, "tldr"))?.trim();
  return { title, prompt, ...(tldr !== undefined && tldr !== "" ? { tldr } : {}) };
}

export function dismissedTaskID(input: JSONValue): string | undefined {
  return jstr(jget(input, "task_id"));
}

export const LIST_SESSIONS_TOOL = "list_sessions";
export const READ_SESSION_TOOL = "read_session";
export const SEND_MESSAGE_TOOL = "send_message";

export const SESSION_ALLOWED_TOOLS = [SPAWN_TASK_TOOL, DISMISS_TASK_TOOL, LIST_SESSIONS_TOOL, READ_SESSION_TOOL].map((name) => `mcp__${SESSION_MCP_SERVER}__${name}`);

export const LIST_SESSIONS_DESCRIPTION = "List the other agent sessions open in this app, whichever agent runs them (up to 20 by default), one per line, tab-separated: id, title, agent, folder, whether it is working, waiting on the user, or idle, and — for a worker started with delegate — whose worker it is. Use it before read_session or send_message; never guess an id.";
export const READ_SESSION_DESCRIPTION = "Read the recent conversation of another session in this app (its user and assistant messages, newest last). Read-only.";
export const SEND_MESSAGE_DESCRIPTION = "Send a message to another session in this app, as a new turn for it. A busy session gets it when its current work ends. Say who you are and what you need; the other session can answer with send_message to your id. Do not use it for the user: talk to the user in this conversation.";

export function peerMessagePrompt(from: { id: string; title: string }, message: string): string {
  return `Message from another session in this app ("${from.title}", id ${from.id}):\n\n${message}`;
}

export function peerMessageDisplay(title: string, message: string): string {
  return `↪ ${title}: ${message}`;
}

const PEER_PROMPT = /^Message from another session in this app \("([\s\S]*?)", id [^)\n]*\):\n\n([\s\S]*)$/;

export function peerPromptDisplay(text: string): string | undefined {
  const match = PEER_PROMPT.exec(text);
  return match === null ? undefined : peerMessageDisplay(match[1]!, match[2]!);
}

export const SPAWN_TASK_SYSTEM_PROMPT = [
  `When you notice an out-of-scope issue worth its own change, flag it with ${SPAWN_TASK_FULL_NAME} instead of fixing it here; the user can start it as a separate session with one click.`,
  `Other sessions open in this app can be listed, read and messaged with the ${SESSION_MCP_SERVER} tools (${LIST_SESSIONS_TOOL}, ${READ_SESSION_TOOL}, ${SEND_MESSAGE_TOOL}).`,
].join(" ");
