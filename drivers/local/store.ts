import { appendFileSync, closeSync, copyFileSync, existsSync, mkdirSync, openSync, readFileSync, readSync, readdirSync, renameSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { SessionUpdate, ToolCallUpdate, ToolDiff, ToolKind, ToolLocation } from "../../shared/session/agent-protocol.ts";
import { parseJSON, type JSONValue } from "../../shared/session/json-value.ts";
import type { SessionStore } from "../agents/session-store.ts";
import type { ListedSession } from "../connection/connection.ts";
import type { ChatMessage } from "./endpoint.ts";

export interface StoredTool {
  name: string;
  title: string;
  kind: ToolKind;
  failed: boolean;
  locations?: ToolLocation[];
  diffs?: ToolDiff[];
}

export type StoredLine =
  | { type: "session"; id: string; cwd: string; createdAt: string }
  | { type: "message"; at: string; message: ChatMessage; id?: string; display?: string; files?: { path: string; directory: boolean }[]; tool?: StoredTool }
  | { type: "interrupted"; at: string }
  | { type: "compacted"; at: string; id: string };

const HEAD_BYTES = 64 * 1024;
const TITLE_LENGTH = 60;
const DIFF_LIMIT = 200_000;

function sessionFile(directory: string, id: string): string {
  return join(directory, `${id}.jsonl`);
}

function titleFile(directory: string, id: string): string {
  return join(directory, `${id}.title`);
}

function safeID(id: string): boolean {
  return /^[A-Za-z0-9-]+$/.test(id);
}

function parseLines(text: string): StoredLine[] {
  return text.split("\n").flatMap((line): StoredLine[] => {
    if (line.trim() === "") return [];
    const parsed = parseJSON(line);
    return parsed !== undefined && typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) && typeof parsed.type === "string"
      ? [parsed as unknown as StoredLine] : [];
  });
}

function readHead(path: string): string {
  const handle = openSync(path, "r");
  try {
    const buffer = Buffer.alloc(HEAD_BYTES);
    const read = readSync(handle, buffer, 0, HEAD_BYTES, 0);
    const text = buffer.subarray(0, read).toString("utf8");
    return read < HEAD_BYTES ? text : text.slice(0, text.lastIndexOf("\n") + 1);
  } finally {
    closeSync(handle);
  }
}

export function messageText(message: ChatMessage): string {
  const { content } = message;
  if (typeof content === "string") return content;
  if (content === null) return "";
  return content.flatMap((part) => (part.type === "text" ? [part.text] : [])).join("\n");
}

function shortTitle(text: string): string | undefined {
  const line = text.trim().split("\n").find((candidate) => candidate.trim() !== "")?.trim();
  if (line === undefined) return undefined;
  return line.length > TITLE_LENGTH ? `${line.slice(0, TITLE_LENGTH - 1)}…` : line;
}

function firstHumanText(lines: readonly StoredLine[]): string | undefined {
  for (const line of lines) {
    if (line.type === "message" && line.message.role === "user") return line.display ?? messageText(line.message);
  }
  return undefined;
}

export function storedTool(tool: StoredTool): StoredTool {
  const size = (tool.diffs ?? []).reduce((sum, diff) => sum + diff.newText.length + (diff.oldText?.length ?? 0), 0);
  if (size <= DIFF_LIMIT) return tool;
  const { diffs: _diffs, ...rest } = tool;
  return rest;
}

export class LocalSessionFiles {
  constructor(readonly directory: string) {}

  exists(id: string): boolean {
    return safeID(id) && existsSync(sessionFile(this.directory, id));
  }

  create(id: string, cwd: string): void {
    if (!safeID(id)) throw new Error(`세션 id 가 올바르지 않습니다: ${id}`);
    mkdirSync(this.directory, { recursive: true });
    const path = sessionFile(this.directory, id);
    if (existsSync(path)) return;
    writeFileSync(path, `${JSON.stringify({ type: "session", id, cwd, createdAt: new Date().toISOString() } satisfies StoredLine)}\n`);
  }

  append(id: string, line: StoredLine): void {
    appendFileSync(sessionFile(this.directory, id), `${JSON.stringify(line)}\n`);
  }

  read(id: string): StoredLine[] | undefined {
    if (!this.exists(id)) return undefined;
    try {
      return parseLines(readFileSync(sessionFile(this.directory, id), "utf8"));
    } catch {
      return undefined;
    }
  }

  title(id: string): string | undefined {
    try {
      const title = readFileSync(titleFile(this.directory, id), "utf8").trim();
      return title === "" ? undefined : title;
    } catch {
      return undefined;
    }
  }

  rename(id: string, title: string): boolean {
    if (!this.exists(id)) return false;
    const target = titleFile(this.directory, id);
    const staging = `${target}.${process.pid}`;
    writeFileSync(staging, title.trim());
    renameSync(staging, target);
    return true;
  }

  copy(from: string, to: string, keep: (lines: StoredLine[]) => StoredLine[]): boolean {
    const lines = this.read(from);
    if (lines === undefined || !safeID(to)) return false;
    const kept = keep(lines).map((line) => (line.type === "session" ? { ...line, id: to, createdAt: new Date().toISOString() } : line));
    writeFileSync(sessionFile(this.directory, to), kept.map((line) => `${JSON.stringify(line)}\n`).join(""));
    const title = titleFile(this.directory, from);
    if (existsSync(title)) copyFileSync(title, titleFile(this.directory, to));
    return true;
  }

  info(id: string): ListedSession | undefined {
    if (!this.exists(id)) return undefined;
    const path = sessionFile(this.directory, id);
    try {
      return this.entry(id, path, statSync(path).mtimeMs);
    } catch {
      return undefined;
    }
  }

  private entry(id: string, path: string, modified: number): ListedSession | undefined {
    const lines = parseLines(readHead(path));
    const head = lines[0];
    if (head?.type !== "session") return undefined;
    const human = firstHumanText(lines);
    if (human === undefined) return undefined;
    const title = this.title(id) ?? shortTitle(human);
    return { sessionID: id, cwd: head.cwd, updatedAt: new Date(modified).toISOString(), ...(title !== undefined ? { title } : {}) };
  }

  list(cwd: string | undefined, limit = 50): ListedSession[] {
    let names: string[];
    try {
      names = readdirSync(this.directory).filter((name) => name.endsWith(".jsonl"));
    } catch {
      return [];
    }
    const files = names.flatMap((name) => {
      const path = join(this.directory, name);
      try {
        return [{ id: name.slice(0, -".jsonl".length), path, modified: statSync(path).mtimeMs }];
      } catch {
        return [];
      }
    }).sort((lhs, rhs) => rhs.modified - lhs.modified);
    const listed: ListedSession[] = [];
    for (const file of files) {
      if (listed.length >= limit) break;
      let entry: ListedSession | undefined;
      try {
        entry = this.entry(file.id, file.path, file.modified);
      } catch {
        continue;
      }
      if (entry === undefined || (cwd !== undefined && entry.cwd !== cwd)) continue;
      listed.push(entry);
    }
    return listed;
  }
}

function parsedInput(raw: string): JSONValue {
  const parsed = parseJSON(raw);
  return parsed === undefined ? { arguments: raw } : parsed;
}

export function replayUpdates(lines: readonly StoredLine[]): SessionUpdate[] {
  const results = new Map<string, { text: string; tool?: StoredTool }>();
  for (const line of lines) {
    if (line.type === "message" && line.message.role === "tool") {
      results.set(line.message.tool_call_id, { text: line.message.content, ...(line.tool !== undefined ? { tool: line.tool } : {}) });
    }
  }
  const updates: SessionUpdate[] = [];
  for (const line of lines) {
    if (line.type === "interrupted") {
      updates.push({ kind: "interrupted" });
      continue;
    }
    if (line.type === "compacted") {
      updates.push({ kind: "compaction", id: line.id, status: "completed" });
      continue;
    }
    if (line.type !== "message") continue;
    const { message } = line;
    if (message.role === "user") {
      const text = line.display ?? messageText(message);
      if (text !== "") updates.push({ kind: "userText", text, ...(line.id !== undefined ? { messageID: line.id } : {}) });
      for (const file of line.files ?? []) updates.push({ kind: "userFile", path: file.path, directory: file.directory });
      continue;
    }
    if (message.role !== "assistant") continue;
    if (message.reasoning_content !== undefined && message.reasoning_content !== "") updates.push({ kind: "thought", text: message.reasoning_content });
    if (message.content !== null && message.content !== "") updates.push({ kind: "agentText", text: message.content, ...(line.id !== undefined ? { messageID: line.id } : {}) });
    for (const call of message.tool_calls ?? []) {
      const result = results.get(call.id);
      const tool = result?.tool;
      const update: ToolCallUpdate = {
        toolCallId: call.id,
        name: call.function.name,
        title: tool?.title ?? call.function.name,
        kind: tool?.kind ?? "other",
        status: result === undefined ? "failed" : tool?.failed === true ? "failed" : "completed",
        rawInput: parsedInput(call.function.arguments),
        ...(result !== undefined ? { text: result.text } : {}),
        ...(tool?.locations !== undefined ? { locations: tool.locations } : {}),
        ...(tool?.diffs !== undefined ? { diffs: tool.diffs } : {}),
      };
      updates.push({ kind: "toolCall", update, created: true });
    }
  }
  return updates;
}

export function localSessionStore(files: LocalSessionFiles): SessionStore {
  return {
    list: (cwd, limit) => files.list(cwd, limit),
    info: (sessionID) => files.info(sessionID),
    read(sessionID) {
      const lines = files.read(sessionID);
      if (lines === undefined) return undefined;
      const title = files.title(sessionID);
      return [...replayUpdates(lines), ...(title !== undefined ? [{ kind: "sessionInfo" as const, title }] : [])];
    },
    rename: (sessionID, _cwd, title) => files.rename(sessionID, title),
  };
}
