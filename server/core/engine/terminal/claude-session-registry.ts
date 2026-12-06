import { readdirSync, readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { z } from "zod";
import { processStart as realProcessStart } from "./process-info.ts";
import { t } from "../../../../shared/i18n.ts";
import { CLAUDE_SESSION_STATUSES, type ClaudeSessionStatus, type ClaudeSessionRecord, newClaudeSessionRecord, type ClaudeSessionOrigin, type ClaudeSessionRow, type ClaudeSessionGroup, type ClaudeSessionAction, type ClaudeSessionCloseAction } from "../../../../shared/session/claude-sessions.ts";

const INT32_MIN = -(2 ** 31);
const INT32_MAX = 2 ** 31 - 1;

const wireSchema = z.object({
  pid: z.number().int().min(INT32_MIN).max(INT32_MAX),
  sessionId: z.string(),
  cwd: z.string().nullish(),
  name: z.string().nullish(),
  status: z.string().nullish(),
  entrypoint: z.string().nullish(),
  version: z.string().nullish(),
  startedAt: z.number().nullish(),
  procStart: z.string().nullish(),
});

const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const PROC_START = /^(?:sun|mon|tue|wed|thu|fri|sat) ([a-z]{3}) (\d{1,2}) (\d{1,2}):(\d{1,2}):(\d{1,2}) (\d{4})$/i;

function strictInt32(text: string): number | undefined {
  if (!/^[+-]?\d+$/.test(text)) return undefined;
  const value = Number(text);
  return value >= INT32_MIN && value <= INT32_MAX ? value : undefined;
}

export const ClaudeSessionRegistry = {
  directory(home: string): string {
    return join(home, ".claude/sessions");
  },

  isRecordFile(fileName: string): boolean {
    if (!fileName.endsWith(".json")) return false;
    return strictInt32(fileName.slice(0, -".json".length)) !== undefined;
  },

  parse(data: string | Uint8Array): ClaudeSessionRecord | undefined {
    let json: unknown;
    try {
      json = JSON.parse(typeof data === "string" ? data : new TextDecoder("utf-8", { fatal: true }).decode(data));
    } catch {
      return undefined;
    }
    const wire = wireSchema.safeParse(json);
    if (!wire.success) return undefined;
    const row = wire.data;
    return newClaudeSessionRecord({
      pid: row.pid,
      sessionID: row.sessionId,
      cwd: row.cwd ?? "",
      name: row.name ?? undefined,
      status: (CLAUDE_SESSION_STATUSES as readonly string[]).includes(row.status ?? "")
        ? (row.status as ClaudeSessionStatus) : undefined,
      entrypoint: row.entrypoint ?? undefined,
      version: row.version ?? undefined,
      startedAt: row.startedAt ?? undefined,
      procStart: row.procStart ?? undefined,
    });
  },

  parseProcStart(text: string): number | undefined {
    const collapsed = text.split(" ").filter((part) => part !== "").join(" ");
    const match = PROC_START.exec(collapsed);
    if (!match) return undefined;
    const month = MONTHS.indexOf(match[1]!.toLowerCase());
    const [day, hour, minute, second, year] = match.slice(2).map(Number) as [number, number, number, number, number];
    if (month < 0 || hour > 23 || minute > 59 || second > 59) return undefined;
    const date = new Date(Date.UTC(year, month, day, hour, minute, second));
    if (date.getUTCFullYear() !== year || date.getUTCMonth() !== month || date.getUTCDate() !== day) return undefined;
    return date.getTime();
  },

  isLive(record: ClaudeSessionRecord, processStart: number | undefined): boolean {
    if (processStart === undefined) return false;
    const procStart = record.procStart === undefined ? undefined : ClaudeSessionRegistry.parseProcStart(record.procStart);
    if (procStart !== undefined) {
      return Math.abs(procStart - processStart) <= 2000;
    }
    if (record.startedAt !== undefined) {
      const delta = record.startedAt - processStart;
      return delta >= -2000 && delta <= 30_000;
    }
    return true;
  },

  liveRecords(
    home: string,
    processStart: (pid: number) => number | undefined = realProcessStart,
    readFile: (path: string) => string = (path) => readFileSync(path, "utf8"),
  ): ClaudeSessionRecord[] {
    const folder = ClaudeSessionRegistry.directory(home);
    let names: string[];
    try {
      names = readdirSync(folder);
    } catch {
      return [];
    }
    const records: ClaudeSessionRecord[] = [];
    for (const name of names) {
      if (!ClaudeSessionRegistry.isRecordFile(name)) continue;
      let data: string;
      try {
        data = readFile(join(folder, name));
      } catch {
        continue;
      }
      const record = ClaudeSessionRegistry.parse(data);
      if (record && ClaudeSessionRegistry.isLive(record, processStart(record.pid))) records.push(record);
    }
    return records;
  },
} as const;

export interface ClassifyInput {
  records: readonly ClaudeSessionRecord[];
  appPID: number;
  ppidByPID: ReadonlyMap<number, number>;
  home: string;
  livePIDs?: ReadonlySet<number>;
}

function lastPathComponent(path: string): string {
  const name = basename(path === "" ? process.cwd() : path);
  return name === "" ? "/" : name;
}

export const ClaudeSessionSoguem = {
  groupOrder: ["tabOwned", "external", "appHeadless"] as readonly ClaudeSessionOrigin[],

  visibleRows(groups: readonly ClaudeSessionGroup[]): ClaudeSessionRow[] {
    return groups.filter((group) => group.origin !== "appHeadless").flatMap((group) => group.rows);
  },

  classify(input: ClassifyInput): ClaudeSessionGroup[] {
    const byOrigin = new Map<ClaudeSessionOrigin, ClaudeSessionRow[]>();
    for (const record of input.records) {
      const parent = input.ppidByPID.get(record.pid);
      let origin: ClaudeSessionOrigin;
      if (input.livePIDs?.has(record.pid)) {
        origin = "tabOwned";
      } else if (parent === input.appPID || record.entrypoint === "sdk-cli") {
        origin = "appHeadless";
      } else {
        origin = "external";
      }
      const row: ClaudeSessionRow = {
        record, origin,
        displayName: ClaudeSessionSoguem.displayName(record),
        directoryLabel: ClaudeSessionSoguem.directoryLabel(record.cwd, input.home),
      };
      const rows = byOrigin.get(origin) ?? [];
      rows.push(row);
      byOrigin.set(origin, rows);
    }
    return ClaudeSessionSoguem.groupOrder.flatMap((origin) => {
      const rows = byOrigin.get(origin);
      if (!rows || rows.length === 0) return [];
      const started = (row: ClaudeSessionRow) => row.record.startedAt ?? Number.NEGATIVE_INFINITY;
      return [{ origin, rows: [...rows].sort((a, b) => (started(a) > started(b) ? -1 : started(b) > started(a) ? 1 : 0)) }];
    });
  },

  displayName(record: ClaudeSessionRecord): string {
    if (record.name !== undefined && record.name !== "") return record.name;
    const folder = lastPathComponent(record.cwd);
    return folder === "" ? `claude ${record.pid}` : folder;
  },

  directoryLabel(path: string, home: string): string {
    if (path === "") return "";
    if (path === home) return "~";
    if (path.startsWith(`${home}/`)) return `~${path.slice(home.length)}`;
    return path;
  },
} as const;

export function primaryAction(row: ClaudeSessionRow): ClaudeSessionAction {
  switch (row.origin) {
    case "tabOwned": return { type: "showTabSession" };
    case "external": return { type: "handoff" };
    case "appHeadless": return { type: "none" };
  }
}

export function closeAction(row: ClaudeSessionRow): ClaudeSessionCloseAction {
  switch (row.origin) {
    case "tabOwned": return { type: "closeTabSession" };
    case "external":
    case "appHeadless":
      return { type: "signalProcess" };
  }
}

export function handoffConfirmation(row: ClaudeSessionRow): string | undefined {
  if (primaryAction(row).type !== "handoff") return undefined;
  return t("This brings the session into the app. The original session ({displayName}) will end.", { displayName: row.displayName });
}

export function closeConfirmation(row: ClaudeSessionRow): string | undefined {
  switch (row.origin) {
    case "tabOwned": return undefined;
    case "external": return t("This ends the session. The original Terminal window goes back to a prompt.");
    case "appHeadless": return t("The app is running this. Ending it makes that run fail.");
  }
}
