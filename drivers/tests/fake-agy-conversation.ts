import { Database } from "bun:sqlite";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const utf8 = new TextEncoder();

function varint(value: number): number[] {
  const out: number[] = [];
  let rest = BigInt(value);
  do {
    let byte = Number(rest & 0x7fn);
    rest >>= 7n;
    if (rest > 0n) byte |= 0x80;
    out.push(byte);
  } while (rest > 0n);
  return out;
}

export function num(field: number, value: number): Uint8Array {
  return Uint8Array.from([...varint(field << 3), ...varint(value)]);
}

export function bytes(field: number, value: string | Uint8Array): Uint8Array {
  const body = typeof value === "string" ? utf8.encode(value) : value;
  return Uint8Array.from([...varint((field << 3) | 2), ...varint(body.length), ...body]);
}

export function message(...parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    out.set(part, offset);
    offset += part.length;
  }
  return out;
}

export interface FakeStep {
  type: number;
  status: number;
  payload: Uint8Array;
}

export interface FakeCall {
  id: string;
  name: string;
  args: Record<string, unknown>;
}

const DONE = 3;

function metadata(call?: FakeCall): Uint8Array {
  return bytes(5, message(...(call === undefined ? [] : [bytes(4, message(bytes(1, call.id), bytes(2, call.name), bytes(3, JSON.stringify(call.args))))])));
}

function step(type: number, status: number, ...body: Uint8Array[]): FakeStep {
  return { type, status, payload: message(num(1, type), num(4, status), ...body) };
}

export function userInput(text: string): FakeStep {
  return step(14, DONE, metadata(), bytes(19, message(bytes(2, text))));
}

export type FakeUserItem = { text: string } | { file: string } | { directory: string } | { command: string } | { embedded: string };

export function userItems(response: string, items: readonly FakeUserItem[]): FakeStep {
  const encoded = items.map((item) => bytes(3, "text" in item ? message(bytes(1, item.text)) : message(bytes(2,
    "file" in item ? message(bytes(1, message(bytes(5, item.file))))
      : "directory" in item ? message(bytes(2, message(bytes(5, item.directory))))
      : "command" in item ? message(bytes(27, message(bytes(1, message(bytes(1, item.command), bytes(2, "<PLAN>…</PLAN>"))))))
      : message(bytes(11, message(bytes(1, item.embedded)))),
  ))));
  return step(14, DONE, metadata(), bytes(19, message(bytes(2, response), ...encoded)));
}

export function planner(options: { thinking?: string; response?: string }): FakeStep {
  return step(15, DONE, metadata(), bytes(20, message(
    ...(options.response !== undefined ? [bytes(1, options.response)] : []),
    ...(options.thinking !== undefined ? [bytes(3, options.thinking)] : []),
  )));
}

export function toolStep(call: FakeCall, options: {
  status?: number; result?: string; error?: string; payload?: { type: string; value: Uint8Array }; media?: { mimeType: string; data: Uint8Array }[];
} = {}): FakeStep {
  const result = options.result === undefined && options.payload === undefined && options.media === undefined ? [] : [bytes(2, message(
    ...(options.result !== undefined ? [bytes(1, options.result)] : []),
    ...(options.media ?? []).map((media) => bytes(4, message(bytes(1, media.mimeType), bytes(2, media.data)))),
    ...(options.payload !== undefined ? [bytes(6, message(bytes(1, `type.googleapis.com/${options.payload.type}`), bytes(2, options.payload.value)))] : []),
  ))];
  return step(132, options.status ?? DONE, metadata(call),
    ...(options.error !== undefined ? [bytes(31, message(bytes(2, options.error), bytes(3, options.error)))] : []),
    bytes(140, message(...result)));
}

export function errorMessage(text: string, shown = true): FakeStep {
  return step(17, DONE, metadata(), bytes(24, message(bytes(3, message(bytes(1, "Agent execution terminated due to error."), bytes(2, text), bytes(3, text))), ...(shown ? [num(5, 1)] : []))));
}

export function checkpoint(): FakeStep {
  return step(23, DONE, metadata());
}

export function fileEdit(path: string, lines: string[], created = false): { type: string; value: Uint8Array } {
  const typed = lines.map((line) => message(bytes(1, line.slice(1)), num(2, line[0] === "+" ? 1 : line[0] === "-" ? 2 : 3)));
  return {
    type: "exa.cortex.core.tools.FileEdit",
    value: message(num(1, created ? 1 : 3), bytes(2, path), bytes(3, message(bytes(3, message(...typed.map((line) => bytes(3, line))))))),
  };
}

export function mcpAnswer(server: string, answer: string): { type: string; value: Uint8Array } {
  return { type: "exa.cortex.core.tools.McpTool", value: message(bytes(1, server), bytes(3, answer)) };
}

export function ranCommand(exitCode: number): { type: string; value: Uint8Array } {
  return { type: "exa.cortex.core.tools.RunCommand", value: message(...(exitCode === 0 ? [] : [num(1, exitCode)]), bytes(5, "zsh")) };
}

export function writeAgyConversation(root: string, conversationID: string, steps: readonly FakeStep[]): string {
  const directory = join(root, "conversations");
  mkdirSync(directory, { recursive: true });
  const path = join(directory, `${conversationID}.db`);
  const db = new Database(path);
  db.run("PRAGMA journal_mode = WAL");
  db.run("CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER NOT NULL DEFAULT 0, status INTEGER NOT NULL DEFAULT 0, metadata BLOB, step_payload BLOB)");
  steps.forEach((entry, index) => db.run("INSERT INTO steps (idx, step_type, status, step_payload) VALUES (?, ?, ?, ?)", [index, entry.type, entry.status, entry.payload]));
  db.run("PRAGMA wal_checkpoint(TRUNCATE)");
  db.close();
  for (const suffix of ["-wal", "-shm"]) rmSync(`${path}${suffix}`, { force: true });
  return path;
}

export function writeAgySubagent(root: string, parentID: string, childID: string, spawnStepIndex: number): void {
  const directory = join(root, "brain", parentID, ".system_generated", "subagents");
  mkdirSync(directory, { recursive: true });
  writeFileSync(join(directory, `${childID}.json`), JSON.stringify({ conversationId: childID, state: "SUBAGENT_STATE_ALIVE", spawnStepIndex }));
}

export function writeAgySummaries(root: string, conversations: readonly { id: string; title: string; cwd: string; parent?: string }[]): void {
  mkdirSync(root, { recursive: true });
  const db = new Database(join(root, "conversation_summaries.db"));
  db.run("CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, workspace_uris TEXT, last_modified_time TEXT, parent_conversation_id TEXT)");
  for (const conversation of conversations) {
    db.run("INSERT INTO conversation_summaries VALUES (?, ?, '', ?, '2026-11-25 07:59:57.294687+00:00', ?)", [
      conversation.id, conversation.title, JSON.stringify([`file://${conversation.cwd}`]), conversation.parent ?? "",
    ]);
  }
  db.close();
}
