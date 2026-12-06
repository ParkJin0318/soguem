import { isJSONObject, type JSONObject } from "../trailing-json.ts";
import { characterCount, prefixCharacters } from "../strings.ts";

export const HOOK_EVENT_NAMES = [
  "SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "Notification",
  "Stop", "SubagentStop", "PreCompact", "SessionEnd",
] as const;
export type HookEventName = (typeof HOOK_EVENT_NAMES)[number];

export interface HookEvent {
  name: HookEventName;
  sessionID?: string;
  cwd?: string;
  transcriptPath?: string;
  toolName?: string;
  toolInputSummary?: string;
  toolCommand?: string;
  toolAction?: string;
  prompt?: string;
  message?: string;
  source?: string;
}

export function newHookEvent(init: HookEvent): HookEvent {
  const event: HookEvent = { name: init.name };
  if (init.sessionID !== undefined) event.sessionID = init.sessionID;
  if (init.cwd !== undefined) event.cwd = init.cwd;
  if (init.transcriptPath !== undefined) event.transcriptPath = init.transcriptPath;
  if (init.toolName !== undefined) event.toolName = init.toolName;
  if (init.toolInputSummary !== undefined) event.toolInputSummary = init.toolInputSummary;
  if (init.toolCommand !== undefined) event.toolCommand = init.toolCommand;
  if (init.toolAction !== undefined) event.toolAction = init.toolAction;
  if (init.prompt !== undefined) event.prompt = init.prompt;
  if (init.message !== undefined) event.message = init.message;
  if (init.source !== undefined) event.source = init.source;
  return event;
}

const str = (value: unknown): string | undefined => (typeof value === "string" ? value : undefined);

export function hookEventFromInput(name: HookEventName, input: unknown): HookEvent {
  if (!isJSONObject(input)) return { name };
  const toolInput = isJSONObject(input.tool_input) ? input.tool_input : undefined;
  const summary = summarizeToolInput(toolInput);
  return newHookEvent({
    name,
    sessionID: str(input.session_id),
    cwd: str(input.cwd),
    transcriptPath: str(input.transcript_path),
    toolName: str(input.tool_name),
    ...(summary !== null ? { toolInputSummary: summary } : {}),
    toolCommand: str(toolInput?.command),
    toolAction: str(toolInput?.action),
    prompt: str(input.prompt),
    message: str(input.message),
    source: str(input.source),
  });
}

function flattenAndClip(value: string): string {
  const flattened = value.replaceAll("\n", " ");
  return characterCount(flattened) > 80 ? prefixCharacters(flattened, 79) + "…" : flattened;
}

export function summarizeToolInput(input: JSONObject | undefined): string | null {
  if (input === undefined) return null;
  const preferredKeys = ["description", "command", "file_path", "path", "pattern", "url", "prompt", "query", "skill"];
  for (const key of preferredKeys) {
    const value = input[key];
    if (typeof value === "string" && value !== "") return flattenAndClip(value);
  }
  return null;
}

export function hookEventDisplayDetail(event: HookEvent): string {
  switch (event.name) {
    case "PreToolUse":
    case "PostToolUse":
      if (event.toolName === undefined) return event.name;
      if (event.toolInputSummary === undefined) return event.toolName;
      return `${event.toolName} — ${event.toolInputSummary}`;
    case "UserPromptSubmit":
      if (event.prompt === undefined || event.prompt === "") return event.name;
      return flattenAndClip(event.prompt);
    case "Notification":
      return event.message ?? event.name;
    case "SessionStart":
      if (event.source === undefined) return event.name;
      return `${event.name} (${event.source})`;
    default:
      return event.name;
  }
}
