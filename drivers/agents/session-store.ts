import type { SessionUpdate } from "../../shared/session/agent-protocol.ts";
import type { ListedSession } from "../connection/connection.ts";

export interface SessionStore {
  list(cwd: string, limit?: number): ListedSession[];
  info(sessionID: string, cwd: string): ListedSession | undefined;
  read(sessionID: string, cwd: string): SessionUpdate[] | undefined;
  rename(sessionID: string, cwd: string, title: string): boolean;
}
