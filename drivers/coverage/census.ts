function stripComments(source: string): string {
  return source.replace(/\/\*[\s\S]*?\*\//g, "");
}

function typeBody(source: string, name: string): string | undefined {
  const head = new RegExp(`(?:^|\\n)(?:export )?declare type ${name}(?:<[^=]*>)? = `).exec(source);
  if (head === null) return undefined;
  const start = head.index + head[0].length;
  let depth = 0;
  for (let index = start; index < source.length; index += 1) {
    const char = source[index];
    if (char === "{" || char === "(" || char === "[" || char === "<") depth += 1;
    else if (char === "}" || char === ")" || char === "]" || (char === ">" && source[index - 1] !== "=")) depth -= 1;
    else if (char === ";" && depth === 0) return source.slice(start, index);
  }
  return undefined;
}

function splitTop(body: string, separator: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let from = 0;
  for (let index = 0; index < body.length; index += 1) {
    const char = body[index];
    if (char === "{" || char === "(" || char === "[" || char === "<") depth += 1;
    else if (char === "}" || char === ")" || char === "]" || (char === ">" && body[index - 1] !== "=")) depth -= 1;
    else if (char === separator && depth === 0) {
      parts.push(body.slice(from, index));
      from = index + 1;
    }
  }
  parts.push(body.slice(from));
  return parts.map((part) => part.trim()).filter((part) => part !== "");
}

function topProps(body: string): Map<string, string> {
  const props = new Map<string, string>();
  const trimmed = body.trim();
  if (!trimmed.startsWith("{") || !trimmed.endsWith("}")) return props;
  for (const part of splitTop(trimmed.slice(1, -1), ";")) {
    const match = /^(?:readonly\s+)?['"]?([A-Za-z_$][\w$]*)['"]?\??\s*:\s*([\s\S]+)$/.exec(part);
    if (match !== null) props.set(match[1]!, match[2]!.trim());
    else {
      const method = /^([A-Za-z_$][\w$]*)\??\s*[(<]/.exec(part);
      if (method !== null) props.set(method[1]!, "");
    }
  }
  return props;
}

function literals(type: string | undefined): string[] {
  if (type === undefined) return [];
  return [...type.matchAll(/'([^']*)'/g)].map((match) => match[1]!);
}

function leaves(source: string, body: string, seen = new Set<string>()): string[] {
  const out: string[] = [];
  for (const member of splitTop(body, "|")) {
    if (member.startsWith("{")) out.push(member);
    else if (/^[A-Za-z_$][\w$]*$/.test(member) && !seen.has(member)) {
      seen.add(member);
      const next = typeBody(source, member);
      if (next !== undefined) out.push(...leaves(source, next, seen));
    } else {
      for (const piece of splitTop(member, "&")) {
        if (piece.startsWith("{")) out.push(piece);
        else if (/^[A-Za-z_$][\w$]*$/.test(piece) && !seen.has(piece)) {
          seen.add(piece);
          const next = typeBody(source, piece);
          if (next !== undefined) out.push(...leaves(source, next, seen));
        }
      }
    }
  }
  return out;
}

function sorted(values: Iterable<string>): string[] {
  return [...new Set(values)].sort((lhs, rhs) => lhs.localeCompare(rhs, "en"));
}

export interface ClaudeWireCensus {
  requests: string[];
  messages: string[];
  hooks: string[];
  options: string[];
  functions: string[];
}

export function claudeWireCensus(declarations: string): ClaudeWireCensus {
  const source = stripComments(declarations);
  const requests = (() => {
    const body = typeBody(source, "SDKControlRequestInner");
    return body === undefined ? [] : leaves(source, body).flatMap((leaf) => literals(topProps(leaf).get("subtype")));
  })();
  const messages = (() => {
    const body = typeBody(source, "SDKMessage");
    if (body === undefined) return [];
    return leaves(source, body).flatMap((leaf) => {
      const props = topProps(leaf);
      const subtypes = literals(props.get("subtype"));
      return literals(props.get("type")).flatMap((type) => (subtypes.length === 0 ? [type] : subtypes.map((subtype) => `${type}/${subtype}`)));
    });
  })();
  const hooks = literals(/declare const HOOK_EVENTS: readonly \[([^\]]*)\]/.exec(source)?.[1]);
  const options = (() => {
    const body = typeBody(source, "Options");
    return body === undefined ? [] : [...topProps(body).keys()];
  })();
  const functions = [...source.matchAll(/(?:^|\n)export declare (?:async )?function ([A-Za-z_$][\w$]*)/g)].map((match) => match[1]!);
  return { requests: sorted(requests), messages: sorted(messages), hooks: sorted(hooks), options: sorted(options), functions: sorted(functions) };
}

export function helpFlags(help: string): string[] {
  const flags: string[] = [];
  for (const line of help.split("\n")) {
    const head = /^\s{0,4}((?:-[A-Za-z],?\s+)?--[A-Za-z][\w-]*(?:,\s*--[A-Za-z][\w-]*)*)/.exec(line);
    if (head === null) continue;
    for (const flag of head[1]!.matchAll(/--[A-Za-z][\w-]*/g)) flags.push(flag[0]);
  }
  return sorted(flags);
}

function varint(bytes: Uint8Array, at: number, end: number): [number, number] | undefined {
  let result = 0;
  let shift = 0;
  let position = at;
  for (;;) {
    if (position >= end || shift > 49) return undefined;
    const byte = bytes[position]!;
    position += 1;
    result += (byte & 0x7f) * 2 ** shift;
    if ((byte & 0x80) === 0) return [result, position];
    shift += 7;
  }
}

interface ProtoField {
  number: number;
  wire: number;
  value: number;
  end?: number;
}

function protoFields(bytes: Uint8Array, start: number, end: number): ProtoField[] | undefined {
  const fields: ProtoField[] = [];
  let position = start;
  while (position < end) {
    const tag = varint(bytes, position, end);
    if (tag === undefined) return undefined;
    const number = Math.floor(tag[0] / 8);
    const wire = tag[0] % 8;
    position = tag[1];
    if (number === 0) return undefined;
    if (wire === 0) {
      const value = varint(bytes, position, end);
      if (value === undefined) return undefined;
      fields.push({ number, wire, value: value[0] });
      position = value[1];
    } else if (wire === 2) {
      const length = varint(bytes, position, end);
      if (length === undefined || length[1] + length[0] > end) return undefined;
      fields.push({ number, wire, value: length[1], end: length[1] + length[0] });
      position = length[1] + length[0];
    } else if (wire === 1) {
      position += 8;
    } else if (wire === 5) {
      position += 4;
    } else {
      return undefined;
    }
  }
  return position === end ? fields : undefined;
}

export interface ProtoMethod {
  name: string;
  streaming: boolean;
}

const decoder = new TextDecoder();

function indexOfBytes(haystack: Uint8Array, needle: Uint8Array, from: number): number {
  const first = needle[0]!;
  outer: for (let index = haystack.indexOf(first, from); index !== -1 && index + needle.length <= haystack.length; index = haystack.indexOf(first, index + 1)) {
    for (let offset = 1; offset < needle.length; offset += 1) {
      if (haystack[index + offset] !== needle[offset]) continue outer;
    }
    return index;
  }
  return -1;
}

export function protoServiceMethods(binary: Uint8Array, file: string, service: string): ProtoMethod[] {
  const name = new TextEncoder().encode(file);
  for (let found = indexOfBytes(binary, name, 0); found !== -1; found = indexOfBytes(binary, name, found + 1)) {
    for (let back = 0; back <= 200 && found - back - 2 >= 0; back += 1) {
      const start = found - back;
      const length = back + name.length;
      if (length > 127 || binary[start - 1] !== length || binary[start - 2] !== 0x0a) continue;
      const methods = serviceIn(binary, start - 2, service);
      if (methods.length > 0) return methods;
    }
  }
  return [];
}

function serviceIn(binary: Uint8Array, start: number, service: string): ProtoMethod[] {
  let position = start;
  let last = 0;
  while (position < binary.length) {
    const tag = varint(binary, position, binary.length);
    if (tag === undefined) break;
    const number = Math.floor(tag[0] / 8);
    const wire = tag[0] % 8;
    if (number < 1 || number > 14 || number < last || (number === 1 && last !== 0)) break;
    if (wire === 0) {
      const value = varint(binary, tag[1], binary.length);
      if (value === undefined) break;
      position = value[1];
    } else if (wire === 2) {
      const length = varint(binary, tag[1], binary.length);
      if (length === undefined || length[1] + length[0] > binary.length) break;
      const end = length[1] + length[0];
      if (number === 6) {
        const methods = methodsOf(binary, length[1], end, service);
        if (methods !== undefined) return methods;
      }
      position = end;
    } else {
      break;
    }
    last = number;
  }
  return [];
}

function methodsOf(binary: Uint8Array, start: number, end: number, service: string): ProtoMethod[] | undefined {
  const fields = protoFields(binary, start, end);
  if (fields === undefined) return undefined;
  const text = (field: ProtoField): string => decoder.decode(binary.subarray(field.value, field.end));
  const named = fields.find((field) => field.number === 1 && field.wire === 2);
  if (named === undefined || text(named) !== service) return undefined;
  const methods: ProtoMethod[] = [];
  for (const field of fields) {
    if (field.number !== 2 || field.wire !== 2) continue;
    const inner = protoFields(binary, field.value, field.end!);
    if (inner === undefined) continue;
    const method = inner.find((candidate) => candidate.number === 1 && candidate.wire === 2);
    if (method === undefined) continue;
    methods.push({ name: text(method), streaming: inner.some((candidate) => candidate.number === 6 && candidate.wire === 0 && candidate.value !== 0) });
  }
  return methods;
}

export const AGY_SERVER_PROTO = "language_server_pb/language_server.proto";
export const AGY_SERVER_SERVICE = "LanguageServerService";

const AGY_HOOK_NAMES: Record<string, string> = {
  pre_tool_hook_args: "PreToolUse", post_tool_hook_args: "PostToolUse", pre_invocation_hook_args: "PreInvocation",
  post_invocation_hook_args: "PostInvocation", stop_hook_args: "Stop", session_start_hook_args: "SessionStart",
};

export function agyHookEvents(binary: Uint8Array): string[] {
  const events = new Set<string>();
  const marker = new TextEncoder().encode("_hook_args");
  for (let found = indexOfBytes(binary, marker, 0); found !== -1; found = indexOfBytes(binary, marker, found + 1)) {
    let start = found;
    while (start > 0 && /[a-z_]/.test(String.fromCharCode(binary[start - 1]!)) && found - start < 40) start -= 1;
    if (start > 0 && /[A-Za-z0-9]/.test(String.fromCharCode(binary[start - 1]!))) continue;
    const name = decoder.decode(binary.subarray(start, found + marker.length));
    if (!/^[a-z]+(?:_[a-z]+)*_hook_args$/.test(name)) continue;
    events.add(AGY_HOOK_NAMES[name] ?? name);
  }
  return sorted(events);
}

export interface AgyWireCensus {
  rpc: string[];
  hooks: string[];
}

export function agyWireCensus(binary: Uint8Array): AgyWireCensus {
  const methods = protoServiceMethods(binary, AGY_SERVER_PROTO, AGY_SERVER_SERVICE);
  return { rpc: sorted(methods.map((method) => method.name)), hooks: agyHookEvents(binary) };
}

export function censusDiff(before: readonly string[], after: readonly string[]): { added: string[]; removed: string[] } {
  const was = new Set(before);
  const now = new Set(after);
  return { added: after.filter((item) => !was.has(item)), removed: before.filter((item) => !now.has(item)) };
}
