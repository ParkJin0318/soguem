import { randomUUID } from "node:crypto";
import { appendFileSync, statSync } from "node:fs";
import type { SessionUpdate } from "../../shared/session/agent-protocol.ts";
import type { SessionStore } from "../agents/session-store.ts";
import type { ListedSession } from "../connection/connection.ts";
import { titleOfFile } from "./history.ts";
import { ClaudeStream } from "./messages.ts";
import { claudeTranscriptPath, listClaudeSessions, readClaudeSubagents, readClaudeTranscript } from "./transcript.ts";

export function replayClaudeTranscript(path: string, cwd: string, upTo?: string): SessionUpdate[] {
  const updates: SessionUpdate[] = [];
  const stream = new ClaudeStream({ update: (update) => updates.push(update), backgroundTask: () => undefined, mcpServers: () => undefined }, cwd);
  for (const entry of readClaudeTranscript(path, upTo)) stream.receive(entry, true);
  for (const subagent of readClaudeSubagents(path)) {
    for (const entry of subagent.entries) stream.receive(entry, true);
  }
  stream.replayed();
  return updates;
}

export function claudeSessionStore(options: { home: string }): SessionStore {
  const { home } = options;
  const describe = (sessionID: string, cwd: string): { path: string; listed: ListedSession } | undefined => {
    const path = claudeTranscriptPath(home, cwd, sessionID);
    if (path === undefined) return undefined;
    try {
      const title = titleOfFile(path);
      return { path, listed: { sessionID, cwd, updatedAt: new Date(statSync(path).mtimeMs).toISOString(), ...(title !== undefined ? { title } : {}) } };
    } catch {
      return undefined;
    }
  };
  return {
    list: (cwd, limit) => listClaudeSessions(home, cwd, limit),
    info: (sessionID, cwd) => describe(sessionID, cwd)?.listed,
    read(sessionID, cwd) {
      const found = describe(sessionID, cwd);
      if (found === undefined) return undefined;
      const title = found.listed.title;
      return [...replayClaudeTranscript(found.path, cwd), ...(title !== undefined ? [{ kind: "sessionInfo" as const, title }] : [])];
    },
    rename(sessionID, cwd, title) {
      const found = describe(sessionID, cwd);
      const trimmed = title.trim();
      if (found === undefined || trimmed === "") return false;
      try {
        appendFileSync(found.path, `${JSON.stringify({ type: "custom-title", sessionId: sessionID, customTitle: trimmed, uuid: randomUUID(), timestamp: new Date().toISOString() })}\n`);
        return true;
      } catch {
        return false;
      }
    },
  };
}
