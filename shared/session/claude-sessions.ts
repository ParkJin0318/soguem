import { t } from "../i18n.ts";

export const CLAUDE_SESSION_STATUSES = ["busy", "idle"] as const;

export type ClaudeSessionStatus = (typeof CLAUDE_SESSION_STATUSES)[number];

export interface ClaudeSessionRecord {
  pid: number;
  sessionID: string;
  cwd: string;
  name?: string;
  status?: ClaudeSessionStatus;
  entrypoint?: string;
  version?: string;
  startedAt?: number;
  procStart?: string;
}

export function newClaudeSessionRecord(init: ClaudeSessionRecord): ClaudeSessionRecord {
  const record: ClaudeSessionRecord = { pid: init.pid, sessionID: init.sessionID, cwd: init.cwd };
  if (init.name !== undefined) record.name = init.name;
  if (init.status !== undefined) record.status = init.status;
  if (init.entrypoint !== undefined) record.entrypoint = init.entrypoint;
  if (init.version !== undefined) record.version = init.version;
  if (init.startedAt !== undefined) record.startedAt = init.startedAt;
  if (init.procStart !== undefined) record.procStart = init.procStart;
  return record;
}

export const CLAUDE_SESSION_ORIGINS = [
  "tabOwned",
  "external",
  "appHeadless",
] as const;

export type ClaudeSessionOrigin = (typeof CLAUDE_SESSION_ORIGINS)[number];

export function originDisplayName(origin: ClaudeSessionOrigin): string {
  return {
    tabOwned: t("Opened in this tab"),
    external: t("External sessions"),
    appHeadless: t("Run by the app"),
  }[origin];
}

export interface ClaudeSessionRow {
  record: ClaudeSessionRecord;
  origin: ClaudeSessionOrigin;
  displayName: string;
  directoryLabel: string;
}

export interface ClaudeSessionGroup {
  origin: ClaudeSessionOrigin;
  rows: ClaudeSessionRow[];
}

export type ClaudeSessionAction =
  | { type: "showTabSession" }
  | { type: "handoff" }
  | { type: "none" };

export type ClaudeSessionCloseAction =
  | { type: "closeTabSession" }
  | { type: "signalProcess" };
