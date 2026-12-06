export type VimMode = "insert" | "normal" | "visual" | "visualLine";

export interface VimBuffer {
  text: string;
  cursor: number;
}

export type VimEffect = "submit" | "historyPrevious" | "historyNext" | "historySearch" | "help";

interface Register {
  text: string;
  linewise: boolean;
}

interface Change {
  keys: string[];
  inserted?: string;
}

export interface VimState {
  mode: VimMode;
  pending: string[];
  register?: Register;
  anchor: number;
  lastFind?: { kind: "f" | "F" | "t" | "T"; char: string };
  lastChange?: Change;
  undo: VimBuffer[];
  insertStart?: { keys: string[]; text: string; cursor: number };
  lastInsert?: { char: string; at: number };
}

export interface VimResult {
  state: VimState;
  buffer?: VimBuffer;
  selection?: [number, number];
  effect?: VimEffect;
  handled: boolean;
}

export function newVimState(mode: VimMode = "insert"): VimState {
  return { mode, pending: [], anchor: 0, undo: [] };
}

export const VIM_MODE_LABELS: Readonly<Record<VimMode, string>> = {
  insert: "-- INSERT --", normal: "", visual: "-- VISUAL --", visualLine: "-- VISUAL LINE --",
};

const UNDO_LIMIT = 100;
const COUNT_LIMIT = 10_000;

function lineStart(text: string, index: number): number {
  if (index <= 0) return 0;
  return text.lastIndexOf("\n", index - 1) + 1;
}

function lineEnd(text: string, index: number): number {
  const next = text.indexOf("\n", index);
  return next === -1 ? text.length : next;
}

function clampNormal(text: string, cursor: number): number {
  const start = lineStart(text, cursor);
  const end = lineEnd(text, cursor);
  if (end === start) return start;
  return Math.max(start, Math.min(cursor, end - 1));
}

type CharClass = 0 | 1 | 2;

function charClass(char: string | undefined, bigWord: boolean): CharClass {
  if (char === undefined || /\s/.test(char)) return 0;
  if (bigWord) return 1;
  return /[\p{L}\p{N}_]/u.test(char) ? 1 : 2;
}

function nextWordStart(text: string, from: number, bigWord: boolean): number {
  let index = from;
  const start = charClass(text[index], bigWord);
  if (start !== 0) while (index < text.length && charClass(text[index], bigWord) === start) index += 1;
  while (index < text.length && charClass(text[index], bigWord) === 0) index += 1;
  return index;
}

function previousWordStart(text: string, from: number, bigWord: boolean): number {
  let index = from - 1;
  while (index > 0 && charClass(text[index], bigWord) === 0) index -= 1;
  const kind = charClass(text[index], bigWord);
  while (index > 0 && charClass(text[index - 1], bigWord) === kind && kind !== 0) index -= 1;
  return Math.max(0, index);
}

function wordEnd(text: string, from: number, bigWord: boolean): number {
  let index = from + 1;
  while (index < text.length && charClass(text[index], bigWord) === 0) index += 1;
  const kind = charClass(text[index], bigWord);
  while (index + 1 < text.length && charClass(text[index + 1], bigWord) === kind && kind !== 0) index += 1;
  return Math.min(index, Math.max(0, text.length - 1));
}

function firstNonBlank(text: string, index: number): number {
  let cursor = lineStart(text, index);
  const end = lineEnd(text, index);
  while (cursor < end && /[ \t]/.test(text[cursor]!)) cursor += 1;
  return cursor;
}

function lineOf(text: string, index: number): { line: number; column: number } {
  const before = text.slice(0, index);
  const line = before.split("\n").length - 1;
  return { line, column: index - lineStart(text, index) };
}

function lineCount(text: string): number {
  return text.split("\n").length;
}

function startOfLine(text: string, line: number): number {
  let index = 0;
  for (let current = 0; current < line; current += 1) {
    const next = text.indexOf("\n", index);
    if (next === -1) return index;
    index = next + 1;
  }
  return index;
}

function verticalMove(text: string, cursor: number, delta: number): number | undefined {
  const { line, column } = lineOf(text, cursor);
  const target = line + delta;
  if (target < 0 || target >= lineCount(text)) return undefined;
  const start = startOfLine(text, target);
  return Math.min(start + column, lineEnd(text, start));
}

const PAIRS: Readonly<Record<string, [string, string]>> = {
  "(": ["(", ")"], ")": ["(", ")"], b: ["(", ")"], "[": ["[", "]"], "]": ["[", "]"],
  "{": ["{", "}"], "}": ["{", "}"], B: ["{", "}"], "<": ["<", ">"], ">": ["<", ">"],
};

function textObject(text: string, cursor: number, around: boolean, object: string): [number, number] | undefined {
  if (object === "w" || object === "W") {
    const big = object === "W";
    const kind = charClass(text[cursor], big);
    let start = cursor;
    let end = cursor;
    while (start > 0 && charClass(text[start - 1], big) === kind && text[start - 1] !== "\n") start -= 1;
    while (end < text.length && charClass(text[end], big) === kind && text[end] !== "\n") end += 1;
    if (around) while (end < text.length && /[ \t]/.test(text[end]!)) end += 1;
    return [start, end];
  }
  if (object === "\"" || object === "'" || object === "`") {
    const startOfThisLine = lineStart(text, cursor);
    const endOfThisLine = lineEnd(text, cursor);
    const line = text.slice(startOfThisLine, endOfThisLine);
    const column = cursor - startOfThisLine;
    const positions: number[] = [];
    for (let index = 0; index < line.length; index += 1) if (line[index] === object && line[index - 1] !== "\\") positions.push(index);
    for (let index = 0; index + 1 < positions.length; index += 2) {
      const open = positions[index]!;
      const close = positions[index + 1]!;
      if (column >= open && column <= close) {
        return around ? [startOfThisLine + open, startOfThisLine + close + 1] : [startOfThisLine + open + 1, startOfThisLine + close];
      }
    }
    return undefined;
  }
  const pair = PAIRS[object];
  if (pair === undefined) return undefined;
  const [open, close] = pair;
  let depth = 0;
  let left = cursor;
  if (text[cursor] !== open) {
    for (left = cursor - (text[cursor] === close ? 1 : 0); left >= 0; left -= 1) {
      if (text[left] === close) depth += 1;
      else if (text[left] === open) {
        if (depth === 0) break;
        depth -= 1;
      }
    }
  }
  if (left < 0) return undefined;
  depth = 0;
  let right = left + 1;
  for (; right < text.length; right += 1) {
    if (text[right] === open) depth += 1;
    else if (text[right] === close) {
      if (depth === 0) break;
      depth -= 1;
    }
  }
  if (right >= text.length) return undefined;
  return around ? [left, right + 1] : [left + 1, right];
}

interface Motion {
  target: number;
  inclusive: boolean;
  linewise: boolean;
  effect?: VimEffect;
}

function snapshot(state: VimState, buffer: VimBuffer): VimState {
  return { ...state, undo: [...state.undo, { ...buffer }].slice(-UNDO_LIMIT) };
}

function normalSelection(text: string, cursor: number): [number, number] {
  const at = clampNormal(text, cursor);
  return text[at] === undefined || text[at] === "\n" ? [at, at] : [at, at + 1];
}

function result(state: VimState, buffer: VimBuffer, changed: boolean, effect?: VimEffect): VimResult {
  const cursor = state.mode === "normal" ? clampNormal(buffer.text, buffer.cursor) : buffer.cursor;
  const next = { text: buffer.text, cursor };
  let selection: [number, number] | undefined;
  if (state.mode === "normal") selection = normalSelection(next.text, cursor);
  else if (state.mode === "visual") selection = [Math.min(state.anchor, cursor), Math.max(state.anchor, cursor) + 1];
  else if (state.mode === "visualLine") {
    selection = [lineStart(next.text, Math.min(state.anchor, cursor)), lineEnd(next.text, Math.max(state.anchor, cursor))];
  }
  return { state, ...(changed || state.mode !== "insert" ? { buffer: next } : {}), ...(selection !== undefined ? { selection } : {}), ...(effect !== undefined ? { effect } : {}), handled: true };
}

function parseCount(keys: string[]): { count: number; rest: string[] } {
  let index = 0;
  let digits = "";
  while (index < keys.length && /^[0-9]$/.test(keys[index]!) && !(digits === "" && keys[index] === "0")) {
    digits += keys[index];
    index += 1;
  }
  return { count: digits === "" ? 1 : Math.min(COUNT_LIMIT, Number(digits)), rest: keys.slice(index) };
}

function motion(keys: string[], buffer: VimBuffer, count: number, state: VimState): Motion | "more" | undefined {
  const { text, cursor } = buffer;
  const key = keys[0];
  if (key === undefined) return "more";
  const repeat = (step: (from: number) => number): number => {
    let at = cursor;
    for (let index = 0; index < count; index += 1) at = step(at);
    return at;
  };
  switch (key) {
    case "h": return { target: Math.max(lineStart(text, cursor), cursor - count), inclusive: false, linewise: false };
    case "l": return { target: Math.min(lineEnd(text, cursor), cursor + count), inclusive: false, linewise: false };
    case "j":
    case "k": {
      const target = verticalMove(text, cursor, key === "j" ? count : -count);
      if (target === undefined) return { target: cursor, inclusive: false, linewise: true, effect: key === "j" ? "historyNext" : "historyPrevious" };
      return { target, inclusive: false, linewise: true };
    }
    case "w": case "W": return { target: repeat((from) => nextWordStart(text, from, key === "W")), inclusive: false, linewise: false };
    case "b": case "B": return { target: repeat((from) => previousWordStart(text, from, key === "B")), inclusive: false, linewise: false };
    case "e": case "E": return { target: repeat((from) => wordEnd(text, from, key === "E")), inclusive: true, linewise: false };
    case "0": return { target: lineStart(text, cursor), inclusive: false, linewise: false };
    case "^": return { target: firstNonBlank(text, cursor), inclusive: false, linewise: false };
    case "$": {
      const target = verticalMove(text, cursor, count - 1) ?? cursor;
      return { target: Math.max(lineStart(text, target), lineEnd(text, target) - 1), inclusive: true, linewise: false };
    }
    case "G": {
      const line = count > 1 || keys.length > 1 ? Math.min(count, lineCount(text)) - 1 : lineCount(text) - 1;
      return { target: firstNonBlank(text, startOfLine(text, line)), inclusive: false, linewise: true };
    }
    case "g": {
      const next = keys[1];
      if (next === undefined) return "more";
      if (next === "g") return { target: firstNonBlank(text, startOfLine(text, Math.min(count, lineCount(text)) - 1)), inclusive: false, linewise: true };
      if (next === "j" || next === "k") return motion([next], buffer, count, state);
      return undefined;
    }
    case "f": case "F": case "t": case "T": {
      const char = keys[1];
      if (char === undefined) return "more";
      return findMotion(text, cursor, key, char, count);
    }
    case ";": case ",": {
      const find = state.lastFind;
      if (find === undefined) return undefined;
      const reverse: Record<string, "f" | "F" | "t" | "T"> = { f: "F", F: "f", t: "T", T: "t" };
      return findMotion(text, cursor, key === ";" ? find.kind : reverse[find.kind]!, find.char, count, true);
    }
    default:
      return undefined;
  }
}

function findMotion(text: string, cursor: number, kind: string, char: string, count: number, repeat = false): Motion {
  const start = lineStart(text, cursor);
  const end = lineEnd(text, cursor);
  let at = cursor;
  for (let index = 0; index < count; index += 1) {
    if (kind === "f" || kind === "t") {
      const from = at + (kind === "t" && repeat && index === 0 ? 2 : 1);
      const found = text.indexOf(char, from);
      if (found === -1 || found >= end) return { target: cursor, inclusive: true, linewise: false };
      at = found;
    } else {
      const from = at - (kind === "T" && repeat && index === 0 ? 2 : 1);
      const found = from < start ? -1 : text.lastIndexOf(char, from);
      if (found === -1 || found < start) return { target: cursor, inclusive: false, linewise: false };
      at = found;
    }
  }
  if (kind === "t") at -= 1;
  if (kind === "T") at += 1;
  return { target: at, inclusive: kind === "f" || kind === "t", linewise: false };
}

function rangeOf(text: string, cursor: number, move: Motion): { start: number; end: number; linewise: boolean } {
  if (move.linewise) {
    const first = Math.min(cursor, move.target);
    const last = Math.max(cursor, move.target);
    return { start: lineStart(text, first), end: lineEnd(text, last), linewise: true };
  }
  const start = Math.min(cursor, move.target);
  const end = Math.max(cursor, move.target) + (move.inclusive ? 1 : 0);
  return { start, end: Math.min(end, text.length), linewise: false };
}


export function vimKeyName(event: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): string | undefined {
  if (event.ctrlKey || event.metaKey || event.altKey) return undefined;
  switch (event.key) {
    case "Escape": return "escape";
    case "Enter": return event.shiftKey ? undefined : "enter";
    case "ArrowLeft": return "h";
    case "ArrowRight": return "l";
    case "ArrowUp": return "k";
    case "ArrowDown": return "j";
    case "Backspace": return "h";
    default: return event.key.length === 1 ? event.key : undefined;
  }
}

function linewiseDeleteRange(text: string, start: number, end: number): [number, number] {
  if (end < text.length) return [start, end + 1];
  if (start > 0) return [start - 1, end];
  return [start, end];
}

export function vimKey(state: VimState, buffer: VimBuffer, key: string, options: { remaps?: Readonly<Record<string, string>>; now?: number } = {}): VimResult {
  if (state.mode === "insert") return insertKey(state, buffer, key, options);
  const keys = [...state.pending, key];
  if (key === "escape") {
    const cleared: VimState = { ...state, pending: [], mode: "normal" };
    return result(cleared, buffer, false);
  }
  const outcome = state.mode === "normal" ? normalKeys(state, buffer, keys) : visualKeys(state, buffer, keys);
  if (outcome === "more") return { state: { ...state, pending: keys }, handled: true };
  if (outcome === undefined) return result({ ...state, pending: [] }, buffer, false);
  return outcome;
}

function insertKey(state: VimState, buffer: VimBuffer, key: string, options: { remaps?: Readonly<Record<string, string>>; now?: number }): VimResult {
  const now = options.now ?? Date.now();
  if (key === "escape") return leaveInsert(state, buffer);
  if (key.length === 1) {
    const previous = state.lastInsert;
    if (previous !== undefined && now - previous.at <= 1_000 && options.remaps?.[`${previous.char}${key}`] === "<Esc>"
      && buffer.cursor > 0 && buffer.text[buffer.cursor - 1] === previous.char) {
      const text = buffer.text.slice(0, buffer.cursor - 1) + buffer.text.slice(buffer.cursor);
      return leaveInsert({ ...state, lastInsert: undefined }, { text, cursor: buffer.cursor - 1 });
    }
    return { state: { ...state, lastInsert: { char: key, at: now } }, handled: false };
  }
  return { state: { ...state, lastInsert: undefined }, handled: false };
}

function leaveInsert(state: VimState, buffer: VimBuffer): VimResult {
  let lastChange = state.lastChange;
  const start = state.insertStart;
  if (start !== undefined) {
    const before = start.text;
    const prefix = Math.min(start.cursor, buffer.text.length);
    const suffixLength = before.length - start.cursor;
    const inserted = buffer.text.slice(prefix, buffer.text.length - suffixLength);
    lastChange = { keys: start.keys, ...(inserted !== "" ? { inserted } : {}) };
  }
  const next: VimState = { ...state, mode: "normal", pending: [], insertStart: undefined, lastInsert: undefined, ...(lastChange !== undefined ? { lastChange } : {}) };
  return result(next, { text: buffer.text, cursor: Math.max(lineStart(buffer.text, buffer.cursor), buffer.cursor - 1) }, true);
}

function enterInsert(state: VimState, buffer: VimBuffer, keys: string[], cursor: number, text = buffer.text): VimResult {
  const next: VimState = { ...state, mode: "insert", pending: [], insertStart: { keys, text, cursor } };
  return { state: next, buffer: { text, cursor }, selection: [cursor, cursor], handled: true };
}

function normalKeys(state: VimState, buffer: VimBuffer, keys: string[]): VimResult | "more" | undefined {
  const { count, rest } = parseCount(keys);
  const first = rest[0];
  if (first === undefined) return "more";
  const { text, cursor } = buffer;
  const change = (next: VimBuffer, register?: Register, extra: Partial<VimState> = {}): VimResult => {
    const saved = snapshot(state, buffer);
    return result({ ...saved, pending: [], lastChange: { keys }, ...(register !== undefined ? { register } : {}), ...extra }, next, true);
  };

  switch (first) {
    case "enter": return result({ ...state, pending: [] }, buffer, false, "submit");
    case "/": return result({ ...state, pending: [] }, buffer, false, "historySearch");
    case "?": return result({ ...state, pending: [] }, buffer, false, "help");
    case "i": return enterInsert(snapshot(state, buffer), buffer, keys, cursor);
    case "a": return enterInsert(snapshot(state, buffer), buffer, keys, Math.min(lineEnd(text, cursor), cursor + (text[cursor] === undefined || text[cursor] === "\n" ? 0 : 1)));
    case "I": return enterInsert(snapshot(state, buffer), buffer, keys, firstNonBlank(text, cursor));
    case "A": return enterInsert(snapshot(state, buffer), buffer, keys, lineEnd(text, cursor));
    case "o": {
      const end = lineEnd(text, cursor);
      return enterInsert(snapshot(state, buffer), buffer, keys, end + 1, `${text.slice(0, end)}\n${text.slice(end)}`);
    }
    case "O": {
      const start = lineStart(text, cursor);
      return enterInsert(snapshot(state, buffer), buffer, keys, start, `${text.slice(0, start)}\n${text.slice(start)}`);
    }
    case "v": return result({ ...state, pending: [], mode: "visual", anchor: cursor }, buffer, false);
    case "V": return result({ ...state, pending: [], mode: "visualLine", anchor: cursor }, buffer, false);
    case "u": {
      const previous = state.undo.at(-1);
      if (previous === undefined) return result({ ...state, pending: [] }, buffer, false);
      return result({ ...state, pending: [], undo: state.undo.slice(0, -1) }, previous, true);
    }
    case ".": {
      const last = state.lastChange;
      if (last === undefined) return result({ ...state, pending: [] }, buffer, false);
      return replay(state, buffer, last);
    }
    case "x": {
      const end = Math.min(lineEnd(text, cursor), cursor + count);
      if (end <= cursor) return result({ ...state, pending: [] }, buffer, false);
      return change({ text: text.slice(0, cursor) + text.slice(end), cursor }, { text: text.slice(cursor, end), linewise: false });
    }
    case "s": {
      const end = Math.min(lineEnd(text, cursor), cursor + count);
      return enterInsert({ ...snapshot(state, buffer), register: { text: text.slice(cursor, end), linewise: false } }, buffer, keys, cursor, text.slice(0, cursor) + text.slice(end));
    }
    case "S": return normalKeys(state, buffer, [...(count > 1 ? String(count).split("") : []), "c", "c"]);
    case "D": return normalKeys(state, buffer, ["d", "$"]);
    case "C": return normalKeys(state, buffer, ["c", "$"]);
    case "Y": return normalKeys(state, buffer, [...(count > 1 ? String(count).split("") : []), "y", "y"]);
    case "J": {
      let joined = text;
      let at = cursor;
      for (let index = 0; index < Math.max(1, count - 1); index += 1) {
        const end = lineEnd(joined, at);
        if (end >= joined.length) break;
        let next = end + 1;
        while (next < joined.length && /[ \t]/.test(joined[next]!)) next += 1;
        const glue = next >= joined.length || joined[next] === "\n" || joined[next] === ")" ? "" : " ";
        joined = joined.slice(0, end) + glue + joined.slice(next);
        at = end;
      }
      return joined === text ? result({ ...state, pending: [] }, buffer, false) : change({ text: joined, cursor: at });
    }
    case "r": {
      const char = rest[1];
      if (char === undefined) return "more";
      const end = cursor + count;
      if (end > lineEnd(text, cursor) || char.length !== 1) return result({ ...state, pending: [] }, buffer, false);
      return change({ text: text.slice(0, cursor) + char.repeat(count) + text.slice(end), cursor: end - 1 });
    }
    case "~": {
      const end = Math.min(lineEnd(text, cursor), cursor + count);
      const toggled = [...text.slice(cursor, end)].map((char) => (char === char.toUpperCase() ? char.toLowerCase() : char.toUpperCase())).join("");
      return change({ text: text.slice(0, cursor) + toggled + text.slice(end), cursor: Math.min(end, Math.max(cursor, lineEnd(text, cursor) - 1)) });
    }
    case "p":
    case "P": {
      const register = state.register;
      if (register === undefined) return result({ ...state, pending: [] }, buffer, false);
      const body = register.text.repeat(count);
      if (register.linewise) {
        const at = first === "p" ? lineEnd(text, cursor) : lineStart(text, cursor);
        const inserted = first === "p" ? `\n${body.replace(/\n$/, "")}` : `${body.replace(/\n$/, "")}\n`;
        const nextText = text.slice(0, at) + inserted + text.slice(at);
        return change({ text: nextText, cursor: first === "p" ? at + 1 : at });
      }
      const at = first === "p" && text[cursor] !== undefined && text[cursor] !== "\n" ? cursor + 1 : cursor;
      return change({ text: text.slice(0, at) + body + text.slice(at), cursor: at + body.length - 1 });
    }
    case ">":
    case "<": {
      if (rest[1] === undefined) return "more";
      if (rest[1] !== first) return undefined;
      const start = lineStart(text, cursor);
      const lastLine = verticalMove(text, cursor, count - 1) ?? startOfLine(text, lineCount(text) - 1);
      return change(shiftLines(text, start, lineEnd(text, lastLine), first === ">"));
    }
    case "d":
    case "c":
    case "y":
      return operator(state, buffer, keys, first, count, rest.slice(1));
    default: {
      const move = motion(rest, buffer, count, state);
      if (move === "more" || move === undefined) return move;
      const lastFind = rest[0] === "f" || rest[0] === "F" || rest[0] === "t" || rest[0] === "T"
        ? { kind: rest[0] as "f" | "F" | "t" | "T", char: rest[1]! } : state.lastFind;
      const next = { ...state, pending: [], ...(lastFind !== undefined ? { lastFind } : {}) };
      return result(next, { text, cursor: move.target }, false, move.effect);
    }
  }
}

function shiftLines(text: string, start: number, end: number, right: boolean): VimBuffer {
  const lines = text.slice(start, end).split("\n").map((line) => (right ? (line === "" ? line : `  ${line}`) : line.replace(/^ {1,2}|^\t/, "")));
  const body = lines.join("\n");
  const nextText = text.slice(0, start) + body + text.slice(end);
  return { text: nextText, cursor: firstNonBlank(nextText, start) };
}

function operator(state: VimState, buffer: VimBuffer, keys: string[], op: string, count: number, after: string[]): VimResult | "more" | undefined {
  const { text, cursor } = buffer;
  if (after.length === 0) return "more";
  const inner = parseCount(after);
  const total = Math.min(COUNT_LIMIT, count * inner.count);
  const target = inner.rest;
  if (target.length === 0) return "more";
  let range: { start: number; end: number; linewise: boolean } | undefined;
  if (target[0] === op) {
    const start = lineStart(text, cursor);
    const lastLine = verticalMove(text, cursor, total - 1) ?? startOfLine(text, lineCount(text) - 1);
    range = { start, end: lineEnd(text, lastLine), linewise: true };
  } else if (target[0] === "i" || target[0] === "a") {
    if (target[1] === undefined) return "more";
    const object = textObject(text, cursor, target[0] === "a", target[1]);
    if (object === undefined) return undefined;
    range = { start: object[0], end: object[1], linewise: false };
  } else {
    const motionKeys = op === "c" && (target[0] === "w" || target[0] === "W") && charClass(text[cursor], target[0] === "W") !== 0
      ? [target[0] === "w" ? "e" : "E", ...target.slice(1)] : target;
    const move = motion(motionKeys, buffer, total, state);
    if (move === "more" || move === undefined) return move;
    if (move.effect !== undefined) return undefined;
    range = rangeOf(text, cursor, move);
    if ((motionKeys[0] === "w" || motionKeys[0] === "W") && !range.linewise) range.end = Math.min(range.end, Math.max(lineEnd(text, cursor), range.start));
  }
  const register: Register = { text: text.slice(range.start, range.end) + (range.linewise ? "\n" : ""), linewise: range.linewise };
  if (op === "y") {
    return result({ ...state, pending: [], register }, { text, cursor: range.linewise ? cursor : range.start }, false);
  }
  const saved = snapshot(state, buffer);
  if (op === "d") {
    const [start, end] = range.linewise ? linewiseDeleteRange(text, range.start, range.end) : [range.start, range.end];
    const nextText = text.slice(0, start) + text.slice(end);
    const nextCursor = range.linewise ? firstNonBlank(nextText, Math.min(start, nextText.length)) : start;
    return result({ ...saved, pending: [], register, lastChange: { keys } }, { text: nextText, cursor: nextCursor }, true);
  }
  const nextText = text.slice(0, range.start) + text.slice(range.end);
  return enterInsert({ ...saved, register }, buffer, keys, range.start, nextText);
}

function visualKeys(state: VimState, buffer: VimBuffer, keys: string[]): VimResult | "more" | undefined {
  const { text, cursor } = buffer;
  const linewise = state.mode === "visualLine";
  const low = Math.min(state.anchor, cursor);
  const high = Math.max(state.anchor, cursor);
  const start = linewise ? lineStart(text, low) : low;
  const end = linewise ? lineEnd(text, high) : Math.min(text.length, high + 1);
  const selected = text.slice(start, end);
  const { count, rest } = parseCount(keys);
  const first = rest[0];
  if (first === undefined) return "more";
  const toNormal = (next: VimBuffer, register?: Register, changed = true): VimResult => {
    const saved = changed ? snapshot(state, buffer) : state;
    return result({ ...saved, mode: "normal", pending: [], ...(register !== undefined ? { register } : {}), ...(changed ? { lastChange: { keys } } : {}) }, next, changed);
  };
  const deleteSelection = (lines: boolean): VimResult => {
    const from = lines ? lineStart(text, low) : start;
    const to = lines ? lineEnd(text, high) : end;
    const [cutStart, cutEnd] = lines ? linewiseDeleteRange(text, from, to) : [from, to];
    const nextText = text.slice(0, cutStart) + text.slice(cutEnd);
    return toNormal({ text: nextText, cursor: lines ? firstNonBlank(nextText, Math.min(cutStart, nextText.length)) : from }, { text: text.slice(from, to) + (lines ? "\n" : ""), linewise: lines });
  };
  switch (first) {
    case "v": return result({ ...state, pending: [], mode: state.mode === "visual" ? "normal" : "visual" }, buffer, false);
    case "V": return result({ ...state, pending: [], mode: state.mode === "visualLine" ? "normal" : "visualLine" }, buffer, false);
    case "o": return result({ ...state, pending: [], anchor: cursor }, { text, cursor: state.anchor }, false);
    case "x": case "d": return deleteSelection(linewise);
    case "X": case "D": return deleteSelection(true);
    case "y": return toNormal({ text, cursor: start }, { text: selected + (linewise ? "\n" : ""), linewise }, false);
    case "Y": return toNormal({ text, cursor: lineStart(text, low) }, { text: text.slice(lineStart(text, low), lineEnd(text, high)) + "\n", linewise: true }, false);
    case "c": case "s": {
      const nextText = text.slice(0, start) + text.slice(end);
      return enterInsert({ ...snapshot(state, buffer), register: { text: selected, linewise } }, buffer, keys, start, nextText);
    }
    case "C": case "S": case "R": {
      const from = lineStart(text, low);
      const to = lineEnd(text, high);
      return enterInsert({ ...snapshot(state, buffer), register: { text: text.slice(from, to) + "\n", linewise: true } }, buffer, keys, from, text.slice(0, from) + text.slice(to));
    }
    case "r": {
      const char = rest[1];
      if (char === undefined) return "more";
      const replaced = [...selected].map((part) => (part === "\n" ? part : char)).join("");
      return toNormal({ text: text.slice(0, start) + replaced + text.slice(end), cursor: start });
    }
    case "~": case "u": case "U": {
      const mapped = [...selected].map((char) => (first === "u" ? char.toLowerCase() : first === "U" ? char.toUpperCase()
        : char === char.toUpperCase() ? char.toLowerCase() : char.toUpperCase())).join("");
      return toNormal({ text: text.slice(0, start) + mapped + text.slice(end), cursor: start });
    }
    case "p": case "P": {
      const register = state.register;
      if (register === undefined) return result({ ...state, pending: [], mode: "normal" }, buffer, false);
      const plain = register.linewise ? register.text.replace(/\n$/, "") : register.text;
      const body = register.linewise && !linewise ? `\n${plain}\n` : plain;
      return toNormal({ text: text.slice(0, start) + body + text.slice(end), cursor: start }, { text: selected + (linewise ? "\n" : ""), linewise });
    }
    case ">": case "<": return toNormal(shiftLines(text, lineStart(text, low), lineEnd(text, high), first === ">"));
    case "J": {
      const joined = selected.replace(/\n[ \t]*/g, " ");
      return toNormal({ text: text.slice(0, start) + joined + text.slice(end), cursor: start });
    }
    case "i": case "a": {
      if (rest[1] === undefined) return "more";
      const object = textObject(text, cursor, first === "a", rest[1]);
      if (object === undefined) return undefined;
      return result({ ...state, pending: [], anchor: object[0] }, { text, cursor: Math.max(object[0], object[1] - 1) }, false);
    }
    default: {
      const move = motion(rest, buffer, count, state);
      if (move === "more" || move === undefined) return move;
      return result({ ...state, pending: [] }, { text, cursor: move.target }, false);
    }
  }
}

function replay(state: VimState, buffer: VimBuffer, change: Change): VimResult {
  let current: VimResult = { state: { ...state, pending: [] }, buffer, handled: true };
  for (const key of change.keys) {
    const next = vimKey(current.state, current.buffer ?? buffer, key);
    current = { ...next, buffer: next.buffer ?? current.buffer ?? buffer };
  }
  if (current.state.mode === "insert") {
    const at = current.buffer?.cursor ?? buffer.cursor;
    const text = current.buffer?.text ?? buffer.text;
    const inserted = change.inserted ?? "";
    const typed = { text: text.slice(0, at) + inserted + text.slice(at), cursor: at + inserted.length };
    const left = leaveInsert(current.state, typed);
    return { ...left, state: { ...left.state, lastChange: change } };
  }
  return { ...current, state: { ...current.state, lastChange: change } };
}
