import type { ToolCall } from "./conversation-model.ts";
import { jarr, jget, jnum, jstr, jstrings, type JSONValue } from "./json-value.ts";

export const GENUI_MCP_SERVER = "genui";
export const GENERATED_UI_TOOL = "generateSandboxedUi";
export const TABLE_TOOL = "render_table";
export const TRIP_IMAGES_TOOL = "get_trip_stop_images";

const GENUI_PREFIX = `mcp__${GENUI_MCP_SERVER}__`;
export const GENUI_ALLOWED_TOOLS = [GENERATED_UI_TOOL, TABLE_TOOL, TRIP_IMAGES_TOOL].map(genuiQualifiedName);

export function genuiToolName(name: string): string | undefined {
  return name.startsWith(GENUI_PREFIX) ? name.slice(GENUI_PREFIX.length) : undefined;
}

export function genuiQualifiedName(tool: string): string {
  return `${GENUI_PREFIX}${tool}`;
}

export interface GeneratedUIContent {
  initialHeight?: number;
  placeholderMessages: string[];
  css: string;
  cssComplete: boolean;
  html: string;
  htmlComplete: boolean;
  jsFunctions: string;
  jsFunctionsComplete: boolean;
  jsExpressions: string[];
  jsExpressionsComplete: boolean;
  generating: boolean;
}

const FRAME_MIN_HEIGHT = 50;
const FRAME_MAX_HEIGHT = 4000;
export const FRAME_DEFAULT_HEIGHT = 200;

export function clampFrameHeight(height: unknown): number | undefined {
  if (typeof height !== "number" || !Number.isFinite(height)) return undefined;
  return Math.min(FRAME_MAX_HEIGHT, Math.max(FRAME_MIN_HEIGHT, Math.ceil(height)));
}

export function generatedUIContent(call: Pick<ToolCall, "state" | "input" | "partialInput">): GeneratedUIContent {
  if (call.state === "composing") {
    const fields = partialObjectFields(call.partialInput);
    const text = (key: string): { value: string; complete: boolean } => {
      const field = fields.get(key);
      return field?.kind === "string" ? { value: field.value, complete: field.complete } : { value: "", complete: false };
    };
    const list = (key: string): { items: string[]; complete: boolean } => {
      const field = fields.get(key);
      return field?.kind === "array" ? { items: field.items, complete: field.complete } : { items: [], complete: false };
    };
    const height = fields.get("initialHeight");
    const css = text("css");
    const html = text("html");
    const jsFunctions = text("jsFunctions");
    const jsExpressions = list("jsExpressions");
    const htmlStarted = fields.has("html") || fields.has("jsFunctions") || fields.has("jsExpressions");
    const scriptStarted = fields.has("jsFunctions") || fields.has("jsExpressions");
    const initialHeight = height?.kind === "number" && height.complete ? clampFrameHeight(height.value) : undefined;
    return {
      ...(initialHeight !== undefined ? { initialHeight } : {}),
      placeholderMessages: list("placeholderMessages").items,
      css: css.value,
      cssComplete: css.complete || htmlStarted,
      html: html.value,
      htmlComplete: html.complete || scriptStarted,
      jsFunctions: jsFunctions.value,
      jsFunctionsComplete: jsFunctions.complete || fields.has("jsExpressions"),
      jsExpressions: jsExpressions.items,
      jsExpressionsComplete: jsExpressions.complete,
      generating: true,
    };
  }
  const input = call.input;
  const initialHeight = clampFrameHeight(jnum(jget(input, "initialHeight")));
  return {
    ...(initialHeight !== undefined ? { initialHeight } : {}),
    placeholderMessages: jstrings(jget(input, "placeholderMessages")),
    css: jstr(jget(input, "css")) ?? "",
    cssComplete: true,
    html: jstr(jget(input, "html")) ?? "",
    htmlComplete: true,
    jsFunctions: jstr(jget(input, "jsFunctions")) ?? "",
    jsFunctionsComplete: true,
    jsExpressions: jstrings(jget(input, "jsExpressions")),
    jsExpressionsComplete: true,
    generating: false,
  };
}

export type PartialField =
  | { kind: "string"; value: string; complete: boolean }
  | { kind: "number"; value: number; complete: boolean }
  | { kind: "array"; items: string[]; complete: boolean }
  | { kind: "other"; complete: boolean };

const WHITESPACE = new Set([" ", "\n", "\r", "\t"]);
const ESCAPES: Record<string, string> = { '"': '"', "\\": "\\", "/": "/", b: "\b", f: "\f", n: "\n", r: "\r", t: "\t" };

export function partialObjectFields(text: string): Map<string, PartialField> {
  const fields = new Map<string, PartialField>();
  let at = 0;
  const skipSpace = (): void => {
    while (at < text.length && WHITESPACE.has(text[at]!)) at += 1;
  };

  const readString = (): { value: string; complete: boolean } => {
    at += 1;
    let value = "";
    while (at < text.length) {
      const char = text[at]!;
      if (char === '"') {
        at += 1;
        return { value, complete: true };
      }
      if (char !== "\\") {
        value += char;
        at += 1;
        continue;
      }
      const next = text[at + 1];
      if (next === undefined) break;
      if (next === "u") {
        const hex = text.slice(at + 2, at + 6);
        if (hex.length < 4) break;
        const code = Number.parseInt(hex, 16);
        value += Number.isNaN(code) ? "" : String.fromCharCode(code);
        at += 6;
        continue;
      }
      value += ESCAPES[next] ?? next;
      at += 2;
    }
    at = text.length;
    const last = value.charCodeAt(value.length - 1);
    if (last >= 0xd800 && last <= 0xdbff) value = value.slice(0, -1);
    return { value, complete: false };
  };

  const skipValue = (): boolean => {
    skipSpace();
    const char = text[at];
    if (char === undefined) return false;
    if (char === '"') return readString().complete;
    if (char === "[" || char === "{") {
      const close = char === "[" ? "]" : "}";
      at += 1;
      for (;;) {
        skipSpace();
        const inner = text[at];
        if (inner === undefined) return false;
        if (inner === close) {
          at += 1;
          return true;
        }
        if (inner === "," || inner === ":") {
          at += 1;
          continue;
        }
        if (!skipValue()) return false;
      }
    }
    while (at < text.length && !WHITESPACE.has(text[at]!) && !",]}".includes(text[at]!)) at += 1;
    return at < text.length;
  };

  skipSpace();
  if (text[at] !== "{") return fields;
  at += 1;
  for (;;) {
    skipSpace();
    while (text[at] === ",") {
      at += 1;
      skipSpace();
    }
    if (text[at] !== '"') return fields;
    const key = readString();
    if (!key.complete) return fields;
    skipSpace();
    if (text[at] !== ":") return fields;
    at += 1;
    skipSpace();
    const char = text[at];
    if (char === undefined) return fields;
    if (char === '"') {
      const value = readString();
      fields.set(key.value, { kind: "string", value: value.value, complete: value.complete });
      if (!value.complete) return fields;
      continue;
    }
    if (char === "[") {
      at += 1;
      const items: string[] = [];
      let complete = false;
      for (;;) {
        skipSpace();
        const inner = text[at];
        if (inner === undefined) break;
        if (inner === "]") {
          at += 1;
          complete = true;
          break;
        }
        if (inner === ",") {
          at += 1;
          continue;
        }
        if (inner === '"') {
          const item = readString();
          if (!item.complete) break;
          items.push(item.value);
          continue;
        }
        if (!skipValue()) break;
      }
      fields.set(key.value, { kind: "array", items, complete });
      if (!complete) return fields;
      continue;
    }
    if (char === "-" || (char >= "0" && char <= "9")) {
      const start = at;
      while (at < text.length && !WHITESPACE.has(text[at]!) && !",}".includes(text[at]!)) at += 1;
      const value = Number(text.slice(start, at));
      const complete = at < text.length && Number.isFinite(value);
      if (Number.isFinite(value)) fields.set(key.value, { kind: "number", value, complete });
      if (!complete) return fields;
      continue;
    }
    const complete = skipValue();
    fields.set(key.value, { kind: "other", complete });
    if (!complete) return fields;
  }
}

export function previewBody(html: string): string {
  let result = html;
  result = result.replace(/<[^>]*$/, "");
  result = result.replace(/<(style|script|head)\b[^>]*>[\s\S]*?<\/\1>/gi, "");
  result = result.replace(/<(style|script|head)\b[^>]*>[\s\S]*$/gi, "");
  result = result.replace(/&[a-zA-Z0-9#]*$/, "");
  const body = result.match(/<body[^>]*>([\s\S]*)/i);
  if (body) result = (body[1] ?? "").replace(/<\/body>[\s\S]*/i, "");
  return result;
}

export function previewStyles(html: string): string {
  return (html.match(/<style\b[^>]*>[\s\S]*?<\/style>/gi) ?? []).join("");
}

export interface GeneratedTable {
  title: string;
  columns: string[];
  rows: string[][];
  source: string;
}

export const TABLE_LIMITS = { title: 300, columns: 12, column: 200, rows: 200, cell: 2000, source: 1000 } as const;

export type GeneratedTableResult = { table: GeneratedTable } | { error: string };

function cellText(value: JSONValue): string | undefined {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value === null) return "";
  return undefined;
}

export function generatedTable(input: JSONValue | undefined): GeneratedTableResult {
  const title = jstr(jget(input, "title")) ?? "";
  if (title.length > TABLE_LIMITS.title) return { error: `title 은 ${TABLE_LIMITS.title}자 이하여야 합니다.` };
  const source = (jstr(jget(input, "source")) ?? "").trim();
  if (source === "") return { error: "source 가 필요합니다 — 값의 출처(조회·예시·계산)를 적으십시오." };
  if (source.length > TABLE_LIMITS.source) return { error: `source 는 ${TABLE_LIMITS.source}자 이하여야 합니다.` };
  const rawColumns = jarr(jget(input, "columns"));
  if (rawColumns === undefined || rawColumns.length === 0) return { error: "columns 는 문자열 배열이고 비어 있을 수 없습니다." };
  if (rawColumns.length > TABLE_LIMITS.columns) return { error: `열은 ${TABLE_LIMITS.columns}개까지입니다.` };
  const columns: string[] = [];
  for (const column of rawColumns) {
    if (typeof column !== "string") return { error: "columns 의 항목은 문자열이어야 합니다." };
    if (column.length > TABLE_LIMITS.column) return { error: `열 이름은 ${TABLE_LIMITS.column}자 이하여야 합니다.` };
    columns.push(column);
  }
  const rawRows = jarr(jget(input, "rows"));
  if (rawRows === undefined) return { error: "rows 는 배열의 배열이어야 합니다." };
  if (rawRows.length > TABLE_LIMITS.rows) return { error: `행은 ${TABLE_LIMITS.rows}개까지입니다.` };
  const rows: string[][] = [];
  for (const [index, rawRow] of rawRows.entries()) {
    const cells = jarr(rawRow);
    if (cells === undefined) return { error: `rows[${index}] 는 배열이어야 합니다.` };
    if (cells.length !== columns.length) {
      return { error: `rows[${index}] 의 칸 수(${cells.length})가 열 수(${columns.length})와 다릅니다.` };
    }
    const row: string[] = [];
    for (const cell of cells) {
      const text = cellText(cell);
      if (text === undefined) return { error: `rows[${index}] 의 칸은 문자열·수·불리언이어야 합니다.` };
      if (text.length > TABLE_LIMITS.cell) return { error: `칸은 ${TABLE_LIMITS.cell}자 이하여야 합니다.` };
      row.push(text);
    }
    rows.push(row);
  }
  return { table: { title, columns, rows, source } };
}

const SEND_PROMPT_MAX = 4000;

export function sendPromptText(args: unknown): string | undefined {
  const text = typeof args === "object" && args !== null ? (args as { text?: unknown }).text : undefined;
  if (typeof text !== "string") return undefined;
  const trimmed = text.trim();
  return trimmed.length >= 1 && trimmed.length <= SEND_PROMPT_MAX ? trimmed : undefined;
}

export function openLinkURL(args: unknown): string | undefined {
  const url = typeof args === "object" && args !== null ? (args as { url?: unknown }).url : undefined;
  if (typeof url !== "string") return undefined;
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" ? parsed.href : undefined;
  } catch {
    return undefined;
  }
}
