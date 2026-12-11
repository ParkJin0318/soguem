import { z } from "zod";
import { choiceKey, parseTrueFalse, questionKindSchema, type QuestionKind } from "./answers.ts";

export const questionDraftSchema = z.object({
  kind: questionKindSchema,
  prompt: z.string(),
  answer: z.string(),
  choices: z.array(z.string()).optional(),
  explanation: z.string().optional(),
  categories: z.array(z.string()),
});
export type QuestionDraft = z.infer<typeof questionDraftSchema>;

export type QuestionImportFormat = "csv" | "tsv" | "json";

export type QuestionImportErrorCode =
  | "empty_file"
  | "file_too_large"
  | "invalid_json"
  | "not_question_array"
  | "too_many_rows"
  | "too_many_columns"
  | "duplicate_columns"
  | "no_questions"
  | "cell_too_long"
  | "missing_prompt_or_answer"
  | "invalid_choices"
  | "unknown_kind"
  | "invalid_truefalse_answer"
  | "too_few_choices"
  | "answer_not_in_choices"
  | "invalid_categories";

export interface QuestionImportError {
  row: number;
  code: QuestionImportErrorCode;
}

export interface QuestionImportResult {
  drafts: QuestionDraft[];
  errors: QuestionImportError[];
}

export type QuestionImportCells = Readonly<Record<string, unknown>>;

export interface QuestionImportRow {
  row: number;
  cells: QuestionImportCells;
}

export type QuestionRowsResult = { rows: QuestionImportRow[] } | { code: QuestionImportErrorCode };
export type QuestionDraftResult = { draft: QuestionDraft } | { code: QuestionImportErrorCode };

export const FILE_ERROR_ROW = 0;

export const IMPORT_LIMITS = {
  characters: 5 * 1024 * 1024,
  rows: 500,
  cell: 20000,
  columns: 64,
  choices: 10,
  categories: 20,
  categoryLength: 100,
} as const;

const ALIASES = {
  prompt: ["question", "prompt", "题目", "题干", "문제", "질문"],
  kind: ["question_type", "type", "kind", "题型", "유형"],
  answer: ["correct_answer", "answer", "答案", "正确答案", "정답", "답"],
  explanation: ["explanation", "解析", "해설", "풀이"],
  categories: ["tags", "categories", "标签", "分类", "태그", "분류"],
  choices: ["options", "choices", "选项", "보기", "선택지"],
} as const;

const CHOICE_COLUMN_PREFIXES = ["", "选项", "보기"] as const;
const CHOICE_LETTERS = "ABCDEFGHIJ";

const KINDS: Readonly<Record<string, QuestionKind>> = {
  single_choice: "choice",
  multiple_choice: "choice",
  mcq: "choice",
  choice: "choice",
  "单选": "choice",
  "单选题": "choice",
  "객관식": "choice",
  multi_choice: "multi",
  multiple_select: "multi",
  multi: "multi",
  "多选": "multi",
  "多选题": "multi",
  "복수선택": "multi",
  "다중선택": "multi",
  true_false: "truefalse",
  truefalse: "truefalse",
  "判断": "truefalse",
  "判断题": "truefalse",
  "참거짓": "truefalse",
  ox: "truefalse",
  fill_blank: "short",
  fill_in_blank: "short",
  short_answer: "short",
  short: "short",
  "填空": "short",
  "填空题": "short",
  "简答": "short",
  "简答题": "short",
  "단답형": "short",
  "주관식": "short",
  numeric: "numeric",
  "숫자": "numeric",
  essay: "written",
  free_response: "written",
  written: "written",
  "서술형": "written",
  flashcard: "flashcard",
  "플래시카드": "flashcard",
};

const TEMPLATE_HEADER = ["question", "question_type", "A", "B", "C", "D", "correct_answer", "explanation", "tags"] as const;
const TEMPLATE_ROWS: readonly (readonly string[])[] = [
  ["2 + 2 = ?", "choice", "3", "4", "5", "6", "B", "2 + 2 = 4", ""],
  ["x² = 4, x = ?", "multi", "2", "-2", "4", "0", "A,B", "(±2)² = 4", ""],
  ["7 × 8 = 56", "truefalse", "", "", "", "", "true", "", ""],
  ["12 × 12 = ?", "short", "", "", "", "", "144", "", ""],
];

function cellText(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "string") return value.trim();
  if (typeof value === "object") return JSON.stringify(value).trim();
  return String(value).trim();
}

function exceedsCell(value: unknown): boolean {
  if (Array.isArray(value)) return value.some(exceedsCell);
  if (value !== null && typeof value === "object") return Object.values(value).some(exceedsCell);
  return cellText(value).length > IMPORT_LIMITS.cell;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function firstPresent(row: ReadonlyMap<string, unknown>, names: readonly string[]): unknown {
  for (const name of names) {
    if (row.has(name)) return row.get(name);
  }
  return "";
}

function readChoices(row: ReadonlyMap<string, unknown>): Map<string, string> | null {
  let source: unknown = firstPresent(row, ALIASES.choices);
  if (source === "" || source === null || source === undefined || source === false || source === 0) source = {};
  if (typeof source === "string") {
    try {
      source = JSON.parse(source);
    } catch {
      return null;
    }
  }
  let entries: [string, unknown][];
  if (Array.isArray(source)) entries = source.map((value, index) => [choiceKey(index), value]);
  else if (isRecord(source)) entries = Object.entries(source);
  else return null;
  if (entries.length > IMPORT_LIMITS.choices) return null;
  const options = new Map<string, string>();
  for (const [key, value] of entries) {
    const text = cellText(value);
    if (text !== "") options.set(key.trim().toUpperCase(), text);
  }
  for (const letter of CHOICE_LETTERS) {
    const lower = letter.toLowerCase();
    const column = CHOICE_COLUMN_PREFIXES.map((prefix) => prefix + lower).find((name) => row.has(name));
    const text = column === undefined ? "" : cellText(row.get(column));
    if (text !== "") options.set(letter, text);
  }
  return options;
}

function readCategories(value: unknown): string[] | null {
  const parts = Array.isArray(value) ? value : cellText(value).split(/[,;，；]/);
  const categories = [...new Set(parts.map(cellText).filter((part) => part !== ""))];
  if (categories.length > IMPORT_LIMITS.categories) return null;
  if (categories.some((category) => category.length > IMPORT_LIMITS.categoryLength)) return null;
  return categories;
}

function fail(code: QuestionImportErrorCode): QuestionDraftResult {
  return { code };
}

export function questionDraftFromRow(cells: QuestionImportCells): QuestionDraftResult {
  if (Object.values(cells).some(exceedsCell)) return fail("cell_too_long");
  const row = new Map<string, unknown>();
  for (const [key, value] of Object.entries(cells)) row.set(key.trim().toLowerCase(), value);

  const prompt = cellText(firstPresent(row, ALIASES.prompt));
  let answer = cellText(firstPresent(row, ALIASES.answer));
  if (prompt === "" || answer === "") return fail("missing_prompt_or_answer");

  const options = readChoices(row);
  if (options === null) return fail("invalid_choices");

  const rawKind = cellText(firstPresent(row, ALIASES.kind)).toLowerCase();
  const kind = rawKind === "" ? (options.size > 0 ? "choice" : "short") : Object.hasOwn(KINDS, rawKind) ? KINDS[rawKind] : undefined;
  if (kind === undefined) return fail("unknown_kind");

  let choices: string[] | null = null;
  if (kind === "truefalse") {
    const truth = parseTrueFalse(answer);
    if (truth === null) return fail("invalid_truefalse_answer");
    answer = truth ? "true" : "false";
  }
  if (kind === "choice" || kind === "multi") {
    if (options.size < 2) return fail("too_few_choices");
    const ordered = [...options.entries()].sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0));
    const named = ordered.find(([, text]) => text === answer);
    const keyText = named === undefined ? answer : named[0];
    let keys = keyText.split(/[,;，；\s]+/).map((key) => key.trim().toUpperCase()).filter((key) => key !== "");
    const only = keys[0];
    if (kind === "multi" && keys.length === 1 && only !== undefined && !options.has(only)) keys = Array.from(only);
    if (keys.length === 0 || keys.some((key) => !options.has(key)) || (kind === "choice" && keys.length !== 1)) {
      return fail("answer_not_in_choices");
    }
    const wanted = new Set(keys);
    choices = ordered.map(([, text]) => text);
    answer = ordered.flatMap(([key], index) => (wanted.has(key) ? [choiceKey(index)] : [])).join(",");
  }

  const categories = readCategories(firstPresent(row, ALIASES.categories));
  if (categories === null) return fail("invalid_categories");

  const explanation = cellText(firstPresent(row, ALIASES.explanation));
  const draft: QuestionDraft = { kind, prompt, answer, categories };
  if (choices !== null) draft.choices = choices;
  if (explanation !== "") draft.explanation = explanation;
  return { draft };
}

export function questionDraftsFromRows(rows: readonly QuestionImportRow[]): QuestionImportResult {
  const drafts: QuestionDraft[] = [];
  const errors: QuestionImportError[] = [];
  for (const { row, cells } of rows) {
    const result = questionDraftFromRow(cells);
    if ("draft" in result) drafts.push(result.draft);
    else errors.push({ row, code: result.code });
  }
  if (drafts.length === 0 && errors.length === 0) errors.push({ row: FILE_ERROR_ROW, code: "no_questions" });
  return { drafts, errors };
}

function countOutsideQuotes(line: string, delimiter: string): number {
  let count = 0;
  let quoted = false;
  for (const symbol of line) {
    if (symbol === '"') quoted = !quoted;
    else if (!quoted && symbol === delimiter) count += 1;
  }
  return count;
}

export function sniffDelimiter(text: string, format: "csv" | "tsv"): string {
  const candidates = format === "tsv" ? ["\t", ",", ";"] : [",", ";", "\t"];
  const firstLine = text.split(/\r\n|\n|\r/).find((line) => line.trim() !== "") ?? "";
  let best = candidates[0]!;
  let bestCount = 0;
  for (const candidate of candidates) {
    const count = countOutsideQuotes(firstLine, candidate);
    if (count > bestCount) {
      best = candidate;
      bestCount = count;
    }
  }
  return best;
}

export function parseDelimited(text: string, delimiter: string): string[][] {
  const records: string[][] = [];
  let record: string[] = [];
  let field = "";
  let quoted = false;
  let touched = false;
  for (let index = 0; index < text.length; index += 1) {
    const symbol = text[index]!;
    if (quoted) {
      if (symbol !== '"') field += symbol;
      else if (text[index + 1] === '"') {
        field += '"';
        index += 1;
      } else quoted = false;
      continue;
    }
    if (symbol === '"' && field === "") {
      quoted = true;
      touched = true;
    } else if (symbol === delimiter) {
      record.push(field);
      field = "";
      touched = true;
    } else if (symbol === "\n" || symbol === "\r") {
      if (symbol === "\r" && text[index + 1] === "\n") index += 1;
      if (touched || field !== "") record.push(field);
      records.push(record);
      record = [];
      field = "";
      touched = false;
    } else {
      field += symbol;
    }
  }
  if (touched || field !== "") {
    record.push(field);
    records.push(record);
  }
  return records;
}

export function readQuestionRows(text: string, format: QuestionImportFormat): QuestionRowsResult {
  const content = text.replace(/^﻿/, "");
  if (content.length === 0) return { code: "empty_file" };
  if (content.length > IMPORT_LIMITS.characters) return { code: "file_too_large" };
  if (format === "json") {
    let parsed: unknown;
    try {
      parsed = JSON.parse(content);
    } catch {
      return { code: "invalid_json" };
    }
    if (!Array.isArray(parsed) || !parsed.every(isRecord)) return { code: "not_question_array" };
    if (parsed.length > IMPORT_LIMITS.rows) return { code: "too_many_rows" };
    return { rows: parsed.map((cells, index) => ({ row: index + 1, cells })) };
  }
  const records = parseDelimited(content, sniffDelimiter(content, format));
  if (records.some((record) => record.length > IMPORT_LIMITS.columns)) return { code: "too_many_columns" };
  if (records.length > IMPORT_LIMITS.rows + 1) return { code: "too_many_rows" };
  const header = records[0];
  if (header === undefined) return { code: "empty_file" };
  const names = header.map((name) => name.trim().toLowerCase());
  const named = names.filter((name) => name !== "");
  if (named.length !== new Set(named).size) return { code: "duplicate_columns" };
  const rows: QuestionImportRow[] = [];
  records.slice(1).forEach((record, index) => {
    if (record.every((value) => value.trim() === "")) return;
    const cells: Record<string, unknown> = {};
    names.forEach((name, column) => {
      const value = record[column];
      if (value !== undefined) cells[name] = value;
    });
    rows.push({ row: index + 2, cells });
  });
  return { rows };
}

export function parseQuestionImport(text: string, format: QuestionImportFormat): QuestionImportResult {
  const read = readQuestionRows(text, format);
  if ("code" in read) return { drafts: [], errors: [{ row: FILE_ERROR_ROW, code: read.code }] };
  return questionDraftsFromRows(read.rows);
}

function delimitedCell(value: string, delimiter: string): string {
  return value.includes(delimiter) || /["\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

export function questionImportTemplate(format: QuestionImportFormat): string {
  if (format === "json") {
    const items = TEMPLATE_ROWS.map((row) => {
      const [question = "", kind = "", a = "", b = "", c = "", d = "", answer = "", explanation = ""] = row;
      const options = [a, b, c, d].filter((option) => option !== "");
      return {
        question,
        question_type: kind,
        ...(options.length > 0 ? { options } : {}),
        correct_answer: answer,
        explanation,
        tags: [],
      };
    });
    return `${JSON.stringify(items, null, 2)}\n`;
  }
  const delimiter = format === "tsv" ? "\t" : ",";
  return [TEMPLATE_HEADER, ...TEMPLATE_ROWS]
    .map((row) => row.map((value) => delimitedCell(value, delimiter)).join(delimiter))
    .join("\r\n") + "\r\n";
}
