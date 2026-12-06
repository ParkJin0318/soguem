import { jarr, jget, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";

export const COMMAND_NAME = /<command-name>([\s\S]*?)<\/command-name>/;
export const COMMAND_ARGS = /<command-args>([\s\S]*?)<\/command-args>/;
export const INTERRUPTED_PREFIX = "[Request interrupted by user";
export const MACHINE_PREFIXES: readonly string[] = [
  "<local-command-stdout>", "<local-command-stderr>", "<local-command-caveat>", "<task-notification>", "<bash-stdout>", "<bash-stderr>", "Caveat:",
  "This session is being continued from a previous conversation",
];

export type ClaudeUserLine =
  | { kind: "human" }
  | { kind: "command"; text: string }
  | { kind: "interrupted" }
  | { kind: "hidden" };

const HUMAN: ClaudeUserLine = { kind: "human" };
const HIDDEN: ClaudeUserLine = { kind: "hidden" };

export function claudeCommandText(text: string): string | undefined {
  if (!text.startsWith("<command-name>") && !text.startsWith("<command-message>")) return undefined;
  const name = COMMAND_NAME.exec(text)?.[1]?.trim();
  if (name === undefined || name === "") return undefined;
  const args = COMMAND_ARGS.exec(text)?.[1]?.trim() ?? "";
  return args === "" ? name : `${name} ${args}`;
}

export function claudeUserText(content: JSONValue | undefined): string {
  if (typeof content === "string") return content;
  return (jarr(content) ?? []).flatMap((block) => (jstr(jget(block, "type")) === "text" ? [jstr(jget(block, "text")) ?? ""] : [])).join("\n");
}

export function claudeUserLine(entry: JSONObject): ClaudeUserLine {
  if (entry.isMeta === true || entry.isCompactSummary === true || entry.isVisibleInTranscriptOnly === true) return HIDDEN;
  const origin = jstr(jget(entry.origin, "kind"));
  if (origin !== undefined && origin !== "human") return HIDDEN;
  const content = jget(entry.message, "content");
  const blocks = typeof content === "string" ? [] : jarr(content) ?? [];
  if (blocks.some((block) => jstr(jget(block, "type")) === "tool_result")) return HIDDEN;
  const text = claudeUserText(content).trim();
  if (text === "") return blocks.some((block) => jstr(jget(block, "type")) === "image") ? HUMAN : HIDDEN;
  if (text.startsWith(INTERRUPTED_PREFIX)) return { kind: "interrupted" };
  if (MACHINE_PREFIXES.some((prefix) => text.startsWith(prefix))) return HIDDEN;
  const command = claudeCommandText(text);
  return command === undefined ? HUMAN : { kind: "command", text: command };
}

export function isClaudeHumanTurn(entry: JSONObject): boolean {
  const { kind } = claudeUserLine(entry);
  return kind === "human" || kind === "command";
}
