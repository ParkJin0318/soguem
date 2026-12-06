import type { JSONObject, JSONValue } from "../../session/json-value.ts";

export function pointerTokens(path: string): string[] | undefined {
  if (path === "" || path === "/") return [];
  if (!path.startsWith("/")) return undefined;
  return path.slice(1).split("/").map((token) => token.replaceAll("~1", "/").replaceAll("~0", "~"));
}

export function pointerFrom(tokens: readonly string[]): string {
  return tokens.length === 0 ? "/" : `/${tokens.map((token) => token.replaceAll("~", "~0").replaceAll("/", "~1")).join("/")}`;
}

function isObject(value: JSONValue | undefined): value is JSONObject {
  return value !== undefined && value !== null && typeof value === "object" && !Array.isArray(value);
}

function index(token: string, length: number): number | undefined {
  if (token === "-") return length;
  if (!/^(0|[1-9][0-9]*)$/.test(token)) return undefined;
  return Number(token);
}

export function readPointer(root: JSONValue | undefined, path: string): JSONValue | undefined {
  const tokens = pointerTokens(path);
  if (tokens === undefined) return undefined;
  let current = root;
  for (const token of tokens) {
    if (Array.isArray(current)) {
      const at = index(token, current.length);
      current = at === undefined ? undefined : current[at];
    } else if (isObject(current)) {
      current = Object.hasOwn(current, token) ? current[token] : undefined;
    } else {
      return undefined;
    }
  }
  return current;
}

export function writePointer(root: JSONValue | undefined, path: string, value: JSONValue | undefined): JSONValue {
  const tokens = pointerTokens(path);
  const base: JSONValue = root ?? {};
  if (tokens === undefined) return base;
  if (tokens.length === 0) return value ?? {};
  const write = (node: JSONValue | undefined, at: number): JSONValue | undefined => {
    const token = tokens[at]!;
    const last = at === tokens.length - 1;
    if (Array.isArray(node)) {
      const position = index(token, node.length);
      if (position === undefined || position > node.length) return node;
      const next = [...node];
      if (last) {
        if (value === undefined) next.splice(position, 1);
        else next[position] = value;
        return next;
      }
      const child = write(next[position], at + 1);
      if (child !== undefined) next[position] = child;
      return next;
    }
    const object: JSONObject = isObject(node) ? { ...node } : {};
    if (last) {
      if (value === undefined) delete object[token];
      else object[token] = value;
      return object;
    }
    const child = write(Object.hasOwn(object, token) ? object[token] : undefined, at + 1);
    if (child !== undefined) object[token] = child;
    return object;
  };
  return write(base, 0) ?? base;
}
