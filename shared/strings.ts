const segmenter = new Intl.Segmenter(undefined, { granularity: "grapheme" });

export function characters(text: string): string[] {
  return Array.from(segmenter.segment(text), (part) => part.segment);
}

export function characterCount(text: string): number {
  let count = 0;
  for (const _ of segmenter.segment(text)) count += 1;
  return count;
}

export function prefixCharacters(text: string, count: number): string {
  if (text.length <= count) return text;
  let taken = 0;
  for (const segment of segmenter.segment(text)) {
    if (taken === count) return text.slice(0, segment.index);
    taken += 1;
  }
  return text;
}

const WHITESPACES = /^[\p{Zs}\t]+|[\p{Zs}\t]+$/gu;
const WHITESPACES_AND_NEWLINES = /^[\p{Zs}\p{Zl}\p{Zp}\t\n\v\f\r\x85]+|[\p{Zs}\p{Zl}\p{Zp}\t\n\v\f\r\x85]+$/gu;

export function trimWhitespaces(text: string): string {
  return text.replace(WHITESPACES, "");
}

export function trimWhitespacesAndNewlines(text: string): string {
  return text.replace(WHITESPACES_AND_NEWLINES, "");
}

const ZERO_WIDTH_SPACE = String.fromCharCode(0x200b);
const WHITESPACES_ZW = new RegExp(`^[\\t\\p{Zs}${ZERO_WIDTH_SPACE}]+|[\\t\\p{Zs}${ZERO_WIDTH_SPACE}]+$`, "gu");
const WHITESPACES_AND_NEWLINES_ZW = new RegExp(
  `^[\\t\\n\\v\\f\\r\\x85\\p{Zs}\\p{Zl}\\p{Zp}${ZERO_WIDTH_SPACE}]+|[\\t\\n\\v\\f\\r\\x85\\p{Zs}\\p{Zl}\\p{Zp}${ZERO_WIDTH_SPACE}]+$`, "gu",
);

export function trimWhitespacesZW(text: string): string {
  return text.replace(WHITESPACES_ZW, "");
}

export function trimWhitespacesAndNewlinesZW(text: string): string {
  return text.replace(WHITESPACES_AND_NEWLINES_ZW, "");
}

export function leadingSpaces(text: string): number {
  let count = 0;
  while (text[count] === " ") count += 1;
  return count;
}

export function unquote(text: string): string {
  if (text.length >= 2 && ((text.startsWith("\"") && text.endsWith("\"")) || (text.startsWith("'") && text.endsWith("'")))) {
    return text.slice(1, -1);
  }
  return text;
}

export const SWIFT_NEWLINE = /\r\n|[\n\v\f\r\x85\p{Zl}\p{Zp}]/u;

export function splitLines(text: string, omittingEmpty = false): string[] {
  const parts = text.split(/(?<!\r)\n/);
  return omittingEmpty ? parts.filter((part) => part !== "") : parts;
}

export function splitOmittingEmpty(text: string, separator: string): string[] {
  return text.split(separator).filter((part) => part !== "");
}

export function splitOnWhitespace(text: string): string[] {
  return text.split(/\p{White_Space}+/u).filter((part) => part.length > 0);
}

export function swiftSplit(text: string, separator: string, maxSplits = Number.MAX_SAFE_INTEGER): string[] {
  const result: string[] = [];
  let start = 0;
  let end = 0;
  while (end < text.length) {
    if (text[end] === separator) {
      const didAppend = end > start;
      if (didAppend) result.push(text.slice(start, end));
      end += 1;
      start = end;
      if (didAppend && result.length === maxSplits) break;
      continue;
    }
    end += 1;
  }
  if (start !== text.length) result.push(text.slice(start));
  return result;
}

export function firstLineCodePoints(text: string, limit: number): string {
  const newline = SWIFT_NEWLINE.exec(text);
  const line = newline === null ? text : text.slice(0, newline.index);
  return [...line].slice(0, limit).join("");
}

export function strictInt(text: string): number | null {
  return /^[+-]?[0-9]+$/.test(text) ? Number(text) : null;
}

export function strictDouble(text: string): number | null {
  return /^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$/.test(text) ? Number(text) : null;
}

export function rounded(value: number): number {
  return Math.sign(value) * Math.round(Math.abs(value));
}

export function formatFixed(value: number, digits: number): string {
  if (!Number.isFinite(value)) return String(value);
  const scaled = Math.abs(value) * 2 ** (digits + 1);
  if (Number.isInteger(scaled) && scaled % 2 === 1) {
    const factor = 10 ** digits;
    const lower = Math.floor(Math.abs(value) * factor);
    const chosen = lower % 2 === 0 ? lower : lower + 1;
    const text = (chosen / factor).toFixed(digits);
    return value < 0 && chosen !== 0 ? `-${text}` : text;
  }
  return value.toFixed(digits);
}

export function swiftDoubleDescription(value: number): string {
  if (Number.isNaN(value)) return "nan";
  if (!Number.isFinite(value)) return value > 0 ? "inf" : "-inf";
  if (Object.is(value, -0)) return "-0.0";
  const magnitude = Math.abs(value);
  if (magnitude !== 0 && (magnitude >= 1e16 || magnitude < 1e-4)) {
    const [mantissa, exponent] = value.toExponential().split("e") as [string, string];
    return `${mantissa}e${exponent[0]}${exponent.slice(1).padStart(2, "0")}`;
  }
  const text = String(value);
  return text.includes(".") ? text : `${text}.0`;
}

export function nfc(text: string): string {
  return text.normalize("NFC");
}

export function swiftCompare(lhs: string, rhs: string): number {
  if (lhs === rhs) return 0;
  const a = nfc(lhs);
  const b = nfc(rhs);
  const length = Math.min(a.length, b.length);
  for (let i = 0; i < length; i++) {
    let x = a.charCodeAt(i);
    let y = b.charCodeAt(i);
    if (x === y) continue;
    if (x >= 0xd800) x = x >= 0xe000 ? x - 0x800 : x + 0x2000;
    if (y >= 0xd800) y = y >= 0xe000 ? y - 0x800 : y + 0x2000;
    return x - y;
  }
  return a.length - b.length;
}

export function compareScalars(lhs: string, rhs: string): number {
  const left = [...lhs];
  const right = [...rhs];
  for (let index = 0; index < left.length && index < right.length; index += 1) {
    const difference = left[index]!.codePointAt(0)! - right[index]!.codePointAt(0)!;
    if (difference !== 0) return difference;
  }
  return left.length - right.length;
}

export function compareCodeUnits(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

export function lastPathComponent(path: string): string {
  if (path === "") return "";
  let end = path.length;
  while (end > 0 && path[end - 1] === "/") end -= 1;
  if (end === 0) return "/";
  const start = path.lastIndexOf("/", end - 1);
  return path.slice(start + 1, end);
}

export function pathExtension(path: string): string {
  const name = lastPathComponent(path);
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "";
  return name.slice(dot + 1);
}

export function deletingPathExtension(path: string): string {
  const extension = pathExtension(path);
  if (extension === "") return path;
  const trimmed = path.replace(/\/+$/, "");
  return trimmed.slice(0, trimmed.length - extension.length - 1);
}

export function tildeExpanded(path: string, home: string): string {
  if (path === "~") return home;
  return path.startsWith("~/") ? `${home}${path.slice(1)}` : path;
}

export function shellQuote(text: string): string {
  return `'${text.replaceAll("'", "'\\''")}'`;
}

export function describeError(error: unknown): string {
  if (error instanceof Error) return error.message !== "" ? error.message : error.name;
  return String(error);
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function initialOf(author: string): string {
  for (const character of author) {
    if (!/[\p{White_Space}\p{P}\p{S}]/u.test(character)) return character.toUpperCase();
  }
  return "?";
}
