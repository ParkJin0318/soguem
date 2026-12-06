import type { Database } from "bun:sqlite";
import { readFileSync, readdirSync, realpathSync } from "node:fs";
import { isAbsolute, join, relative } from "node:path";
import { jobj, jstr, parseJSON, type JSONObject } from "../../shared/session/json-value.ts";
import { protoFields, protoMessage, protoMessages, protoNumber, protoText, type ProtoField } from "./proto-wire.ts";
import { openAgyDatabase } from "./summaries-db.ts";
import { agyResultText, isSessionMcpTool, type AgyToolResult } from "./tool-result.ts";

const STEP_USER_INPUT = 14;
const STEP_PLANNER_RESPONSE = 15;
const STEP_ERROR_MESSAGE = 17;
const STEP_CHECKPOINT = 23;
const STEP_GENERIC = 132;
const STATUS_DONE = 3;

const STEP_METADATA = 5;
const STEP_ERROR = 31;
const STEP_BODY_USER_INPUT = 19;
const STEP_BODY_PLANNER_RESPONSE = 20;
const STEP_BODY_ERROR_MESSAGE = 24;
const STEP_BODY_GENERIC = 140;

interface StepRow {
  idx: number;
  step_type: number;
  status: number;
  step_payload: Uint8Array | null;
}

export type AgyReplayEntry =
  | { kind: "update"; index: number; update: JSONObject }
  | { kind: "checkpoint"; index: number };

export function agyConversationPath(root: string, conversationID: string): string | undefined {
  if (!/^[A-Za-z0-9-]+$/.test(conversationID)) return undefined;
  return join(root, "conversations", `${conversationID}.db`);
}

function textBlock(text: string): JSONObject {
  return { type: "text", text };
}

const TOOL_KINDS: Record<string, string> = {
  run_command: "execute", call_mcp_tool: "execute",
  read_file: "read", view_file: "read", list_dir: "read",
  write_file: "edit", edit_file: "edit", write_to_file: "edit",
  search_web: "search", grep_search: "search", find_by_name: "search",
};

const FILE_TOOLS: ReadonlySet<string> = new Set(["read_file", "view_file", "write_file", "edit_file", "write_to_file"]);

function rooted(path: string): string {
  return isAbsolute(path) ? path : `/${path}`;
}

function shownPath(cwd: string, path: string, directory = false): string {
  const shown = relative(cwd, rooted(path));
  return `${shown === "" ? "." : shown}${directory ? "/" : ""}`;
}

function quoted(text: string): string {
  return JSON.stringify(text);
}

function titleAndLocations(name: string, args: JSONObject, cwd: string): { title: string; locations?: JSONObject[] } {
  if (FILE_TOOLS.has(name)) {
    const path = jstr(args.Path) ?? jstr(args.AbsolutePath) ?? jstr(args.TargetFile);
    if (path !== undefined) return { title: `File ${shownPath(cwd, path)}`, locations: [{ path: rooted(path) }] };
  }
  switch (name) {
    case "run_command": {
      const command = jstr(args.CommandLine);
      if (command !== undefined) return { title: command };
      break;
    }
    case "list_dir": {
      const path = jstr(args.DirectoryPath);
      if (path !== undefined) return { title: `Directory ${shownPath(cwd, path, true)}`, locations: [{ path: rooted(path) }] };
      break;
    }
    case "find_by_name": {
      const directory = jstr(args.SearchDirectory);
      if (directory !== undefined) return { title: `Files named ${quoted(jstr(args.Pattern) ?? "")} in ${shownPath(cwd, directory, true)}` };
      break;
    }
    case "grep_search": {
      const path = jstr(args.SearchPath);
      if (path !== undefined) return { title: `Grep ${quoted(jstr(args.Query) ?? "")} in ${shownPath(cwd, path)}` };
      break;
    }
    case "search_web":
      return { title: `${quoted(jstr(args.query) ?? jstr(args.Query) ?? "")} on Web` };
    case "call_mcp_tool":
      return { title: `MCP Tool ${jstr(args.ToolName) ?? jstr(args.toolName) ?? ""}` };
    default:
      break;
  }
  return { title: `Run ${name}` };
}

function editTexts(edit: readonly ProtoField[]): { oldText?: string; newText: string } | undefined {
  const lines = protoMessages(protoMessage(protoMessage(edit, 3), 3), 3);
  if (lines.length === 0) return undefined;
  const before: string[] = [];
  const after: string[] = [];
  for (const line of lines) {
    const text = protoText(line, 1) ?? "";
    const type = protoNumber(line, 2) ?? 0;
    if (type !== 1) before.push(text);
    if (type !== 2) after.push(text);
  }
  const created = protoNumber(edit, 1) === 1;
  return { newText: after.join("\n"), ...(created ? {} : { oldText: before.join("\n") }) };
}

function uriName(uri: string): string {
  const tail = uri.replace(/\/+$/, "").split("/").at(-1) ?? uri;
  try {
    return decodeURIComponent(tail);
  } catch {
    return tail;
  }
}

function userBlocks(input: readonly ProtoField[]): JSONObject[] {
  const items = protoMessages(input, 3);
  if (items.length === 0) {
    const text = protoText(input, 2);
    return text === undefined || text === "" ? [] : [textBlock(text)];
  }
  const blocks: JSONObject[] = [];
  for (const item of items) {
    const text = protoText(item, 1);
    if (text !== undefined) {
      if (text !== "") blocks.push(textBlock(text));
      continue;
    }
    const scope = protoMessage(item, 2);
    const file = protoText(protoMessage(scope, 1), 5);
    const directory = protoText(protoMessage(scope, 2), 5);
    const command = protoText(protoMessage(protoMessage(scope, 27), 1), 1);
    if (file !== undefined) blocks.push({ type: "resource_link", uri: file, name: uriName(file) });
    else if (directory !== undefined) blocks.push({ type: "resource_link", uri: directory, name: `${uriName(directory)}/` });
    else if (command !== undefined && command !== "") blocks.push(textBlock(`/${command}`));
  }
  return blocks;
}

function errorOf(error: readonly ProtoField[]): string | undefined {
  const text = (protoText(error, 2) ?? protoText(error, 3) ?? protoText(error, 1))?.trim();
  return text === undefined || text === "" ? undefined : text;
}

function commandResult(resultText: string | undefined, payloadType: string, payload: readonly ProtoField[]): { output: string; exitCode?: number } {
  if (payloadType.endsWith("/gemini_coder.Step")) {
    const body = protoMessage(payload, 28);
    const exitCode = protoNumber(body, 6);
    return { output: protoText(protoMessage(body, 21), 1) ?? "", ...(exitCode !== undefined ? { exitCode } : {}) };
  }
  if (payloadType.endsWith(".RunCommand")) {
    const unknown = protoNumber(payload, 8) === 1;
    return { output: resultText ?? "", ...(unknown ? {} : { exitCode: protoNumber(payload, 1) ?? 0 }) };
  }
  return { output: resultText ?? "" };
}

function sessionToolResult(result: readonly ProtoField[]): AgyToolResult | undefined {
  const text = agyResultText(protoText(result, 1));
  const images = protoMessages(result, 4).flatMap((media) => {
    const mediaType = protoText(media, 1);
    const data = media.find((field) => field.number === 2 && field.bytes !== undefined)?.bytes;
    return mediaType !== undefined && mediaType.startsWith("image/") && data !== undefined && data.length > 0
      ? [{ mediaType, data: Buffer.from(data).toString("base64") }] : [];
  });
  if (text === undefined && images.length === 0) return undefined;
  return { ...(text !== undefined ? { text } : {}), ...(images.length > 0 ? { images } : {}) };
}

function toolCall(step: readonly ProtoField[], status: number, cwd: string): JSONObject | undefined {
  const call = protoMessage(protoMessage(step, STEP_METADATA), 4);
  const id = protoText(call, 1);
  const name = protoText(call, 2);
  if (id === undefined || name === undefined) return undefined;
  const args = jobj(parseJSON(protoText(call, 3) ?? "")) ?? {};
  const result = protoMessage(protoMessage(step, STEP_BODY_GENERIC), 2);
  const resultText = protoText(result, 1);
  const payload = protoMessage(result, 6);
  const payloadType = protoText(payload, 1) ?? "";
  const payloadValue = protoMessage(payload, 2);
  const failed = status !== STATUS_DONE;
  const { title, locations } = titleAndLocations(name, args, cwd);
  const path = FILE_TOOLS.has(name) ? jstr(args.Path) ?? jstr(args.AbsolutePath) ?? jstr(args.TargetFile) : undefined;
  const update: JSONObject = {
    sessionUpdate: "tool_call", toolCallId: id, name, args,
    status: failed ? "failed" : "completed",
    kind: TOOL_KINDS[name] ?? "other", title, rawInput: args,
  };
  if (locations !== undefined) update.locations = locations;
  const errorText = errorOf(protoMessage(step, STEP_ERROR));
  if (failed && errorText !== undefined) {
    update.rawOutput = errorText;
    update.content = [{ type: "content", content: textBlock(errorText) }];
    return update;
  }
  if (name === "run_command") {
    const ran = commandResult(resultText, payloadType, payloadValue);
    update.rawOutput = { output: ran.output, ...(ran.exitCode !== undefined ? { exit_code: ran.exitCode } : {}) };
    update.content = [{ type: "content", content: textBlock(ran.output) }];
  } else if (failed) {
    return update;
  } else if (name === "call_mcp_tool") {
    const answer = payloadType.endsWith(".McpTool") ? protoText(payloadValue, 3)
      : payloadType.endsWith("/gemini_coder.Step") ? protoText(protoMessage(payloadValue, 47), 3)
      : undefined;
    const text = answer ?? resultText;
    if (text !== undefined) {
      update.rawOutput = text;
      update.content = [{ type: "content", content: textBlock(text) }];
    }
  } else if (path !== undefined && payloadType.endsWith(".FileEdit")) {
    const texts = editTexts(payloadValue);
    update.rawOutput = {};
    if (texts !== undefined) update.content = [{ type: "diff", path: jstr(args.Path) ?? path, ...texts }];
  } else if (isSessionMcpTool(name)) {
    const answer = sessionToolResult(result);
    if (answer !== undefined) {
      if (answer.text !== undefined) update.rawOutput = answer.text;
      update.content = [
        ...(answer.text !== undefined ? [{ type: "content", content: textBlock(answer.text) }] : []),
        ...(answer.images ?? []).map((image) => ({ type: "content", content: { type: "image", mimeType: image.mediaType, data: image.data } })),
      ];
    }
  }
  return update;
}

export function agyToolResults(root: string, conversationID: string): Map<string, AgyToolResult> {
  const results = new Map<string, AgyToolResult>();
  const path = agyConversationPath(root, conversationID);
  for (const row of (path === undefined ? undefined : readAgySteps(path)) ?? []) {
    if (row.step_type !== STEP_GENERIC || row.status !== STATUS_DONE) continue;
    const step = protoFields(row.step_payload);
    const call = protoMessage(protoMessage(step, STEP_METADATA), 4);
    const id = protoText(call, 1);
    const name = protoText(call, 2);
    if (id === undefined || name === undefined || !isSessionMcpTool(name)) continue;
    const answer = sessionToolResult(protoMessage(protoMessage(step, STEP_BODY_GENERIC), 2));
    if (answer !== undefined) results.set(id, answer);
  }
  return results;
}

export function agyReplayEntries(rows: readonly StepRow[], cwd: string): AgyReplayEntry[] {
  const entries: AgyReplayEntry[] = [];
  let base = cwd;
  try {
    base = realpathSync(cwd);
  } catch {
  }
  let answered = false;
  for (const row of rows) {
    const step = protoFields(row.step_payload);
    const push = (update: JSONObject) => entries.push({ kind: "update", index: row.idx, update });
    if (row.step_type === STEP_USER_INPUT) {
      for (const content of userBlocks(protoMessage(step, STEP_BODY_USER_INPUT))) push({ sessionUpdate: "user_message_chunk", content });
      answered = false;
    } else if (row.step_type === STEP_PLANNER_RESPONSE) {
      const response = protoMessage(step, STEP_BODY_PLANNER_RESPONSE);
      const thinking = protoText(response, 3);
      const text = protoText(response, 8) ?? protoText(response, 1);
      if (thinking !== undefined && thinking !== "") push({ sessionUpdate: "agent_thought_chunk", content: textBlock(thinking) });
      if (text !== undefined && text !== "") {
        push({ sessionUpdate: "agent_message_chunk", content: textBlock(answered ? `\n\n${text}` : text) });
        answered = true;
      }
    } else if (row.step_type === STEP_ERROR_MESSAGE) {
      const body = protoMessage(step, STEP_BODY_ERROR_MESSAGE);
      const text = errorOf(protoMessage(body, 3));
      if (text !== undefined && protoNumber(body, 5) === 1) {
        push({ sessionUpdate: "agent_message_chunk", content: textBlock(`\n⚠ ${text}\n`) });
        answered = true;
      }
    } else if (row.step_type === STEP_GENERIC) {
      const update = toolCall(step, row.status, base);
      if (update !== undefined) push(update);
    } else if (row.step_type === STEP_CHECKPOINT && row.status === STATUS_DONE) {
      entries.push({ kind: "checkpoint", index: row.idx });
    }
  }
  return entries;
}

export function readAgySteps(path: string): StepRow[] | undefined {
  const db: Database | undefined = openAgyDatabase(path);
  if (db === undefined) return undefined;
  try {
    return db.query<StepRow, []>("SELECT idx, step_type, status, step_payload FROM steps ORDER BY idx").all();
  } catch {
    return undefined;
  } finally {
    db.close();
  }
}

export function agySubagentSpawns(root: string, conversationID: string): { id: string; step: number }[] {
  if (!/^[A-Za-z0-9-]+$/.test(conversationID)) return [];
  const directory = join(root, "brain", conversationID, ".system_generated", "subagents");
  let names: string[];
  try {
    names = readdirSync(directory).filter((name) => name.endsWith(".json"));
  } catch {
    return [];
  }
  const found: { id: string; step: number }[] = [];
  for (const name of names) {
    try {
      const parsed = jobj(parseJSON(readFileSync(join(directory, name), "utf8")));
      const id = jstr(parsed?.conversationId);
      if (id === undefined || !/^[A-Za-z0-9-]+$/.test(id)) continue;
      const step = parsed?.spawnStepIndex;
      found.push({ id, step: typeof step === "number" ? step : Number.MAX_SAFE_INTEGER });
    } catch {
    }
  }
  return found.sort((lhs, rhs) => lhs.step - rhs.step);
}
