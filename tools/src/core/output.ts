import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { UsageError } from "./errors.ts";
import { PROCESS_IO, type CliIO } from "./io.ts";
import { spoolDir } from "./paths.ts";

export type Format = "compact" | "json" | "md";

export interface OutputOptions {
  format: Format;
  fields?: string[];
  limit?: number;
  spoolThreshold: number;
  quiet: boolean;
  io: CliIO;
}

export const DEFAULT_OUTPUT: OutputOptions = {
  format: "compact",
  spoolThreshold: 800,
  quiet: false,
  io: PROCESS_IO,
};

export interface Renderable<T> {
  label: string;
  data: T;
  compact: (data: T) => string;
  md?: (data: T) => string;
  summary?: (data: T) => string;
  whole?: boolean;
  hint?: string;
}

export const SPOOL_HINTS = {
  part: "필요한 부분만 Read 하세요.",
  whole: "원천 문서라 잘라 읽지 않는다 — 이 파일을 처음부터 끝까지 Read 한다.",
} as const;

export function resolveFormat(raw: string | undefined, cmd?: { flags?: { name: string }[] }): Format {
  if (cmd?.flags?.some((f) => f.name === "format")) return DEFAULT_OUTPUT.format;
  const format = (raw ?? DEFAULT_OUTPUT.format) as Format;
  if (!["compact", "json", "md"].includes(format)) {
    throw new UsageError(`알 수 없는 --format: ${format}`, "compact, json, md 중 하나입니다.");
  }
  return format;
}

export function fieldsAlreadyApplied(opts: OutputOptions): OutputOptions {
  return { ...opts, fields: undefined };
}

export function emit<T>(r: Renderable<T>, opts: OutputOptions): void {
  const text = render(r, opts);
  const lines = text === "" ? 0 : text.split("\n").length;

  if (opts.spoolThreshold > 0 && lines > opts.spoolThreshold) {
    const path = spool(r.label, text, opts.format);
    const summary = r.summary?.(r.data) ?? `${lines}줄`;
    write(opts.io, `${summary}\n출력이 커서 파일로 저장했습니다 (${lines}줄): ${path}\n${r.hint ?? (r.whole === true ? SPOOL_HINTS.whole : SPOOL_HINTS.part)}`);
    return;
  }
  write(opts.io, text);
}

function render<T>(r: Renderable<T>, opts: OutputOptions): string {
  switch (opts.format) {
    case "json":
      return JSON.stringify(applyFields(r.data, opts.fields), null, 2);
    case "md":
      return (r.md ?? r.compact)(r.data);
    case "compact":
      return r.compact(r.data);
  }
}

function write(io: CliIO, text: string): void {
  io.stdout(text.endsWith("\n") ? text : `${text}\n`);
}

export function note(message: string, opts: OutputOptions): void {
  if (!opts.quiet) opts.io.stderr(`${message}\n`);
}

let spooled = 0;

export function spoolName(label: string, ext: string, at: Date = new Date(), pid: number = process.pid): string {
  spooled += 1;
  const stamp = at.toISOString().replace(/[:.]/g, "-").slice(0, 23);
  return `${label}-${stamp}-${pid}-${spooled}.${ext}`;
}

function spool(label: string, text: string, format: Format): string {
  const ext = format === "json" ? "json" : "md";
  const path = join(spoolDir(), spoolName(label, ext));
  writeFileSync(path, text.endsWith("\n") ? text : `${text}\n`, { mode: 0o600 });
  return path;
}

export function applyFields<T>(data: T, fields?: string[]): unknown {
  if (!fields || fields.length === 0) return data;
  if (Array.isArray(data)) return data.map((item) => pick(item, fields));
  return pick(data, fields);
}

function pick(obj: unknown, fields: string[]): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const field of fields) {
    const value = getPath(obj, field);
    if (value !== undefined) out[field] = value;
  }
  return out;
}

export function getPath(obj: unknown, path: string): unknown {
  let cur: unknown = obj;
  for (const key of path.split(".")) {
    if (cur === null || cur === undefined) return undefined;
    cur = (cur as Record<string, unknown>)[key];
  }
  return cur;
}

export function renderTable(rows: Record<string, unknown>[], columns?: string[], maxWidth = 60): string {
  if (rows.length === 0) return "(결과 없음)";
  const cols = columns ?? [...new Set(rows.flatMap((r) => Object.keys(r)))];
  const cells = rows.map((row) => cols.map((c) => truncate(toCell(row[c]), maxWidth)));
  const widths = cols.map((col, i) => Math.max(displayWidth(col), ...cells.map((row) => displayWidth(row[i] ?? ""))));

  const header = cols.map((col, i) => pad(col, widths[i]!)).join("  ");
  const divider = widths.map((w) => "─".repeat(w)).join("  ");
  const body = cells.map((row) => row.map((cell, i) => pad(cell, widths[i]!)).join("  ")).join("\n");
  return `${header}\n${divider}\n${body}`;
}

export function renderMarkdownTable(rows: Record<string, unknown>[], columns?: string[]): string {
  if (rows.length === 0) return "_(결과 없음)_";
  const cols = columns ?? [...new Set(rows.flatMap((r) => Object.keys(r)))];
  const head = `| ${cols.join(" | ")} |`;
  const sep = `| ${cols.map(() => "---").join(" | ")} |`;
  const body = rows
    .map((row) => `| ${cols.map((c) => toCell(row[c]).replace(/\|/g, "\\|").replace(/\n/g, " ")).join(" | ")} |`)
    .join("\n");
  return `${head}\n${sep}\n${body}`;
}

function toCell(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "string") return value.replace(/\n/g, " ");
  if (Array.isArray(value)) return value.map(toCell).join(", ");
  if (typeof value === "object") return JSON.stringify(value);
  return String(value);
}

export function truncate(text: string, max: number): string {
  if (max <= 1 || displayWidth(text) <= max) return text;
  let out = "";
  let width = 0;
  for (const ch of text) {
    const w = charWidth(ch);
    if (width + w > max - 1) break;
    out += ch;
    width += w;
  }
  return `${out}…`;
}

export function displayWidth(text: string): number {
  let width = 0;
  for (const ch of text) width += charWidth(ch);
  return width;
}

function charWidth(ch: string): number {
  const code = ch.codePointAt(0) ?? 0;
  const isWide =
    (code >= 0x1100 && code <= 0x115f) ||
    (code >= 0x2e80 && code <= 0xa4cf) ||
    (code >= 0xac00 && code <= 0xd7a3) ||
    (code >= 0xf900 && code <= 0xfaff) ||
    (code >= 0xfe30 && code <= 0xfe6f) ||
    (code >= 0xff00 && code <= 0xff60) ||
    (code >= 0xffe0 && code <= 0xffe6) ||
    (code >= 0x1f300 && code <= 0x1f9ff);
  return isWide ? 2 : 1;
}

function pad(text: string, width: number): string {
  return text + " ".repeat(Math.max(0, width - displayWidth(text)));
}
