import type { DiffLine } from "./tool-presentation.ts";
import { t } from "../i18n.ts";

export type ChangedFileStatus = "modified" | "added" | "deleted" | "renamed" | "untracked";

export interface ChangedFile {
  path: string;
  oldPath?: string;
  status: ChangedFileStatus;
  added: number;
  removed: number;
  isBinary: boolean;
}

export interface DiffSection {
  file: ChangedFile;
  raw: string;
}

function unquote(path: string): string {
  if (!path.startsWith("\"") || !path.endsWith("\"")) return path;
  const inner = path.slice(1, -1);
  const bytes: number[] = [];
  for (let index = 0; index < inner.length; index += 1) {
    const character = inner[index]!;
    if (character !== "\\") {
      bytes.push(...Buffer.from(character, "utf8"));
      continue;
    }
    const next = inner[index + 1] ?? "";
    const octal = /^[0-7]{3}/.exec(inner.slice(index + 1));
    if (octal !== null) {
      bytes.push(Number.parseInt(octal[0], 8));
      index += 3;
    } else {
      const simple: Record<string, string> = { n: "\n", t: "\t", "\\": "\\", "\"": "\"" };
      bytes.push(...Buffer.from(simple[next] ?? next, "utf8"));
      index += 1;
    }
  }
  return Buffer.from(bytes).toString("utf8");
}

function stripPrefix(path: string): string {
  const plain = unquote(path);
  return plain.startsWith("a/") || plain.startsWith("b/") ? plain.slice(2) : plain;
}

function sections(output: string): DiffSection[] {
  const result: DiffSection[] = [];
  const starts: number[] = [];
  let from = 0;
  for (;;) {
    const at = output.startsWith("diff --git ", from) ? from : output.indexOf("\ndiff --git ", from);
    if (at === -1) break;
    const start = output.startsWith("diff --git ", at) ? at : at + 1;
    starts.push(start);
    from = start + 1;
  }
  for (const [index, start] of starts.entries()) {
    const raw = output.slice(start, starts[index + 1] ?? output.length);
    const file = fileOf(raw);
    if (file !== undefined) result.push({ file, raw });
  }
  return result;
}

function fileOf(raw: string): ChangedFile | undefined {
  const headerEnd = raw.indexOf("\n@@");
  const header = (headerEnd === -1 ? raw : raw.slice(0, headerEnd)).split("\n");
  let path: string | undefined;
  let oldPath: string | undefined;
  let status: ChangedFileStatus = "modified";
  let isBinary = false;
  for (const line of header) {
    if (line.startsWith("+++ ")) {
      if (line !== "+++ /dev/null") path = stripPrefix(line.slice(4));
    } else if (line.startsWith("--- ")) {
      if (line !== "--- /dev/null") oldPath = stripPrefix(line.slice(4));
    } else if (line.startsWith("new file mode")) {
      status = "added";
    } else if (line.startsWith("deleted file mode")) {
      status = "deleted";
    } else if (line.startsWith("rename from ")) {
      status = "renamed";
      oldPath = unquote(line.slice("rename from ".length));
    } else if (line.startsWith("rename to ")) {
      path = unquote(line.slice("rename to ".length));
    } else if (line.startsWith("Binary files ") || line.startsWith("GIT binary patch")) {
      isBinary = true;
    }
  }
  if (path === undefined && oldPath === undefined) {
    const match = /^diff --git (?:"?a\/(.+?)"?) (?:"?b\/(.+?)"?)$/.exec(header[0] ?? "");
    if (match === null) return undefined;
    path = match[2];
  }
  const resolved = path ?? oldPath;
  if (resolved === undefined) return undefined;
  let added = 0;
  let removed = 0;
  if (headerEnd !== -1) {
    for (const line of raw.slice(headerEnd + 1).split("\n")) {
      if (line.startsWith("+")) added += 1;
      else if (line.startsWith("-")) removed += 1;
    }
  }
  return {
    path: resolved, status, added, removed, isBinary,
    ...(status === "renamed" && oldPath !== undefined && oldPath !== resolved ? { oldPath } : {}),
  };
}

const HUNK = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

function lines(raw: string, maxLines = 4000): DiffLine[] {
  const result: DiffLine[] = [];
  let old = 0;
  let next = 0;
  let inHunk = false;
  for (const line of raw.split("\n")) {
    const hunk = HUNK.exec(line);
    if (hunk !== null) {
      if (inHunk) result.push({ id: result.length, kind: "gap", text: "" });
      old = Number(hunk[1]);
      next = Number(hunk[2]);
      inHunk = true;
      continue;
    }
    if (!inHunk) continue;
    if (result.length >= maxLines) {
      result.push({ id: result.length, kind: "gap", text: t("… more") });
      return result;
    }
    const marker = line.slice(0, 1);
    const text = line.slice(1);
    if (marker === "+") {
      result.push({ id: result.length, kind: "added", text, newNumber: next });
      next += 1;
    } else if (marker === "-") {
      result.push({ id: result.length, kind: "removed", text, oldNumber: old });
      old += 1;
    } else if (marker === " ") {
      result.push({ id: result.length, kind: "context", text, oldNumber: old, newNumber: next });
      old += 1;
      next += 1;
    }
  }
  return result;
}

function linesOfNewFile(content: string, maxLines = 4000): DiffLine[] {
  const all = content.split("\n");
  if (all.at(-1) === "") all.pop();
  const result = all.slice(0, maxLines).map((text, index): DiffLine => ({ id: index, kind: "added", text, newNumber: index + 1 }));
  if (all.length > maxLines) result.push({ id: maxLines, kind: "gap", text: t("… {allCount, plural, one {# more line} other {# more lines}}", { allCount: all.length - maxLines }) });
  return result;
}

function statusLabel(status: ChangedFileStatus): string {
  switch (status) {
    case "modified": return t("Modified");
    case "added": return t("Added");
    case "deleted": return t("Deleted");
    case "renamed": return t("Renamed");
    case "untracked": return t("New file");
  }
}

function sorted(files: ChangedFile[]): ChangedFile[] {
  return [...files].sort((lhs, rhs) => (lhs.path < rhs.path ? -1 : lhs.path > rhs.path ? 1 : 0));
}

export const SessionChangesParser = { sections, lines, linesOfNewFile, sorted, unquote, statusLabel };

export interface ReviewComment {
  id: string;
  path: string;
  line?: number;
  side?: ReviewSide;
  lineText: string;
  text: string;
}

export type ReviewSide = "old" | "new";

export function reviewAnchor(line: DiffLine): { side: ReviewSide; line?: number } {
  const side: ReviewSide = line.kind === "removed" ? "old" : "new";
  const number = side === "old" ? line.oldNumber : line.newNumber;
  return { side, ...(number !== undefined ? { line: number } : {}) };
}

export function reviewAnchorKey(anchor: { side?: ReviewSide; line?: number }): string {
  return `${anchor.side ?? "new"}:${anchor.line ?? ""}`;
}

export function reviewWhere(comment: { path: string; line?: number; side?: ReviewSide }): string {
  if (comment.line === undefined) return comment.path;
  return comment.side === "old" ? t("{path}:{line} (deleted line)", { path: comment.path, line: comment.line }) : `${comment.path}:${comment.line}`;
}

export type ChangesScope = "base" | "uncommitted" | `commit:${string}`;

export function isChangesScope(value: string): value is ChangesScope {
  return value === "base" || value === "uncommitted" || /^commit:[0-9a-f]{7,40}$/.test(value);
}

export interface ChangesScopeOption {
  value: ChangesScope;
  label: string;
}

export interface SessionChangesState {
  available: boolean;
  files: ChangedFile[];
  added: number;
  removed: number;
  stamp: string;
  comments: ReviewComment[];
  scope?: ChangesScope;
  scopeOptions?: ChangesScopeOption[];
  uncommitted?: number;
  branch?: string;
}

export interface SessionFile {
  path: string;
  content: string;
  truncated: boolean;
  isBinary: boolean;
  stamp?: string;
}

export interface FileTreeNode {
  name: string;
  path: string;
  kind: "file" | "directory";
  children?: FileTreeNode[];
}

export interface SessionFileTree {
  nodes: FileTreeNode[];
  truncated: boolean;
}

export type SessionFileSaveReply = { stamp: string } | { conflict: true };

export function fileTree(paths: readonly string[]): FileTreeNode[] {
  const root: FileTreeNode = { name: "", path: "", kind: "directory", children: [] };
  for (const path of paths) {
    const parts = path.split("/").filter((part) => part !== "");
    let node = root;
    parts.forEach((part, index) => {
      const isFile = index === parts.length - 1;
      const childPath = parts.slice(0, index + 1).join("/");
      node.children ??= [];
      let child = node.children.find((candidate) => candidate.name === part && candidate.kind === (isFile ? "file" : "directory"));
      if (child === undefined) {
        child = { name: part, path: childPath, kind: isFile ? "file" : "directory", ...(isFile ? {} : { children: [] }) };
        node.children.push(child);
      }
      node = child;
    });
  }
  const sort = (nodes: FileTreeNode[]): FileTreeNode[] => nodes
    .sort((a, b) => (a.kind === b.kind ? (a.name < b.name ? -1 : a.name > b.name ? 1 : 0) : a.kind === "directory" ? -1 : 1))
    .map((node) => (node.children === undefined ? node : { ...node, children: sort(node.children) }));
  return sort(root.children ?? []);
}
