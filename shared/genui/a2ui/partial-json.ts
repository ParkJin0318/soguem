import type { JSONValue } from "../../session/json-value.ts";

interface Scan {
  stack: string[];
  inString: boolean;
  cuts: number[];
}

function scan(text: string): Scan {
  const stack: string[] = [];
  const cuts: number[] = [];
  let inString = false;
  let escaped = false;
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at]!;
    if (inString) {
      if (escaped) escaped = false;
      else if (char === "\\") escaped = true;
      else if (char === "\"") inString = false;
      continue;
    }
    if (char === "\"") inString = true;
    else if (char === "{" || char === "[") {
      stack.push(char === "{" ? "}" : "]");
      cuts.push(at + 1);
    } else if (char === "}" || char === "]") stack.pop();
    else if (char === ",") cuts.push(at);
  }
  return { stack, inString, cuts };
}

function close(prefix: string): string {
  const state = scan(prefix);
  let text = prefix;
  if (state.inString) {
    text = text.replace(/\\(u[0-9a-fA-F]{0,3})?$/, "");
    text += "\"";
  }
  text = text.replace(/[\s,]+$/, "");
  return text + [...state.stack].reverse().join("");
}

function tryParse(text: string): JSONValue | undefined {
  try {
    return JSON.parse(text) as JSONValue;
  } catch {
    return undefined;
  }
}

const MAX_RETREATS = 64;

export function parsePartialJSON(text: string): JSONValue | undefined {
  const whole = tryParse(text);
  if (whole !== undefined) return whole;
  const first = tryParse(close(text));
  if (first !== undefined) return first;
  const { cuts } = scan(text);
  for (let index = cuts.length - 1, tries = 0; index >= 0 && tries < MAX_RETREATS; index -= 1, tries += 1) {
    const value = tryParse(close(text.slice(0, cuts[index])));
    if (value !== undefined) return value;
  }
  return undefined;
}
