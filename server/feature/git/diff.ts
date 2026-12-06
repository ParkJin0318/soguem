import type { GitDiffLine } from "../../../shared/protocol/git.ts";

export interface HunkLine {
  id: number;
  kind: "context" | "added" | "removed";
  text: string;
  oldNumber?: number;
  newNumber?: number;
  noNewline: boolean;
}

export interface Hunk {
  id: number;
  oldStart: number;
  newStart: number;
  heading: string;
  lines: HunkLine[];
}

export interface ParsedDiff {
  binary: boolean;
  hunks: Hunk[];
  version: string;
  truncated: boolean;
  tooLong: boolean;
  size: number;
  header: DiffHeader;
  lossy: boolean;
  lineEndings?: { from: string; to: string };
  hiddenBidi: boolean;
}

export interface DiffHeader {
  oldMode?: string;
  newMode?: string;
  created: boolean;
  deleted: boolean;
  renamed: boolean;
}

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/;
const MAX_LINES = 20_000;
const MAX_LINE_CHARACTERS = 5_000;
const HIDDEN_BIDI = /[\u202A-\u202E]|[\u2066-\u2069]/;
const LINE_ENDINGS = /', (CRLF|CR|LF) will be replaced by (CRLF|CR|LF) the /;
export const SUBMODULE_MODE = "160000";

export function parseDiff(output: string, options: { lossy?: boolean; stderr?: string } = {}): ParsedDiff {
  const hunks: Hunk[] = [];
  let binary = false;
  let truncated = false;
  let tooLong = false;
  let hiddenBidi = false;
  const header: DiffHeader = { created: false, deleted: false, renamed: false };
  let id = 0;
  let current: Hunk | undefined;
  let old = 0;
  let next = 0;
  let count = 0;
  const body: string[] = [];
  for (const line of output.split("\n")) {
    const hunk = HUNK.exec(line);
    if (hunk !== null) {
      if (count >= MAX_LINES) {
        truncated = true;
        break;
      }
      old = Number(hunk[1]);
      next = Number(hunk[2]);
      current = { id: id++, oldStart: old, newStart: next, heading: hunk[3] ?? "", lines: [] };
      hunks.push(current);
      body.push(line);
      continue;
    }
    if (current === undefined) {
      readHeader(header, line);
      if (line.startsWith("Binary files ") || line.startsWith("GIT binary patch")) binary = true;
      continue;
    }
    const marker = line[0];
    if (marker === "\\") {
      const last = current.lines.at(-1);
      if (last !== undefined) last.noNewline = true;
      body.push(line);
      continue;
    }
    if (marker !== "+" && marker !== "-" && marker !== " ") continue;
    if (count >= MAX_LINES) {
      truncated = true;
      break;
    }
    const text = line.slice(1);
    if (text.length > MAX_LINE_CHARACTERS) tooLong = true;
    if (!hiddenBidi && HIDDEN_BIDI.test(text)) hiddenBidi = true;
    if (marker === "+") current.lines.push({ id: id++, kind: "added", text, newNumber: next++, noNewline: false });
    else if (marker === "-") current.lines.push({ id: id++, kind: "removed", text, oldNumber: old++, noNewline: false });
    else current.lines.push({ id: id++, kind: "context", text, oldNumber: old++, newNumber: next++, noNewline: false });
    count += 1;
    body.push(line);
  }
  const endings = options.stderr === undefined ? null : LINE_ENDINGS.exec(options.stderr);
  return {
    binary, hunks, version: Bun.hash(body.join("\n")).toString(36), truncated, tooLong, size: output.length, header,
    lossy: options.lossy === true, hiddenBidi,
    ...(endings !== null ? { lineEndings: { from: endings[1]!, to: endings[2]! } } : {}),
  };
}

function readHeader(header: DiffHeader, line: string): void {
  const mode = /^(old mode|new mode|new file mode|deleted file mode) (\d{6})$/.exec(line);
  if (mode !== null) {
    if (mode[1] === "old mode" || mode[1] === "deleted file mode") header.oldMode = mode[2]!;
    if (mode[1] === "new mode" || mode[1] === "new file mode") header.newMode = mode[2]!;
    if (mode[1] === "new file mode") header.created = true;
    if (mode[1] === "deleted file mode") header.deleted = true;
    return;
  }
  if (line.startsWith("rename from ") || line.startsWith("copy from ")) {
    header.renamed = true;
    return;
  }
  const index = /^index [0-9a-f]+\.\.[0-9a-f]+ (\d{6})$/.exec(line);
  if (index !== null) {
    header.oldMode ??= index[1]!;
    header.newMode ??= index[1]!;
  }
}

export function isSubmoduleDiff(diff: ParsedDiff): boolean {
  return diff.header.oldMode === SUBMODULE_MODE || diff.header.newMode === SUBMODULE_MODE;
}

export function submoduleCommits(diff: ParsedDiff): { before?: string; after?: string; dirty: boolean } {
  let before: string | undefined;
  let after: string | undefined;
  let dirty = false;
  for (const line of diff.hunks.flatMap((hunk) => hunk.lines)) {
    const match = /^Subproject commit ([0-9a-f]+)(-dirty)?$/.exec(line.text);
    if (match === null) continue;
    if (line.kind === "removed") before = match[1]!;
    else if (line.kind === "added") {
      after = match[1]!;
      if (match[2] !== undefined) dirty = true;
    }
  }
  return { ...(before !== undefined ? { before } : {}), ...(after !== undefined ? { after } : {}), dirty };
}

export function selectableLines(diff: ParsedDiff): number[] {
  return diff.hunks.flatMap((hunk) => hunk.lines.filter((line) => line.kind !== "context").map((line) => line.id));
}

export function diffLines(diff: ParsedDiff, included?: (id: number) => boolean): GitDiffLine[] {
  const rows: GitDiffLine[] = [];
  diff.hunks.forEach((hunk, index) => {
    rows.push({ id: hunk.id, kind: "gap", text: `@@ -${hunk.oldStart} +${hunk.newStart} @@${hunk.heading === "" ? "" : ` ${hunk.heading}`}`, hunk: index });
    for (const line of hunk.lines) {
      rows.push({
        id: line.id, kind: line.kind, text: line.text, hunk: index,
        ...(line.oldNumber !== undefined ? { oldNumber: line.oldNumber } : {}),
        ...(line.newNumber !== undefined ? { newNumber: line.newNumber } : {}),
        ...(included !== undefined && line.kind !== "context" ? { included: included(line.id) } : {}),
      });
    }
  });
  return rows;
}

function hunkHeader(oldStart: number, oldCount: number, newStart: number, newCount: number): string {
  const before = oldCount === 1 ? `${oldStart}` : `${oldStart},${oldCount}`;
  const after = newCount === 1 ? `${newStart}` : `${newStart},${newCount}`;
  return `@@ -${before} +${after} @@\n`;
}

type PatchMark = " " | "+" | "-";

function patchBody(
  diff: ParsedDiff, mark: (line: HunkLine) => PatchMark | null, starts: (hunk: Hunk) => { before: number; after: number },
): string {
  let patch = "";
  for (const hunk of diff.hunks) {
    let buffer = "";
    let beforeCount = 0;
    let afterCount = 0;
    let changed = false;
    for (const line of hunk.lines) {
      const head = mark(line);
      if (head === null) continue;
      buffer += `${head}${line.text}\n`;
      if (head !== "+") beforeCount += 1;
      if (head !== "-") afterCount += 1;
      if (head !== " ") changed = true;
      if (line.noNewline) buffer += "\\ No newline at end of file\n";
    }
    if (!changed) continue;
    const start = starts(hunk);
    patch += hunkHeader(start.before, beforeCount, start.after, afterCount) + buffer;
  }
  return patch;
}

export function formatPatch(path: string, isNew: boolean, diff: ParsedDiff, included: (id: number) => boolean): string | null {
  const patch = patchBody(diff, (line) => {
    if (line.kind === "context") return " ";
    if (included(line.id)) return line.kind === "added" ? "+" : "-";
    return isNew || line.kind === "added" ? null : " ";
  }, (hunk) => ({ before: hunk.oldStart, after: hunk.newStart }));
  if (patch === "") return null;
  return `--- ${isNew ? "/dev/null" : `a/${path}`}\n+++ b/${path}\n${patch}`;
}

export function formatDiscardPatch(path: string, diff: ParsedDiff, selected: (id: number) => boolean): string | null {
  const patch = patchBody(diff, (line) => {
    if (line.kind === "context") return " ";
    if (selected(line.id)) return line.kind === "added" ? "-" : "+";
    return line.kind === "removed" ? null : " ";
  }, (hunk) => ({ before: hunk.newStart, after: hunk.oldStart }));
  if (patch === "") return null;
  return `--- a/${path}\n+++ b/${path}\n${patch}`;
}
