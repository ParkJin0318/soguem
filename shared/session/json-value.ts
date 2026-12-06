export type JSONValue = null | boolean | number | string | JSONValue[] | JSONObject;
export type JSONObject = { [key: string]: JSONValue };

export function parseJSON(line: string): JSONValue | undefined {
  try {
    return JSON.parse(line) as JSONValue;
  } catch {
    return undefined;
  }
}

export function jget(json: JSONValue | undefined, ...path: string[]): JSONValue | undefined {
  let current: JSONValue | undefined = json;
  for (const key of path) {
    if (current === undefined || current === null || typeof current !== "object" || Array.isArray(current)) return undefined;
    if (!Object.hasOwn(current, key)) return undefined;
    current = current[key];
  }
  return current;
}

export function jstr(json: JSONValue | undefined): string | undefined {
  return typeof json === "string" ? json : undefined;
}

export function jnum(json: JSONValue | undefined): number | undefined {
  return typeof json === "number" ? json : undefined;
}

export function jint(json: JSONValue | undefined): number | undefined {
  return typeof json === "number" ? Math.trunc(json) : undefined;
}

export function jbool(json: JSONValue | undefined): boolean | undefined {
  return typeof json === "boolean" ? json : undefined;
}

export function jarr(json: JSONValue | undefined): JSONValue[] | undefined {
  return Array.isArray(json) ? json : undefined;
}

export function jstrings(json: JSONValue | undefined): string[] {
  return (jarr(json) ?? []).flatMap((value) => (typeof value === "string" ? [value] : []));
}

export function jobj(json: JSONValue | undefined): JSONObject | undefined {
  return json !== undefined && json !== null && typeof json === "object" && !Array.isArray(json) ? json : undefined;
}

export function jsonEquals(lhs: JSONValue | undefined, rhs: JSONValue | undefined): boolean {
  if (lhs === rhs) return true;
  if (lhs === undefined || rhs === undefined || lhs === null || rhs === null) return false;
  if (typeof lhs !== "object" || typeof rhs !== "object") return false;
  if (Array.isArray(lhs) || Array.isArray(rhs)) {
    if (!Array.isArray(lhs) || !Array.isArray(rhs) || lhs.length !== rhs.length) return false;
    return lhs.every((value, index) => jsonEquals(value, rhs[index]));
  }
  const keys = Object.keys(lhs);
  if (keys.length !== Object.keys(rhs).length) return false;
  return keys.every((key) => Object.hasOwn(rhs, key) && jsonEquals(lhs[key], rhs[key]));
}
