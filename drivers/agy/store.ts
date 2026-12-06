import { join } from "node:path";
import type { SessionUpdate } from "../../shared/session/agent-protocol.ts";
import type { SessionStore } from "../agents/session-store.ts";
import { decodeSessionUpdate } from "./stdio-decode.ts";
import { agyConversationPath, agyReplayEntries, agySubagentSpawns, readAgySteps, type AgyReplayEntry } from "./conversation-db.ts";
import { listAgySessions } from "./history.ts";

const SUBAGENT_LIMIT = 50;

function replayed(entries: readonly AgyReplayEntry[]): SessionUpdate[] {
  return entries.map((entry): SessionUpdate => (
    entry.kind === "checkpoint"
      ? { kind: "compaction", id: `checkpoint-${entry.index}`, status: "completed" }
      : decodeSessionUpdate(entry.update)
  ));
}

function underParent(update: SessionUpdate, parent: string): SessionUpdate | undefined {
  switch (update.kind) {
    case "agentText":
    case "thought":
      return { ...update, parentToolUseID: update.parentToolUseID ?? parent };
    case "toolCall":
      return { ...update, update: { ...update.update, parentToolUseID: update.update.parentToolUseID ?? parent } };
    default:
      return undefined;
  }
}

export function readAgyTranscript(home: string, sessionID: string, cwd: string): SessionUpdate[] | undefined {
  const root = join(home, ".gemini", "antigravity-cli");
  const path = agyConversationPath(root, sessionID);
  const rows = path === undefined ? undefined : readAgySteps(path);
  if (rows === undefined) return undefined;
  const entries = agyReplayEntries(rows, cwd);
  if (rows.length > 0 && entries.length === 0) return undefined;
  const updates = replayed(entries);
  const callAt = new Map<number, string>();
  for (const entry of entries) {
    if (entry.kind !== "update" || entry.update.sessionUpdate !== "tool_call") continue;
    const id = entry.update.toolCallId;
    if (typeof id === "string") callAt.set(entry.index, id);
  }
  for (const spawn of agySubagentSpawns(root, sessionID).slice(0, SUBAGENT_LIMIT)) {
    const parent = callAt.get(spawn.step);
    const childPath = agyConversationPath(root, spawn.id);
    const childRows = parent === undefined || childPath === undefined ? undefined : readAgySteps(childPath);
    if (parent === undefined || childRows === undefined) continue;
    for (const update of replayed(agyReplayEntries(childRows, cwd).filter((entry) => entry.kind === "update"))) {
      const nested = underParent(update, parent);
      if (nested !== undefined) updates.push(nested);
    }
  }
  return updates;
}

export function agySessionStore(options: { home: string }): SessionStore {
  const { home } = options;
  const info = (sessionID: string, cwd: string) => listAgySessions(home, cwd, 500).find((entry) => entry.sessionID === sessionID);
  return {
    list: (cwd, limit) => listAgySessions(home, cwd, limit),
    info,
    read(sessionID, cwd) {
      const updates = readAgyTranscript(home, sessionID, cwd);
      if (updates === undefined) return undefined;
      const title = info(sessionID, cwd)?.title;
      return [...updates, ...(title !== undefined && title !== "" ? [{ kind: "sessionInfo" as const, title }] : [])];
    },
    rename: () => false,
  };
}
