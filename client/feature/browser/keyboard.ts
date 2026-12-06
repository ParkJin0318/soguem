import type { BrowserInput } from "../../../shared/protocol/browser.ts";

export interface KeyLike {
  key: string;
  code: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
}

const NAMED: Record<string, { text?: string; keyCode: number }> = {
  Enter: { text: "\r", keyCode: 13 }, Tab: { text: "\t", keyCode: 9 }, Backspace: { keyCode: 8 }, Escape: { keyCode: 27 },
  ArrowLeft: { keyCode: 37 }, ArrowUp: { keyCode: 38 }, ArrowRight: { keyCode: 39 }, ArrowDown: { keyCode: 40 },
  Delete: { keyCode: 46 }, Home: { keyCode: 36 }, End: { keyCode: 35 }, PageUp: { keyCode: 33 }, PageDown: { keyCode: 34 },
  Shift: { keyCode: 16 }, Control: { keyCode: 17 }, Alt: { keyCode: 18 }, Meta: { keyCode: 91 }, CapsLock: { keyCode: 20 },
};

const CODES: Record<string, number> = {
  Space: 32, Minus: 189, Equal: 187, BracketLeft: 219, BracketRight: 221, Backslash: 220, Semicolon: 186, Quote: 222,
  Backquote: 192, Comma: 188, Period: 190, Slash: 191, IntlBackslash: 226,
};

export function keyCodeOf(event: KeyLike): number {
  const { code } = event;
  if (/^Key[A-Z]$/.test(code)) return code.charCodeAt(3);
  if (/^Digit[0-9]$/.test(code)) return 48 + Number(code[5]);
  if (/^Numpad[0-9]$/.test(code)) return 96 + Number(code[6]);
  if (/^F([1-9]|1[0-2])$/.test(code)) return 111 + Number(code.slice(1));
  return CODES[code] ?? NAMED[event.key]?.keyCode ?? 0;
}

export function modifiersOf(event: Pick<KeyLike, "altKey" | "ctrlKey" | "metaKey" | "shiftKey">): number {
  return (event.altKey ? 1 : 0) | (event.ctrlKey ? 2 : 0) | (event.metaKey ? 4 : 0) | (event.shiftKey ? 8 : 0);
}

export function editCommands(event: KeyLike): string[] | undefined {
  if (!event.metaKey || event.ctrlKey) return undefined;
  const shift = event.shiftKey;
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  switch (key) {
    case "a": return shift ? undefined : ["selectAll"];
    case "z": return [shift ? "redo" : "undo"];
    case "ArrowLeft": return [shift ? "moveToBeginningOfLineAndModifySelection" : "moveToBeginningOfLine"];
    case "ArrowRight": return [shift ? "moveToEndOfLineAndModifySelection" : "moveToEndOfLine"];
    case "ArrowUp": return [shift ? "moveToBeginningOfDocumentAndModifySelection" : "moveToBeginningOfDocument"];
    case "ArrowDown": return [shift ? "moveToEndOfDocumentAndModifySelection" : "moveToEndOfDocument"];
    case "Backspace": return ["deleteToBeginningOfLine"];
    default: return undefined;
  }
}

export function keyInput(event: KeyLike, phase: "down" | "up"): BrowserInput | null {
  const commands = phase === "down" ? editCommands(event) : undefined;
  if (event.metaKey && phase === "down" && commands === undefined) return null;
  const printable = Array.from(event.key).length === 1;
  const text = phase === "down" && !event.metaKey && !event.ctrlKey ? (NAMED[event.key]?.text ?? (printable ? event.key : undefined)) : undefined;
  const modifiers = modifiersOf(event);
  return {
    type: "key",
    event: phase === "up" ? "keyUp" : text !== undefined ? "keyDown" : "rawKeyDown",
    key: event.key.slice(0, 32), code: event.code.slice(0, 32), keyCode: keyCodeOf(event),
    ...(text !== undefined ? { text } : {}),
    ...(modifiers !== 0 ? { modifiers } : {}),
    ...(commands !== undefined ? { commands } : {}),
  };
}
