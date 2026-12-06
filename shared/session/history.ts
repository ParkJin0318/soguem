import type { AgentKind } from "./agent-protocol.ts";

export interface SessionHistoryEntry {
  sessionID: string;
  title: string;
  cwd: string;
  agent: AgentKind;
  updatedAt?: string;
}

export interface SessionSearchHit {
  sessionID: string;
  title: string;
  cwd?: string;
  directoryLabel: string;
  modifiedAt: number;
  snippet?: string;
  agent?: AgentKind;
}

export interface SessionSearchResult {
  hits: SessionSearchHit[];
  partial?: boolean;
}

export function codeRewindContext(files: number): string {
  return `<system-reminder>\nThe user restored the working tree to its state from before an earlier message in this conversation. ${files} file${files === 1 ? "" : "s"} changed on disk since your last turn. Re-read files before editing them; do not assume your earlier edits are still present.\n</system-reminder>`;
}

export const REWIND_SCOPES = ["both", "conversation", "code"] as const;
export type RewindScope = (typeof REWIND_SCOPES)[number];

export interface RewindPoint {
  itemID: string;
  text: string;
  at?: number;
  code: boolean;
}

export interface RewindChange {
  path: string;
  status: "added" | "modified" | "deleted";
}

export interface RewindStat {
  insertions: number;
  deletions: number;
}

export interface RewindPreview {
  turns: number;
  changes?: RewindChange[];
  stat?: RewindStat;
  native: boolean;
}
