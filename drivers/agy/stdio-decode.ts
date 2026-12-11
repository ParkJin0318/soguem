import {
  SESSION_MODE, TOOL_KINDS, canonicalToolName,
  type ElicitationRequest, type PermissionDecision, type PermissionOption, type PermissionOptionKind, type PermissionRequest,
  type PlanEntry, type SessionCommand, type SessionConfigChoice, type SessionConfigOption, type SessionMode,
  type SessionUpdate, type SubagentLaunch, type ToolCallUpdate, type ToolDiff, type ToolImage, type ToolInputFacts, type ToolKind, type ToolLocation, type ToolStatus,
  type TurnUsage,
} from "../../shared/session/agent-protocol.ts";
import { jarr, jget, jint, jnum, jobj, jstr, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import { lastPathComponent } from "../../shared/strings.ts";
import { unwrappedMcpCall } from "./tool-result.ts";
import { t } from "../../shared/i18n.ts";

const AGY_MODE_IDS: Record<string, string> = { "accept-edits": SESSION_MODE.acceptEdits };
const APP_MODE_IDS: Record<string, string> = Object.fromEntries(Object.entries(AGY_MODE_IDS).map(([agy, app]) => [app, agy]));

export function modeFromAgy(id: string): string {
  return Object.hasOwn(AGY_MODE_IDS, id) ? AGY_MODE_IDS[id]! : id;
}

export function modeToAgy(id: string): string {
  return Object.hasOwn(APP_MODE_IDS, id) ? APP_MODE_IDS[id]! : id;
}

function attachedFile(uri: string | undefined, name: string | undefined): { path: string; directory: boolean } | undefined {
  if (uri === undefined || !uri.startsWith("file://")) return undefined;
  let path: string;
  try {
    path = decodeURI(uri.slice("file://".length));
  } catch {
    return undefined;
  }
  const directory = (name ?? "").endsWith("/") || path.endsWith("/");
  return { path: path.replace(/\/+$/, "") || "/", directory };
}

function contentText(block: JSONValue | undefined): string | undefined {
  if (jstr(jget(block, "type")) !== "text") return undefined;
  return jstr(jget(block, "text"));
}

export function decodeSessionUpdate(update: JSONValue | undefined): SessionUpdate {
  const kind = jstr(jget(update, "sessionUpdate"));
  switch (kind) {
    case "user_message_chunk": {
      const content = jget(update, "content");
      const text = contentText(content);
      if (text !== undefined) {
        const messageID = jstr(jget(update, "messageId"));
        return { kind: "userText", text, ...(messageID !== undefined ? { messageID } : {}) };
      }
      if (jstr(jget(content, "type")) === "image") {
        const data = jstr(jget(content, "data"));
        const mediaType = jstr(jget(content, "mimeType"));
        if (data !== undefined && mediaType !== undefined) return { kind: "userImage", mediaType, data };
      }
      const uri = jstr(jget(content, "uri")) ?? jstr(jget(content, "resource", "uri"));
      const name = jstr(jget(content, "name"));
      const file = attachedFile(uri, name);
      if (file !== undefined) return { kind: "userFile", ...file };
      const label = name ?? uri;
      return label === undefined ? { kind: "other" } : { kind: "userText", text: `@${label}` };
    }
    case "agent_message_chunk": {
      const text = contentText(jget(update, "content"));
      if (text === undefined) return { kind: "other" };
      const messageID = jstr(jget(update, "messageId"));
      return { kind: "agentText", text, ...(messageID !== undefined ? { messageID } : {}) };
    }
    case "agent_thought_chunk": {
      const text = contentText(jget(update, "content"));
      return text === undefined ? { kind: "other" } : { kind: "thought", text };
    }
    case "tool_call":
    case "tool_call_update": {
      const decoded = decodeToolCall(update);
      return decoded === undefined ? { kind: "other" } : { kind: "toolCall", update: decoded, created: kind === "tool_call" };
    }
    case "available_commands_update":
      return { kind: "commands", commands: decodeCommands(jget(update, "availableCommands")) };
    case "current_mode_update": {
      const modeID = jstr(jget(update, "currentModeId"));
      return modeID === undefined ? { kind: "other" } : { kind: "mode", modeID: modeFromAgy(modeID) };
    }
    case "config_option_update":
      return { kind: "configOptions", options: decodeConfigOptions(jget(update, "configOptions")) };
    case "session_info_update": {
      const title = jstr(jget(update, "title"));
      return { kind: "sessionInfo", ...(title !== undefined ? { title } : {}) };
    }
    case "usage_update": {
      const used = jint(jget(update, "used"));
      const size = jint(jget(update, "size"));
      if (used === undefined || size === undefined || size <= 0) return { kind: "other" };
      return { kind: "usage", used, size };
    }
    case "plan":
      return { kind: "plan", entries: decodePlanEntries(jget(update, "entries")) };
    default:
      return { kind: "other" };
  }
}

const PLAN_STATUSES: ReadonlySet<string> = new Set(["pending", "in_progress", "completed"]);

function decodePlanEntries(json: JSONValue | undefined): PlanEntry[] {
  return (jarr(json) ?? []).flatMap((entry): PlanEntry[] => {
    const content = jstr(jget(entry, "content"));
    if (content === undefined || content.trim() === "") return [];
    const status = jstr(jget(entry, "status"));
    return [{ content, status: status !== undefined && PLAN_STATUSES.has(status) ? status as PlanEntry["status"] : "pending" }];
  });
}

const TOOL_STATUSES: ReadonlySet<string> = new Set(["pending", "in_progress", "completed", "failed"]);
const TOOL_KIND_SET: ReadonlySet<string> = new Set(TOOL_KINDS);

export const AGY_SUBAGENT_TOOL = "invoke_subagent";

function subagentLaunch(input: JSONValue | undefined): SubagentLaunch {
  const type = jstr(jget(input, "TypeName")) ?? jstr(jget(input, "Role"));
  const prompt = jstr(jget(input, "Prompt"));
  const task = jstr(jget(input, "Role")) ?? prompt?.trim().split("\n")[0];
  const model = jstr(jget(input, "Model"));
  return {
    ...(type !== undefined ? { type } : {}), ...(task !== undefined && task !== "" ? { task } : {}),
    ...(prompt !== undefined ? { prompt } : {}), ...(model !== undefined ? { model } : {}),
  };
}

const INPUT_SUMMARY_KEYS = [
  "description", "command", "CommandLine", "file_path", "Path", "AbsolutePath", "TargetFile", "path", "DirectoryPath", "SearchPath",
  "pattern", "Pattern", "Query", "query", "url", "Url", "skill", "title",
] as const;
const INPUT_PATH_KEYS: ReadonlySet<string> = new Set(["file_path", "Path", "AbsolutePath", "TargetFile"]);
const INPUT_NOTE_KEY = "toolSummary";

function inputSummary(input: JSONObject): string | undefined {
  for (const key of INPUT_SUMMARY_KEYS) {
    const value = input[key];
    if (typeof value !== "string" || value === "") continue;
    return INPUT_PATH_KEYS.has(key) ? lastPathComponent(value) : value;
  }
  for (const key of Object.keys(input).sort()) {
    const candidate = input[key];
    if (typeof candidate === "string" && candidate !== "" && key !== INPUT_NOTE_KEY) return candidate;
  }
  const note = input[INPUT_NOTE_KEY];
  return typeof note === "string" && note !== "" ? note : undefined;
}

export function agyInputFacts(rawInput: JSONValue | undefined): ToolInputFacts | undefined {
  const input = jobj(rawInput);
  if (input === undefined) return undefined;
  const command = jstr(input.command) ?? jstr(input.CommandLine);
  const path = jstr(input.file_path) ?? jstr(input.Path) ?? jstr(input.AbsolutePath) ?? jstr(input.TargetFile) ?? jstr(input.path);
  const url = jstr(input.url) ?? jstr(input.Url);
  const summary = inputSummary(input);
  if (command === undefined && path === undefined && url === undefined && summary === undefined) return undefined;
  return {
    ...(command !== undefined ? { command } : {}), ...(path !== undefined ? { path } : {}),
    ...(url !== undefined ? { url } : {}), ...(summary !== undefined ? { summary } : {}),
  };
}

export function decodeToolCall(json: JSONValue | undefined): ToolCallUpdate | undefined {
  const toolCallId = jstr(jget(json, "toolCallId"));
  if (toolCallId === undefined) return undefined;
  const givenName = jstr(jget(json, "name"));
  const givenInput = jget(json, "rawInput");
  const wrapped = unwrappedMcpCall(givenName, givenInput);
  const name = wrapped === undefined ? givenName : wrapped.name;
  const title = jstr(jget(json, "title"));
  const kind = wrapped?.name === undefined ? jstr(jget(json, "kind")) : "other";
  const status = jstr(jget(json, "status"));
  const rawInput = wrapped?.name === undefined ? givenInput : wrapped.input ?? {};
  const rawOutput = jget(json, "rawOutput");
  const content = jarr(jget(json, "content"));
  const texts: string[] = [];
  const images: ToolImage[] = [];
  const diffs: ToolDiff[] = [];
  for (const block of content ?? []) {
    const type = jstr(jget(block, "type"));
    if (type === "content") {
      const inner = jget(block, "content");
      const text = contentText(inner);
      if (text !== undefined) texts.push(text);
      if (jstr(jget(inner, "type")) === "image") {
        const data = jstr(jget(inner, "data"));
        const mediaType = jstr(jget(inner, "mimeType"));
        if (data !== undefined && data !== "" && mediaType !== undefined) images.push({ mediaType, data });
      }
    } else if (type === "diff") {
      const path = jstr(jget(block, "path"));
      const newText = jstr(jget(block, "newText"));
      if (path === undefined || newText === undefined) continue;
      const oldText = jstr(jget(block, "oldText"));
      diffs.push({ path, newText, ...(oldText !== undefined ? { oldText } : {}) });
    }
  }
  const locations = (jarr(jget(json, "locations")) ?? []).flatMap((location): ToolLocation[] => {
    const path = jstr(jget(location, "path"));
    if (path === undefined) return [];
    const line = jint(jget(location, "line"));
    return [{ path, ...(line !== undefined ? { line } : {}) }];
  });
  const subagent = name === AGY_SUBAGENT_TOOL ? subagentLaunch(rawInput) : undefined;
  const facts = agyInputFacts(rawInput);
  return {
    toolCallId,
    ...(subagent !== undefined ? { subagent } : {}),
    ...(name !== undefined ? { name: canonicalToolName(name) } : {}),
    ...(title !== undefined ? { title } : {}),
    ...(kind !== undefined && TOOL_KIND_SET.has(kind) ? { kind: kind as ToolKind } : {}),
    ...(status !== undefined && TOOL_STATUSES.has(status) ? { status: status as ToolStatus } : {}),
    ...(rawInput !== undefined && rawInput !== null ? { rawInput } : {}),
    ...(facts !== undefined ? { facts } : {}),
    ...(rawOutput !== undefined && rawOutput !== null ? { rawOutput } : {}),
    ...(texts.length > 0 ? { text: texts.join("\n") } : {}),
    ...(images.length > 0 ? { images } : {}),
    ...(diffs.length > 0 ? { diffs } : {}),
    ...(locations.length > 0 ? { locations } : {}),
  };
}

export function decodeCommands(json: JSONValue | undefined): SessionCommand[] {
  return (jarr(json) ?? []).flatMap((entry): SessionCommand[] => {
    const name = jstr(jget(entry, "name"));
    if (name === undefined || name === "") return [];
    const hint = jstr(jget(entry, "input", "hint"));
    return [{ name: name.replace(/^\//, ""), description: jstr(jget(entry, "description")) ?? "", ...(hint !== undefined ? { hint } : {}) }];
  });
}

export function decodeConfigOptions(json: JSONValue | undefined): SessionConfigOption[] {
  return (jarr(json) ?? []).flatMap((entry): SessionConfigOption[] => {
    const id = jstr(jget(entry, "id"));
    const currentValue = jstr(jget(entry, "currentValue"));
    if (id === undefined || currentValue === undefined) return [];
    const options = (jarr(jget(entry, "options")) ?? []).flatMap((choice): SessionConfigChoice[] => {
      const value = jstr(jget(choice, "value"));
      if (value === undefined) return [];
      const description = jstr(jget(choice, "description"));
      return [{ value, name: jstr(jget(choice, "name")) ?? value, ...(description !== undefined ? { description } : {}) }];
    });
    const category = jstr(jget(entry, "category"));
    if (category === "mode" || (category === undefined && id === "mode")) {
      return [{
        id, name: jstr(jget(entry, "name")) ?? id, currentValue: modeFromAgy(currentValue),
        options: options.map((choice) => ({ ...choice, value: modeFromAgy(choice.value) })), ...(category !== undefined ? { category } : {}),
      }];
    }
    return [{ id, name: jstr(jget(entry, "name")) ?? id, currentValue, options, ...(category !== undefined ? { category } : {}) }];
  });
}

export function decodeModes(json: JSONValue | undefined): { current?: string; modes: SessionMode[] } {
  const modes = (jarr(jget(json, "availableModes")) ?? []).flatMap((entry): SessionMode[] => {
    const id = jstr(jget(entry, "id"));
    if (id === undefined) return [];
    const description = jstr(jget(entry, "description"));
    return [{ id: modeFromAgy(id), name: jstr(jget(entry, "name")) ?? id, ...(description !== undefined ? { description } : {}) }];
  });
  const current = jstr(jget(json, "currentModeId"));
  return { modes, ...(current !== undefined ? { current: modeFromAgy(current) } : {}) };
}

const OPTION_KINDS: ReadonlySet<string> = new Set(["allow_once", "allow_always", "reject_once", "reject_always"]);

export function decodePermissionRequest(params: JSONValue | undefined): PermissionRequest | undefined {
  const call = decodeToolCall(jget(params, "toolCall"));
  if (call === undefined) return undefined;
  const options = (jarr(jget(params, "options")) ?? []).flatMap((entry): PermissionOption[] => {
    const optionId = jstr(jget(entry, "optionId"));
    const kind = jstr(jget(entry, "kind"));
    if (optionId === undefined || kind === undefined || !OPTION_KINDS.has(kind)) return [];
    return [{ optionId, name: jstr(jget(entry, "name")) ?? optionId, kind: kind as PermissionOptionKind }];
  });
  return {
    toolUseID: call.toolCallId,
    toolName: call.name ?? call.title ?? t("Tool"),
    input: call.rawInput ?? {},
    ...(call.facts !== undefined ? { facts: call.facts } : {}),
    options,
    ...(call.title !== undefined ? { title: call.title } : {}),
    ...(call.kind !== undefined ? { kind: call.kind } : {}),
    ...(call.diffs !== undefined ? { diffs: call.diffs } : {}),
  };
}

export function permissionOutcome(decision: PermissionDecision): JSONObject {
  return decision.kind === "selected"
    ? { outcome: { outcome: "selected", optionId: decision.optionId } }
    : { outcome: { outcome: "cancelled" } };
}

export function decodeElicitation(params: JSONValue | undefined): ElicitationRequest {
  const url = jstr(jget(params, "url"));
  const schema = jget(params, "requestedSchema");
  return {
    message: jstr(jget(params, "message")) ?? "",
    mode: jstr(jget(params, "mode")) === "url" ? "url" : "form",
    ...(schema !== undefined ? { requestedSchema: schema } : {}),
    ...(url !== undefined ? { url } : {}),
  };
}

export function decodeTurnUsage(json: JSONValue | undefined): TurnUsage | undefined {
  if (jobj(json) === undefined) return undefined;
  const inputTokens = jnum(jget(json, "inputTokens"));
  const outputTokens = jnum(jget(json, "outputTokens"));
  const totalTokens = jnum(jget(json, "totalTokens"));
  const cachedReadTokens = jnum(jget(json, "cachedReadTokens"));
  return {
    ...(inputTokens !== undefined ? { inputTokens } : {}),
    ...(outputTokens !== undefined ? { outputTokens } : {}),
    ...(totalTokens !== undefined ? { totalTokens } : {}),
    ...(cachedReadTokens !== undefined ? { cachedReadTokens } : {}),
  };
}
