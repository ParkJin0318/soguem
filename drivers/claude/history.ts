import { closeSync, fstatSync, openSync, readdirSync, readFileSync, readSync, statSync } from "node:fs";
import { join } from "node:path";
import type { SessionHistoryEntry, SessionSearchHit, SessionSearchResult } from "../../shared/session/history.ts";
import { jarr, jbool, jget, jstr, parseJSON, type JSONValue } from "../../shared/session/json-value.ts";
import { lastPathComponent, prefixCharacters, splitOmittingEmpty, trimWhitespacesAndNewlines } from "../../shared/strings.ts";

interface Candidate {
  path: string;
  sessionID: string;
  directory: string;
  modifiedAt: number;
  size: number;
}

const DEFAULT_MAX_FILES = 400;
const DEFAULT_MAX_BYTES = 8 * 1024 * 1024;
const DEFAULT_BUDGET_MS = 1_500;
const CWD_FIELD = /"cwd":("(?:[^"\\]|\\.)*")/;
const SNIPPET_BEFORE = 30;
const SNIPPET_AFTER = 70;
const MAX_PROBES = 40;

export function projectDirectoryName(cwd: string): string {
  return [...cwd].map((scalar) => (/^[A-Za-z0-9]$/.test(scalar) ? scalar : "-")).join("");
}

function promptLine(content: JSONValue | undefined): string | undefined {
  const texts = typeof content === "string"
    ? [content]
    : (jarr(content) ?? []).flatMap((block) => {
      const text = jstr(jget(block, "type")) === "text" ? jstr(jget(block, "text")) : undefined;
      return text === undefined ? [] : [text];
    });
  for (const text of texts) {
    const trimmed = trimWhitespacesAndNewlines(text);
    if (trimmed !== "" && !trimmed.startsWith("<")) return prefixCharacters(splitOmittingEmpty(trimmed, "\n")[0] ?? "", 80);
  }
  return undefined;
}

export function titleOfFile(path: string): string | undefined {
  let descriptor: number;
  try {
    descriptor = openSync(path, "r");
  } catch {
    return undefined;
  }
  try {
    const window = 256 * 1024;
    const size = fstatSync(descriptor).size;
    const head = Buffer.alloc(Math.min(window, size));
    const headRead = readSync(descriptor, head, 0, head.length, 0);
    let tail = Buffer.alloc(0);
    if (size > window) {
      tail = Buffer.alloc(window);
      const tailRead = readSync(descriptor, tail, 0, window, size - window);
      tail = tail.subarray(0, tailRead);
    }
    let customTitle: string | undefined;
    let aiTitle: string | undefined;
    let firstPrompt: string | undefined;
    for (const line of splitOmittingEmpty(`${head.subarray(0, headRead).toString("utf8")}\n${tail.toString("utf8")}`, "\n")) {
      if (!line.includes(`"ai-title"`) && !line.includes(`"custom-title"`) && !(firstPrompt === undefined && line.includes(`"type":"user"`))) continue;
      const json = parseJSON(line);
      if (json === undefined) continue;
      const type = jstr(jget(json, "type"));
      const value = jstr(jget(json, "aiTitle"));
      const custom = jstr(jget(json, "customTitle"));
      const text = promptLine(jget(json, "message", "content"));
      if (type === "custom-title" && custom !== undefined && custom !== "") customTitle = custom;
      else if (type === "ai-title" && value !== undefined && value !== "") aiTitle = value;
      else if (firstPrompt === undefined && type === "user" && jbool(jget(json, "isMeta")) !== true
        && jbool(jget(json, "isSidechain")) !== true && text !== undefined) {
        firstPrompt = text;
      }
    }
    return customTitle ?? aiTitle ?? firstPrompt;
  } catch {
    return undefined;
  } finally {
    closeSync(descriptor);
  }
}

function cwdOfFile(path: string): string | undefined {
  let descriptor: number;
  try {
    descriptor = openSync(path, "r");
  } catch {
    return undefined;
  }
  try {
    const head = Buffer.alloc(32 * 1024);
    const read = readSync(descriptor, head, 0, head.length, 0);
    const match = CWD_FIELD.exec(head.subarray(0, read).toString("utf8"));
    if (match === null) return undefined;
    const value = parseJSON(match[1]!);
    return typeof value === "string" && value !== "" ? value : undefined;
  } catch {
    return undefined;
  } finally {
    closeSync(descriptor);
  }
}

function spokenText(line: string): string | undefined {
  if (!line.includes(`"type":"user"`) && !line.includes(`"type":"assistant"`)) return undefined;
  const json = parseJSON(line);
  const type = jstr(jget(json, "type"));
  if (type !== "user" && type !== "assistant") return undefined;
  const content = jget(json, "message", "content");
  if (typeof content === "string") return content;
  const texts = (jarr(content) ?? []).flatMap((block) => {
    const text = jstr(jget(block, "type")) === "text" ? jstr(jget(block, "text")) : undefined;
    return text === undefined ? [] : [text];
  });
  return texts.length === 0 ? undefined : texts.join("\n");
}

function snippetAround(text: string, at: number, length: number): string {
  const start = Math.max(0, at - SNIPPET_BEFORE);
  const end = Math.min(text.length, at + length + SNIPPET_AFTER);
  const body = text.slice(start, end).replace(/\s+/g, " ").trim();
  return `${start > 0 ? "…" : ""}${body}${end < text.length ? "…" : ""}`;
}

function snippetInBody(body: string, query: string): string | undefined {
  const lowered = body.toLowerCase();
  let offset = 0;
  let probes = 0;
  while (probes < MAX_PROBES) {
    const hit = lowered.indexOf(query, offset);
    if (hit === -1) return undefined;
    probes += 1;
    const lineStart = body.lastIndexOf("\n", hit) + 1;
    const lineEnd = body.indexOf("\n", hit);
    const line = body.slice(lineStart, lineEnd === -1 ? body.length : lineEnd);
    const spoken = spokenText(line);
    if (spoken !== undefined) {
      const at = spoken.toLowerCase().indexOf(query);
      if (at !== -1) return snippetAround(spoken, at, query.length);
    }
    offset = lineEnd === -1 ? body.length : lineEnd + 1;
    if (offset >= body.length) return undefined;
  }
  return undefined;
}

function candidates(projectsRoot: string): Candidate[] {
  let directories: string[];
  try {
    directories = readdirSync(projectsRoot);
  } catch {
    return [];
  }
  const result: Candidate[] = [];
  for (const directory of directories) {
    if (directory.startsWith(".")) continue;
    let files: string[];
    try {
      files = readdirSync(join(projectsRoot, directory));
    } catch {
      continue;
    }
    for (const name of files) {
      if (name.startsWith(".") || !name.endsWith(".jsonl")) continue;
      const path = join(projectsRoot, directory, name);
      try {
        const stats = statSync(path);
        if (!stats.isFile()) continue;
        result.push({ path, sessionID: name.slice(0, -".jsonl".length), directory, modifiedAt: stats.mtimeMs, size: stats.size });
      } catch {
      }
    }
  }
  return result.sort((lhs, rhs) => rhs.modifiedAt - lhs.modifiedAt);
}

export async function searchClaudeSessions(
  rawQuery: string,
  options: { home: string; limit: number; projectsRoot?: string },
): Promise<SessionSearchResult> {
  const root = options.projectsRoot ?? join(options.home, ".claude", "projects");
  const query = rawQuery.trim().toLowerCase();
  const list = candidates(root);
  const hits: SessionSearchHit[] = [];
  const started = Date.now();
  let partial = false;
  let scanned = 0;

  for (const candidate of list) {
    if (hits.length >= options.limit) break;
    if (scanned >= DEFAULT_MAX_FILES || (query !== "" && Date.now() - started > DEFAULT_BUDGET_MS)) {
      partial = true;
      break;
    }
    scanned += 1;
    const title = titleOfFile(candidate.path);
    if (title === undefined) continue;
    const cwd = cwdOfFile(candidate.path);
    const directoryLabel = cwd !== undefined ? lastPathComponent(cwd) : candidate.directory;
    if (query === "") {
      hits.push({
        sessionID: candidate.sessionID, title, directoryLabel, modifiedAt: candidate.modifiedAt, agent: "claude",
        ...(cwd !== undefined ? { cwd } : {}),
      });
      continue;
    }
    if (title.toLowerCase().includes(query) || directoryLabel.toLowerCase().includes(query)) {
      hits.push({
        sessionID: candidate.sessionID, title, directoryLabel, modifiedAt: candidate.modifiedAt, agent: "claude",
        ...(cwd !== undefined ? { cwd } : {}),
      });
      continue;
    }
    if (candidate.size > DEFAULT_MAX_BYTES) continue;
    let body: string;
    try {
      body = readFileSync(candidate.path, "utf8");
    } catch {
      continue;
    }
    const snippet = snippetInBody(body, query);
    if (snippet !== undefined) {
      hits.push({
        sessionID: candidate.sessionID, title, directoryLabel, modifiedAt: candidate.modifiedAt, snippet, agent: "claude",
        ...(cwd !== undefined ? { cwd } : {}),
      });
    }
    if (scanned % 16 === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  return { hits, ...(partial ? { partial: true } : {}) };
}

export function latestClaudeSessionIn(
  cwd: string,
  options: { home: string; excluding: ReadonlySet<string>; projectsRoot?: string },
): SessionHistoryEntry | undefined {
  const root = options.projectsRoot ?? join(options.home, ".claude", "projects");
  const directory = join(root, projectDirectoryName(cwd));
  let files: string[];
  try {
    files = readdirSync(directory);
  } catch {
    return undefined;
  }
  const entries: { sessionID: string; path: string; modifiedAt: number }[] = [];
  for (const name of files) {
    if (name.startsWith(".") || !name.endsWith(".jsonl")) continue;
    const sessionID = name.slice(0, -".jsonl".length);
    if (options.excluding.has(sessionID)) continue;
    const path = join(directory, name);
    try {
      const stats = statSync(path);
      if (stats.isFile()) entries.push({ sessionID, path, modifiedAt: stats.mtimeMs });
    } catch {
    }
  }
  entries.sort((lhs, rhs) => rhs.modifiedAt - lhs.modifiedAt);
  for (const entry of entries) {
    const title = titleOfFile(entry.path);
    if (title === undefined) continue;
    return {
      sessionID: entry.sessionID, title, cwd, agent: "claude",
      updatedAt: new Date(entry.modifiedAt).toISOString(),
    };
  }
  return undefined;
}
