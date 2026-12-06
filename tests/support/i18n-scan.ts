import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

export interface MessageCall {
  readonly file: string;
  readonly snippet: string;
  readonly source: string;
  readonly key?: string;
  readonly message?: string;
  readonly params?: ReadonlySet<string>;
  readonly topLevel: boolean;
}

const SKIPPED_DIRS = new Set(["node_modules", "tests", "dist"]);
const IMPORTS_T = /import\s*\{[^}]*\b(?:t|tParts)\b[^}]*\}\s*from\s*"[^"]*\/i18n\.ts"/;

export function sourceFiles(root: string, dirs: readonly string[]): string[] {
  const walk = (dir: string): string[] => readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return SKIPPED_DIRS.has(name) ? [] : walk(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) && !name.endsWith(".d.ts") ? [path] : [];
  });
  return dirs.flatMap((dir) => walk(join(root, dir)));
}

const transpiler = new Bun.Transpiler({ loader: "tsx" });

export function messageCalls(root: string, path: string): MessageCall[] {
  const original = readFileSync(path, "utf8");
  if (!IMPORTS_T.test(original)) return [];
  const src = transpiler.transformSync(original);
  const masked = maskSource(src);
  const scopes = functionScopes(masked);
  const file = relative(root, path);
  const calls: MessageCall[] = [];
  for (const match of masked.matchAll(/(?<![\w$.])(?:t|tParts)\s*\(/g)) {
    const open = match.index + match[0].length - 1;
    const close = closingParen(masked, open);
    if (close < 0) continue;
    const args = topLevelParts(masked, open + 1, close);
    const [first, second] = args.map(([from, to]) => ({ code: src.slice(from, to).trim(), mask: masked.slice(from, to).trim() }));
    const snippet = src.slice(match.index, Math.min(src.length, match.index + 120)).replace(/\s+/g, " ");
    const topLevel = !scopes[match.index]!;
    const message = first === undefined ? undefined : messageOf(first.code, first.mask);
    const params = second === undefined ? new Set<string>() : objectKeys(second.code, second.mask);
    calls.push({
      file, snippet, topLevel, source: unescaped(src.slice(match.index, close + 1)),
      ...(message === undefined ? {} : { key: message.key, message: message.message }),
      ...(params === undefined ? {} : { params }),
    });
  }
  return calls;
}

const HANGUL = /[가-힣ㄱ-ㆎ]/;

export function hasHangul(text: string): boolean {
  return HANGUL.test(text);
}

const PLACEHOLDER = /^\{([A-Za-z_$][\w$]*)(\}|\s*,\s*(?:plural|selectordinal)\s*,)/;
const PLURAL_OPTION = /^\s*(?:=\d+|zero|one|two|few|many|other)\s*\{/;

function closingBrace(text: string, open: number): number {
  let depth = 0;
  for (let i = open; i < text.length; i += 1) {
    if (text[i] === "{") depth += 1;
    else if (text[i] === "}" && --depth === 0) return i;
  }
  return -1;
}

// The names a message reads, walking plural bodies the way format() in shared/i18n.ts does.
export function placeholderNames(text: string, into = new Set<string>()): Set<string> {
  for (let open = text.indexOf("{"); open >= 0; open = text.indexOf("{", open + 1)) {
    const match = PLACEHOLDER.exec(text.slice(open));
    if (match === null) continue;
    into.add(match[1]!);
    if (match[2] === "}") continue;
    const close = closingBrace(text, open);
    if (close < 0) continue;
    let rest = text.slice(open + match[0].length, close);
    for (let option = PLURAL_OPTION.exec(rest); option !== null; option = PLURAL_OPTION.exec(rest)) {
      const end = closingBrace(rest, option[0].length - 1);
      if (end < 0) break;
      placeholderNames(rest.slice(option[0].length, end), into);
      rest = rest.slice(end + 1);
    }
    open = close;
  }
  return into;
}

export function bracesBalanced(text: string): boolean {
  let depth = 0;
  for (const ch of text) {
    if (ch === "{") depth += 1;
    else if (ch === "}" && --depth < 0) return false;
  }
  return depth === 0;
}

function literal(code: string, mask: string): string | undefined {
  if (!/^(["'`])\s*\1$/.test(mask)) return undefined;
  return new Function(`return ${code};`)() as string;
}

function messageOf(code: string, mask: string): { key: string; message: string } | undefined {
  const text = literal(code, mask);
  if (text !== undefined) return { key: text, message: text };
  if (!mask.startsWith("{") || !mask.endsWith("}")) return undefined;
  const props = new Map<string, string>();
  for (const [from, to] of topLevelParts(mask, 1, mask.length - 1)) {
    const prop = /^\s*(message|context)\s*:\s*/.exec(mask.slice(from, to));
    if (prop === null) return undefined;
    const value = literal(code.slice(from + prop[0].length, to).trim(), mask.slice(from + prop[0].length, to).trim());
    if (value === undefined) return undefined;
    props.set(prop[1]!, value);
  }
  const message = props.get("message");
  const context = props.get("context");
  return message === undefined || context === undefined || props.size !== 2 ? undefined : { key: `${context}|${message}`, message };
}

function objectKeys(code: string, mask: string): Set<string> | undefined {
  if (!mask.startsWith("{") || !mask.endsWith("}")) return undefined;
  const keys = new Set<string>();
  for (const [from, to] of topLevelParts(mask, 1, mask.length - 1)) {
    const prop = code.slice(from, to).trim();
    if (prop === "") continue;
    const name = /^([A-Za-z_$][\w$]*)\s*(?::|\(|$)/.exec(prop)?.[1] ?? /^(["'])(.*?)\1\s*:/.exec(prop)?.[2];
    if (name === undefined) return undefined;
    keys.add(name);
  }
  return keys;
}

const OPENERS: Record<string, string> = { "(": ")", "[": "]", "{": "}" };

function topLevelParts(mask: string, from: number, to: number): [number, number][] {
  const parts: [number, number][] = [];
  let depth = 0;
  let start = from;
  for (let i = from; i < to; i += 1) {
    const ch = mask[i]!;
    if (ch in OPENERS) depth += 1;
    else if (ch === ")" || ch === "]" || ch === "}") depth -= 1;
    else if (ch === "," && depth === 0) {
      parts.push([start, i]);
      start = i + 1;
    }
  }
  if (mask.slice(start, to).trim() !== "") parts.push([start, to]);
  return parts;
}

function closingParen(mask: string, open: number): number {
  let depth = 0;
  for (let i = open; i < mask.length; i += 1) {
    const ch = mask[i]!;
    if (ch in OPENERS) depth += 1;
    else if ((ch === ")" || ch === "]" || ch === "}") && --depth === 0) return i;
  }
  return -1;
}

function unescaped(code: string): string {
  return code.replace(/\\u\{?([0-9a-fA-F]{4,5})\}?/g, (_, hex: string) => String.fromCodePoint(Number.parseInt(hex, 16)));
}

const REGEX_AFTER = new Set([..."(,=:[!&|?{};+-*%<>~^"]);
const REGEX_KEYWORD = /(?:^|[^\w$])(?:return|typeof|case|in|of|delete|void|new|throw|else|yield|await)\s*$/;

export function maskSource(src: string): string {
  const out = src.split("");
  const blank = (from: number, to: number) => {
    for (let k = from; k < to; k += 1) if (out[k] !== "\n") out[k] = " ";
  };
  let i = 0;
  const regexEnd = (start: number): number | undefined => {
    let inClass = false;
    for (let k = start + 1; k < src.length; k += 1) {
      const ch = src[k];
      if (ch === "\n") return undefined;
      if (ch === "\\") k += 1;
      else if (ch === "[") inClass = true;
      else if (ch === "]") inClass = false;
      else if (ch === "/" && !inClass) {
        let end = k + 1;
        while (/[a-z]/.test(src[end] ?? "")) end += 1;
        return end;
      }
    }
    return undefined;
  };
  const stringEnd = (start: number): number => {
    for (let k = start + 1; k < src.length; k += 1) {
      if (src[k] === "\\") k += 1;
      else if (src[k] === src[start]) return k + 1;
    }
    return src.length;
  };
  const template = (): void => {
    let from = i;
    while (i < src.length) {
      const ch = src[i];
      if (ch === "\\") i += 2;
      else if (ch === "`") {
        blank(from, i);
        i += 1;
        return;
      } else if (ch === "$" && src[i + 1] === "{") {
        blank(from, i);
        i += 2;
        code(true);
        from = i;
      } else i += 1;
    }
    blank(from, i);
  };
  const code = (stopAtBrace: boolean): void => {
    let depth = 0;
    let last = "";
    while (i < src.length) {
      const ch = src[i]!;
      const next = src[i + 1];
      if (ch === "/" && next === "/") {
        const end = src.indexOf("\n", i);
        const to = end < 0 ? src.length : end;
        blank(i, to);
        i = to;
        continue;
      }
      if (ch === "/" && next === "*") {
        const end = src.indexOf("*/", i + 2);
        const to = end < 0 ? src.length : end + 2;
        blank(i, to);
        i = to;
        continue;
      }
      if (ch === "\"" || ch === "'") {
        const to = stringEnd(i);
        blank(i + 1, to - 1);
        i = to;
        last = ch;
        continue;
      }
      if (ch === "`") {
        i += 1;
        template();
        last = "`";
        continue;
      }
      if (ch === "/" && (last === "" || REGEX_AFTER.has(last) || REGEX_KEYWORD.test(src.slice(Math.max(0, i - 12), i)))) {
        const to = regexEnd(i);
        if (to !== undefined) {
          blank(i + 1, to);
          i = to;
          last = "/";
          continue;
        }
      }
      if (ch === "{") depth += 1;
      if (ch === "}") {
        if (stopAtBrace && depth === 0) {
          i += 1;
          return;
        }
        depth -= 1;
      }
      if (!/\s/.test(ch)) last = ch;
      i += 1;
    }
  };
  code(false);
  return out.join("");
}

const BLOCK_KEYWORDS = new Set(["if", "for", "while", "switch", "catch", "with"]);

// inFunction[i] is true when position i of the masked source runs only when some function is called.
function functionScopes(mask: string): boolean[] {
  const inFunction = new Array<boolean>(mask.length).fill(false);
  type Scope = { kind: "fn" | "other"; close: string } | { kind: "arrow"; depth: number };
  const stack: Scope[] = [];
  const parenWords: string[] = [];
  let lastParenWord = "";
  let depth = 0;
  const wordBefore = (at: number): string => /([\w$]+)\s*$/.exec(mask.slice(Math.max(0, at - 40), at))?.[1] ?? "";
  const prevSignificant = (at: number): string => {
    let k = at - 1;
    while (k >= 0 && /\s/.test(mask[k]!)) k -= 1;
    return k >= 0 ? mask[k]! : "";
  };
  const endArrows = (atDepth: number) => {
    while (stack.length > 0) {
      const top = stack[stack.length - 1]!;
      if (top.kind !== "arrow" || top.depth < atDepth) return;
      stack.pop();
    }
  };
  for (let i = 0; i < mask.length; i += 1) {
    const ch = mask[i]!;
    inFunction[i] = stack.some((scope) => scope.kind !== "other");
    if (ch === "=" && mask[i + 1] === ">") {
      let k = i + 2;
      while (k < mask.length && /\s/.test(mask[k]!)) k += 1;
      if (mask[k] !== "{") stack.push({ kind: "arrow", depth });
      i += 1;
      continue;
    }
    if (ch === "(" || ch === "[") {
      if (ch === "(") parenWords.push(wordBefore(i));
      depth += 1;
      stack.push({ kind: "other", close: ch === "(" ? ")" : "]" });
    } else if (ch === "{") {
      const prev = prevSignificant(i);
      const before = mask.slice(Math.max(0, i - 200), i);
      const fn = (prev === ")" && !BLOCK_KEYWORDS.has(lastParenWord))
        || /=>\s*$/.test(before)
        || /\bclass(?:\s+[\w$]+)?(?:\s+extends\s+[\w$.]+)?\s*$/.test(before);
      depth += 1;
      stack.push({ kind: fn ? "fn" : "other", close: "}" });
    } else if (ch === ")" || ch === "]" || ch === "}") {
      endArrows(depth);
      depth -= 1;
      stack.pop();
      if (ch === ")") lastParenWord = parenWords.pop() ?? "";
    } else if (ch === "," || ch === ";") {
      endArrows(depth);
    }
  }
  return inFunction;
}
