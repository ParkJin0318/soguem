import type { GitFileStatus } from "../../../shared/protocol/git.ts";
import { t } from "../../../shared/i18n.ts";

export interface StatusEntry {
  path: string;
  oldPath?: string;
  status: GitFileStatus;
  code: string;
  submodule: boolean;
  submoduleState?: SubmoduleState;
}

export interface SubmoduleState {
  commitChanged: boolean;
  modified: boolean;
  untracked: boolean;
}

export interface StatusSnapshot {
  oid?: string;
  branch?: string;
  upstream?: string;
  ahead?: number;
  behind?: number;
  entries: StatusEntry[];
}

const CHANGED = /^1 ([MADRCUTX?!.]{2}) (N\.\.\.|S[C.][M.][U.]) \d+ \d+ \d+ [a-f0-9]+ [a-f0-9]+ ([\s\S]*)$/;
const RENAMED = /^2 ([MADRCUTX?!.]{2}) (N\.\.\.|S[C.][M.][U.]) \d+ \d+ \d+ [a-f0-9]+ [a-f0-9]+ ([RC])\d+ ([\s\S]*)$/;
const UNMERGED = /^u ([DAU]{2}) (N\.\.\.|S[C.][M.][U.]) \d+ \d+ \d+ \d+ [a-f0-9]+ [a-f0-9]+ [a-f0-9]+ ([\s\S]*)$/;

const CONFLICT_CODES = new Set(["DD", "AU", "UD", "UA", "DU", "AA", "UU"]);

export function parseStatus(output: string): StatusSnapshot {
  const snapshot: StatusSnapshot = { entries: [] };
  const fields = output.split("\0");
  for (let index = 0; index < fields.length; index += 1) {
    const field = fields[index]!;
    if (field === "") continue;
    if (field.startsWith("# ")) {
      header(snapshot, field.slice(2));
      continue;
    }
    const entry = parseEntry(field, () => fields[++index]);
    if (entry === undefined) continue;
    if (entry.code === "AD") continue;
    snapshot.entries.push(entry);
  }
  return snapshot;
}

function header(snapshot: StatusSnapshot, value: string): void {
  const [key = "", ...rest] = value.split(" ");
  const text = rest.join(" ");
  switch (key) {
    case "branch.oid":
      if (text !== "(initial)") snapshot.oid = text;
      break;
    case "branch.head":
      if (text !== "(detached)") snapshot.branch = text;
      break;
    case "branch.upstream":
      snapshot.upstream = text;
      break;
    case "branch.ab": {
      const match = /^\+(\d+) -(\d+)$/.exec(text);
      if (match !== null) {
        snapshot.ahead = Number(match[1]);
        snapshot.behind = Number(match[2]);
      }
      break;
    }
  }
}

function parseEntry(field: string, next: () => string | undefined): StatusEntry | undefined {
  const kind = field[0];
  if (kind === "?") return { path: field.slice(2), status: "untracked", code: "??", submodule: false };
  if (kind === "1") {
    const match = CHANGED.exec(field);
    if (match === null) return undefined;
    return { path: match[3]!, status: ordinary(match[1]!), code: match[1]!, ...submodule(match[2]!) };
  }
  if (kind === "2") {
    const match = RENAMED.exec(field);
    const oldPath = next();
    if (match === null || oldPath === undefined) return undefined;
    return {
      path: match[4]!, oldPath, status: match[3] === "R" ? "renamed" : "copied", code: match[1]!, ...submodule(match[2]!),
    };
  }
  if (kind === "u") {
    const match = UNMERGED.exec(field);
    if (match === null) return undefined;
    return { path: match[3]!, status: "conflicted", code: match[1]!, ...submodule(match[2]!) };
  }
  return undefined;
}

function submodule(field: string): Pick<StatusEntry, "submodule" | "submoduleState"> {
  if (!field.startsWith("S")) return { submodule: false };
  return { submodule: true, submoduleState: { commitChanged: field[1] === "C", modified: field[2] === "M", untracked: field[3] === "U" } };
}

function ordinary(code: string): GitFileStatus {
  if (CONFLICT_CODES.has(code)) return "conflicted";
  if (code === ".A" || code === "A." || code === "AM") return "added";
  if (code === ".D" || code === "D.") return "deleted";
  return "modified";
}

export function statusLabel(status: GitFileStatus): string {
  switch (status) {
    case "modified": return t("Modified");
    case "added": return t("Added");
    case "deleted": return t("Deleted");
    case "renamed": return t("Renamed");
    case "copied": return t({ message: "Copied", context: "git" });
    case "untracked": return t("New");
    case "conflicted": return t("Conflicted");
  }
}

export function isNewFile(status: GitFileStatus): boolean {
  return status === "added" || status === "untracked";
}
