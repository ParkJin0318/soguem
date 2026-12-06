export type KeyContext = "Global" | "Chat" | "Autocomplete" | "Task";

export interface KeyBindingBlock {
  context: string;
  bindings: Readonly<Record<string, string | null>>;
}

const DEFAULT_KEY_BINDINGS: readonly KeyBindingBlock[] = [
  {
    context: "Global",
    bindings: {
      "ctrl+c": "app:interrupt", "ctrl+d": "app:exit", "ctrl+t": "app:toggleTodos", "ctrl+o": "app:toggleTranscript",
      "ctrl+r": "history:search",
    },
  },
  {
    context: "Chat",
    bindings: {
      escape: "chat:cancel", "ctrl+l": "chat:clearInput", "ctrl+x ctrl+k": "chat:killAgents", "shift+tab": "chat:cycleMode",
      "meta+p": "chat:modelPicker", "meta+o": "chat:fastMode", enter: "chat:submit", "ctrl+x enter": "chat:queueSubmit",
      "ctrl+x ctrl+s": "chat:sendNow", "ctrl+enter": "chat:sendNow", "ctrl+j": "chat:newline", up: "history:previous",
      down: "history:next", "ctrl+_": "chat:undo", "ctrl+-": "chat:undo", "ctrl+shift+-": "chat:undo", "ctrl+shift+_": "chat:undo",
      "ctrl+x ctrl+e": "chat:externalEditor", "ctrl+g": "chat:externalEditor", "ctrl+s": "chat:stash",
      "cmd+enter": "chat:queueSubmit", "shift+cmd+m": "chat:modeMenu", "shift+cmd+i": "chat:modelPicker", "shift+cmd+e": "chat:effortMenu",
      "meta+cmd+f": "chat:fastMode", "cmd+u": "chat:attachFiles",
    },
  },
  {
    context: "Autocomplete",
    bindings: { tab: "autocomplete:accept", escape: "autocomplete:dismiss", up: "autocomplete:previous", down: "autocomplete:next" },
  },
  { context: "Task", bindings: { "ctrl+x ctrl+b": "task:background", "ctrl+b": "task:background" } },
];

const RESERVED: ReadonlySet<string> = new Set(["ctrl+c", "ctrl+d", "ctrl+m", "ctrl+[", "ctrl+i", "ctrl+h"]);

export type Keymap = ReadonlyMap<string, ReadonlyMap<string, string>>;

export function keymap(user: readonly KeyBindingBlock[]): Keymap {
  const contexts = new Map<string, Map<string, string>>();
  const apply = (block: KeyBindingBlock, isUser: boolean) => {
    let table = contexts.get(block.context);
    if (table === undefined) contexts.set(block.context, (table = new Map()));
    for (const [keys, action] of Object.entries(block.bindings)) {
      const normalized = normalizeSequence(keys);
      if (normalized === undefined || (isUser && RESERVED.has(normalized))) continue;
      if (action === null) table.delete(normalized);
      else table.set(normalized, action);
    }
  };
  for (const block of DEFAULT_KEY_BINDINGS) apply(block, false);
  for (const block of user) apply(block, true);
  return contexts;
}

const MODIFIER_ORDER = ["ctrl", "shift", "meta", "cmd"] as const;
const KEY_ALIASES: Readonly<Record<string, string>> = {
  return: "enter", esc: "escape", option: "meta", alt: "meta", opt: "meta", command: "cmd", control: "ctrl",
  arrowup: "up", arrowdown: "down", arrowleft: "left", arrowright: "right", " ": "space", del: "delete",
};

export function normalizeSequence(sequence: string): string | undefined {
  const presses = sequence.trim().split(/\s+/).map(normalizePress);
  return presses.length === 0 || presses.some((press) => press === undefined) ? undefined : presses.join(" ");
}

function normalizePress(press: string): string | undefined {
  const parts = press.toLowerCase().split("+");
  if (parts.at(-1) === "" && parts.length >= 2) {
    parts.pop();
    parts[parts.length - 1] = "+";
  }
  const key = parts.pop();
  if (key === undefined || key === "") return undefined;
  const modifiers = new Set<string>();
  for (const part of parts) {
    const name = KEY_ALIASES[part] ?? part;
    if (!(MODIFIER_ORDER as readonly string[]).includes(name)) return undefined;
    modifiers.add(name);
  }
  return [...MODIFIER_ORDER.filter((name) => modifiers.has(name)), KEY_ALIASES[key] ?? key].join("+");
}

export function pressName(event: { key: string; code?: string; ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean }): string | undefined {
  if (["Control", "Shift", "Alt", "Meta", "CapsLock", "Dead", "Process", "Unidentified"].includes(event.key)) return undefined;
  let key = event.key;
  let fromCode = false;
  if (event.altKey && event.code !== undefined) {
    const letter = /^Key([A-Z])$/.exec(event.code);
    const digit = /^Digit([0-9])$/.exec(event.code);
    if (letter !== null || digit !== null) {
      key = (letter?.[1] ?? digit?.[1] ?? key).toLowerCase();
      fromCode = true;
    }
  }
  const lowered = key.toLowerCase();
  const name = KEY_ALIASES[lowered] ?? lowered;
  const modifiers = [
    ...(event.ctrlKey ? ["ctrl"] : []),
    ...(event.shiftKey && (fromCode || key.length > 1 || /[A-Z]/.test(key) || ((event.metaKey || event.ctrlKey) && /^[a-z]$/.test(key))) ? ["shift"] : []),
    ...(event.altKey ? ["meta"] : []),
    ...(event.metaKey ? ["cmd"] : []),
  ];
  return [...modifiers, name].join("+");
}

export type KeyLookup =
  | { kind: "action"; action: string }
  | { kind: "pending" }
  | { kind: "none" };

export function lookupKeys(map: Keymap, contexts: readonly KeyContext[], presses: readonly string[]): KeyLookup {
  const sequence = presses.join(" ");
  let pending = false;
  for (const context of contexts) {
    const table = map.get(context);
    if (table === undefined) continue;
    const action = table.get(sequence);
    if (action !== undefined) return { kind: "action", action };
    if (!pending) for (const keys of table.keys()) if (keys.startsWith(`${sequence} `)) pending = true;
  }
  return pending ? { kind: "pending" } : { kind: "none" };
}

export const CHORD_TIMEOUT_MS = 3_000;
