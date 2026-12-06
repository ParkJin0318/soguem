export type JSONObject = Record<string, unknown>;

export function isJSONObject(value: unknown): value is JSONObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function extractTrailingJSON(text: string, requiredKey = "summary"): JSONObject | null {
  return trailingJSON(text, requiredKey)?.object ?? null;
}

export function trailingJSON(text: string, requiredKey: string): { object: JSONObject; bodyBeforeJSON: string } | null {
  let closing = text.length - 1;
  while (closing >= 0 && isASCIIWhitespace(text.charCodeAt(closing))) closing--;
  if (closing < 0 || text.charCodeAt(closing) !== CLOSE) return null;
  const opening = matchingBraceStart(text, closing);
  if (opening === null) return null;
  let object: unknown;
  try {
    object = JSON.parse(text.slice(opening, closing + 1));
  } catch {
    return null;
  }
  if (!isJSONObject(object) || !Object.hasOwn(object, requiredKey)) return null;
  return { object, bodyBeforeJSON: text.slice(0, opening) };
}

const QUOTE = 0x22;
const BACKSLASH = 0x5c;
const OPEN = 0x7b;
const CLOSE = 0x7d;

function matchingBraceStart(text: string, closing: number): number | null {
  let depth = 0;
  let inString = false;
  for (let index = closing; index >= 0; index--) {
    const unit = text.charCodeAt(index);
    if (unit === QUOTE && !isEscaped(text, index)) {
      inString = !inString;
    } else if (!inString) {
      if (unit === CLOSE) {
        depth += 1;
      } else if (unit === OPEN) {
        depth -= 1;
        if (depth === 0) return index;
      }
    }
  }
  return null;
}

function isEscaped(text: string, index: number): boolean {
  let backslashes = 0;
  let cursor = index - 1;
  while (cursor >= 0 && text.charCodeAt(cursor) === BACKSLASH) {
    backslashes += 1;
    cursor -= 1;
  }
  return backslashes % 2 === 1;
}

function isASCIIWhitespace(unit: number): boolean {
  return unit === 0x20 || unit === 0x09 || unit === 0x0a || unit === 0x0d;
}
