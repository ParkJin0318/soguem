import { Ansi, type AnsiSpan } from "./ansi.ts";
import type { ToolDiff, ToolInputFacts } from "./agent-protocol.ts";
import { jget, jobj, jstr, type JSONValue } from "./json-value.ts";
import { lastPathComponent, prefixCharacters } from "../strings.ts";
import { t } from "../i18n.ts";

export type DiffLineKind = "context" | "removed" | "added" | "gap";

export interface DiffLine {
  id: number;
  kind: DiffLineKind;
  text: string;
  oldNumber?: number;
  newNumber?: number;
}

export interface ToolOutput {
  lines: AnsiSpan[][];
  omitted: number;
}

type RawLine = readonly [DiffLineKind, string];

function title(name: string): string {
  if (!name.startsWith("mcp__")) return name;
  return name.slice(5).split("__").join(" · ");
}

const SUMMARY_KEYS = ["description", "command", "file_path", "path", "pattern", "query", "url", "skill", "title"] as const;

function summary(_name: string, input: JSONValue, facts?: ToolInputFacts): string | undefined {
  if (facts?.summary !== undefined && facts.summary !== "") return facts.summary;
  const object = jobj(input);
  if (object === undefined) return undefined;
  for (const key of SUMMARY_KEYS) {
    const value = object[key];
    if (typeof value !== "string" || value === "") continue;
    return key === "file_path" ? lastPathComponent(value) : value;
  }
  for (const key of Object.keys(object).sort()) {
    const candidate = object[key];
    if (typeof candidate === "string" && candidate !== "") return candidate;
  }
  return undefined;
}

function oneLine(name: string, input: JSONValue, facts?: ToolInputFacts): string {
  const text = summary(name, input, facts);
  if (text === undefined) return name;
  return `${name} — ${prefixCharacters(text, 80)}`;
}

function command(input: JSONValue, facts?: ToolInputFacts): string | undefined {
  return facts?.command ?? jstr(jget(input, "command"));
}

function filePath(input: JSONValue, facts?: ToolInputFacts): string | undefined {
  return facts?.path ?? jstr(jget(input, "file_path")) ?? jstr(jget(input, "path"));
}

function url(input: JSONValue, facts?: ToolInputFacts): string | undefined {
  return facts?.url ?? jstr(jget(input, "url"));
}

function diff(diffs: readonly ToolDiff[] | undefined, maxLines = 400): DiffLine[] | undefined {
  if (diffs === undefined || diffs.length === 0) return undefined;
  const lines: RawLine[] = [];
  for (const [offset, change] of diffs.entries()) {
    if (offset > 0) lines.push(["gap", ""]);
    lines.push(...(change.oldText === undefined
      ? splitLines(change.newText).map((line): RawLine => ["added", line])
      : lineDiff(change.oldText, change.newText)));
  }
  return number(lines, maxLines);
}

function number(lines: RawLine[], maxLines: number): DiffLine[] {
  const result = lines.slice(0, maxLines).map(([kind, text], id): DiffLine => ({ id, kind, text }));
  if (lines.length > maxLines) {
    result.push({ id: maxLines, kind: "gap", text: t("… {linesCount, plural, one {# more line} other {# more lines}}", { linesCount: lines.length - maxLines }) });
  }
  return result;
}

function splitLines(text: string): string[] {
  const lines = text.split("\n");
  if (lines.at(-1) === "") lines.pop();
  return lines;
}

function lineDiff(old: string, replacement: string): RawLine[] {
  const a = splitLines(old);
  const b = splitLines(replacement);
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head += 1;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail += 1;
  const context = 3;
  const prefix: RawLine[] = [];
  if (head > context) prefix.push(["gap", ""]);
  for (let index = Math.max(0, head - context); index < head; index += 1) prefix.push(["context", a[index]!]);
  const suffix: RawLine[] = [];
  for (let index = 0; index < Math.min(context, tail); index += 1) suffix.push(["context", a[a.length - tail + index]!]);
  if (tail > context) suffix.push(["gap", ""]);
  const middleA = a.slice(head, a.length - tail);
  const middleB = b.slice(head, b.length - tail);
  return [...prefix, ...lcs(middleA, middleB), ...suffix];
}

function lcs(a: string[], b: string[]): RawLine[] {
  if (a.length * b.length > 250_000) {
    return [...a.map((line): RawLine => ["removed", line]), ...b.map((line): RawLine => ["added", line])];
  }
  const width = b.length + 1;
  const table = new Int32Array((a.length + 1) * width);
  for (let i = a.length - 1; i >= 0; i -= 1) {
    for (let j = b.length - 1; j >= 0; j -= 1) {
      table[i * width + j] = a[i] === b[j]
        ? table[(i + 1) * width + j + 1]! + 1
        : Math.max(table[(i + 1) * width + j]!, table[i * width + j + 1]!);
    }
  }
  const result: RawLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      result.push(["context", a[i]!]);
      i += 1;
      j += 1;
    } else if (table[(i + 1) * width + j]! >= table[i * width + j + 1]!) {
      result.push(["removed", a[i]!]);
      i += 1;
    } else {
      result.push(["added", b[j]!]);
      j += 1;
    }
  }
  for (; i < a.length; i += 1) result.push(["removed", a[i]!]);
  for (; j < b.length; j += 1) result.push(["added", b[j]!]);
  return result;
}

function output(text: string, maxLines = 200): ToolOutput {
  const lines = Ansi.lines(text);
  if (lines.length <= maxLines) return { lines, omitted: 0 };
  return { lines: lines.slice(0, maxLines), omitted: lines.length - maxLines };
}

function outputTail(text: string, tailLines: number): ToolOutput {
  const lines = Ansi.lines(text);
  return { lines: lines.slice(-tailLines), omitted: Math.max(0, lines.length - tailLines) };
}

export const ToolPresentation = {
  title, summary, oneLine, command, filePath, url, diff, splitLines, output, outputTail,
};
