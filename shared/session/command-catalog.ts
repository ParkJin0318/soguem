import type { SessionCardName } from "./command-card.ts";
import type { LiveSessionStatus } from "./conversation-model.ts";
import type { SessionPanelName } from "./session-panel.ts";
import { characterCount, trimWhitespaces, trimWhitespacesAndNewlines } from "../strings.ts";
import { t } from "../i18n.ts";

export interface CommandEntry {
  name: string;
  description: string;
  argumentHint: string;
  isBuiltIn: boolean;
  aliases?: readonly string[];
}

export interface CommandMatch {
  entry: CommandEntry;
  alias?: string;
}

export type NativeCommand =
  | { kind: "modelPicker" }
  | { kind: "setModel"; model: string }
  | { kind: "effortPicker" }
  | { kind: "setEffort"; level: string }
  | { kind: "modePicker" }
  | { kind: "plan"; prompt: string }
  | { kind: "clear" }
  | { kind: "resume"; query?: string }
  | { kind: "rename"; title: string }
  | { kind: "close" }
  | { kind: "shell"; command: string }
  | { kind: "diff" }
  | { kind: "tasks" }
  | { kind: "vim" }
  | { kind: "keybindings"; path?: string }
  | { kind: "copy"; text?: string; back?: number }
  | { kind: "fork" }
  | { kind: "rewind" }
  | { kind: "sideQuestion"; question: string }
  | { kind: "export"; path: string }
  | { kind: "card"; card: SessionCardName; command: string }
  | { kind: "fast"; on?: boolean }
  | { kind: "compactConfirm" }
  | { kind: "addDir"; path: string }
  | { kind: "reloadPlugins" }
  | { kind: "doctor" }
  | { kind: "option"; category: string; value?: string }
  | { kind: "settings"; page: "sessions" | "general" }
  | { kind: "unavailable"; name: string }
  | { kind: "panel"; panel: SessionPanelName; argument?: string };

type Text = () => string;

interface BuiltIn {
  description: Text;
  hint?: Text | string;
  aliases?: readonly string[];
}

function say(text: Text | string | undefined): string {
  return text === undefined ? "" : typeof text === "string" ? text : text();
}

const BUILT_INS: ReadonlyMap<string, BuiltIn> = new Map<string, BuiltIn>([
  ["btw", { description: () => t("Ask a side question without disturbing the conversation"), hint: () => t("[question]"), aliases: ["side"] }],
  ["rewind", { description: () => t("Rewind the conversation and code to an earlier point"), aliases: ["undo", "checkpoint"] }],
  ["fork", { description: () => t("Branch the conversation into a new session"), aliases: ["branch"] }],
  ["mcp", { description: () => t("View and manage MCP servers") }],
  ["plugin", { description: () => t("View plugins and turn them on or off"), hint: () => t("[name]"), aliases: ["plugins"] }],
  ["model", { description: () => t("Change the model"), hint: () => t("[model]") }],
  ["effort", { description: () => t("Set the effort level"), hint: () => t("[level]") }],
  ["fast", { description: () => t("Turn fast mode on or off"), hint: "[on|off]" }],
  ["plan", { description: () => t("Enter plan mode"), hint: () => t("[request]") }],
  ["permissions", { description: () => t("Change the permission mode"), aliases: ["allowed-tools"] }],
  ["skills", { description: () => t("View available skills") }],
  ["output-style", { description: () => t("Choose this session's output style"), hint: () => t("[style]") }],
  ["rename", { description: () => t("Rename the session"), hint: () => t("<title>"), aliases: ["name"] }],
  ["export", { description: () => t("Export the conversation to a Markdown file"), hint: () => t("[path]") }],
  ["add-dir", { description: () => t("Add a working folder"), hint: () => t("[path]") }],
  ["cd", { description: () => t("Change the working folder"), hint: () => t("[path]") }],
  ["diff", { description: () => t("Open or close the changes review panel") }],
  ["tasks", { description: () => t("View background tasks and the timeline"), aliases: ["bashes"] }],
  ["status", { description: () => t("View the session's model, environment and account") }],
  ["usage", { description: () => t("View plan limits and usage"), aliases: ["cost"] }],
  ["stats", { description: () => t("View daily activity and usage stats") }],
  ["context", { description: () => t("View context usage") }],
  ["memory", { description: () => t("Open the instruction files the agent reads") }],
  ["config", { description: () => t("Open session settings"), aliases: ["settings"] }],
  ["sandbox", { description: () => t("View and change sandbox mode") }],
  ["theme", { description: () => t("Open appearance settings") }],
  ["resume", { description: () => t("Find a past session and resume it"), hint: () => t("[search]"), aliases: ["continue"] }],
  ["help", { description: () => t("View the list of commands") }],
  ["copy", { description: () => t("Copy the last reply to the clipboard"), hint: "[N]" }],
  ["clear", { description: () => t("Clear the conversation and start over"), aliases: ["reset", "new"] }],
  ["compact", { description: () => t("Summarize the conversation to free up context"), hint: () => t("[instructions]") }],
  ["hooks", { description: () => t("View active hooks") }],
  ["agents", { description: () => t("View the list of agents") }],
  ["release-notes", { description: () => t("View the agent's release notes") }],
  ["reload-plugins", { description: () => t("Reload plugins and settings") }],
  ["doctor", { description: () => t("Diagnose the agent in a terminal") }],
  ["vim", { description: () => t("Turn vim mode on or off in the input field") }],
  ["keybindings", { description: () => t("Open the keyboard shortcuts file") }],
  ["exit", { description: () => t("Close the session"), aliases: ["quit"] }],
]);

const BUILT_IN_ALIASES: ReadonlyMap<string, string> = new Map(
  [...BUILT_INS].flatMap(([name, spec]) => (spec.aliases ?? []).map((alias): [string, string] => [alias, name])),
);

const ALWAYS_HIDDEN: ReadonlySet<string> = new Set([
  "login", "logout", "ide", "terminal-setup", "statusline", "tui", "scroll-speed",
  "install", "upgrade", "setup-bedrock", "setup-vertex", "mobile", "desktop", "remote-env", "remote-control",
  "teleport", "web-setup", "install-github-app", "privacy-settings", "chrome", "restart", "daemon",
]);

function entries(status: LiveSessionStatus): CommandEntry[] {
  const listed: CommandEntry[] = status.commands
    .filter((command) => !BUILT_INS.has(command.name) && !BUILT_IN_ALIASES.has(command.name) && !ALWAYS_HIDDEN.has(command.name))
    .map((command) => ({ name: command.name, description: command.description, argumentHint: command.hint ?? "", isBuiltIn: false }));
  const builtIns = [...BUILT_INS].map(([name, spec]): CommandEntry => ({
    name, description: say(spec.description), argumentHint: say(spec.hint), isBuiltIn: true,
    ...(spec.aliases !== undefined ? { aliases: spec.aliases } : {}),
  }));
  return [...builtIns, ...listed];
}

const NON_ASCII = /[^\u0000-\u007f]/;

function scattered(query: string, name: string): boolean {
  let at = 0;
  for (const char of name) {
    if (char === query[at]) at += 1;
    if (at === query.length) return true;
  }
  return false;
}

function rank(query: string, entry: CommandEntry): { rank: number; alias?: string } | undefined {
  const name = entry.name.toLowerCase();
  const aliases = entry.aliases ?? [];
  if (query === "") return { rank: 0 };
  if (name === query) return { rank: 0 };
  const exactAlias = aliases.find((alias) => alias === query);
  if (exactAlias !== undefined) return { rank: 1, alias: exactAlias };
  if (name.startsWith(query)) return { rank: 2 };
  const prefixAlias = aliases.find((alias) => alias.startsWith(query));
  if (prefixAlias !== undefined) return { rank: 3, alias: prefixAlias };
  const tail = name.includes(":") ? name.slice(name.lastIndexOf(":") + 1) : undefined;
  if (tail !== undefined && tail.startsWith(query)) return { rank: 4 };
  const length = characterCount(query);
  if (length >= 2 && name.includes(query)) return { rank: 5 };
  const middleAlias = length >= 2 ? aliases.find((alias) => alias.includes(query)) : undefined;
  if (middleAlias !== undefined) return { rank: 5, alias: middleAlias };
  const descriptionMinimum = NON_ASCII.test(query) ? 2 : 3;
  if (length >= descriptionMinimum && entry.description.toLowerCase().includes(query)) return { rank: 6 };
  if (length >= 3 && !NON_ASCII.test(query) && scattered(query, name)) return { rank: 7 };
  return undefined;
}

function completions(draft: string, candidates: readonly CommandEntry[]): CommandMatch[] {
  if (!draft.startsWith("/") || draft.includes(" ") || draft.includes("\n")) return [];
  const query = draft.slice(1).toLowerCase();
  const ranked: { match: CommandMatch; rank: number; order: number }[] = [];
  candidates.forEach((entry, order) => {
    const value = rank(query, entry);
    if (value === undefined) return;
    ranked.push({ match: { entry, ...(value.alias !== undefined ? { alias: value.alias } : {}) }, rank: value.rank, order });
  });
  ranked.sort((lhs, rhs) => (lhs.rank !== rhs.rank ? lhs.rank - rhs.rank : lhs.order - rhs.order));
  return ranked.map((item) => item.match);
}

const COMMAND_SHAPE = /^\/([A-Za-z][\w:.-]*)(?:\s|$)/;

function commandName(text: string): string | undefined {
  return COMMAND_SHAPE.exec(trimWhitespacesAndNewlines(text))?.[1];
}

function editDistance(lhs: string, rhs: string): number {
  const previous = Array.from({ length: rhs.length + 1 }, (_, index) => index);
  for (let row = 1; row <= lhs.length; row += 1) {
    let diagonal = previous[0]!;
    previous[0] = row;
    for (let column = 1; column <= rhs.length; column += 1) {
      const above = previous[column]!;
      previous[column] = Math.min(above + 1, previous[column - 1]! + 1, diagonal + (lhs[row - 1] === rhs[column - 1] ? 0 : 1));
      diagonal = above;
    }
  }
  return previous[rhs.length]!;
}

function unknown(text: string, candidates: readonly CommandEntry[]): { name: string; closest?: string } | undefined {
  const name = commandName(text);
  if (name === undefined || !candidates.some((entry) => !entry.isBuiltIn)) return undefined;
  const lowered = name.toLowerCase();
  const known = candidates.some((entry) => entry.name.toLowerCase() === lowered || (entry.aliases ?? []).includes(lowered));
  if (known || ALWAYS_HIDDEN.has(lowered) || native(text) !== undefined) return undefined;
  let closest: { name: string; distance: number } | undefined;
  for (const entry of candidates) {
    const distance = editDistance(lowered, entry.name.toLowerCase());
    if (distance >= 1 && distance <= 2 && (closest === undefined || distance < closest.distance)) closest = { name: entry.name, distance };
  }
  return { name, ...(closest !== undefined ? { closest: closest.name } : {}) };
}

function native(text: string): NativeCommand | undefined {
  const trimmed = trimWhitespacesAndNewlines(text);
  if (trimmed.startsWith("!")) return { kind: "shell", command: trimWhitespacesAndNewlines(trimmed.slice(1)) };
  if (!trimmed.startsWith("/") || trimmed.includes("\n")) return undefined;
  const body = trimmed.slice(1).replace(/^ +/, "");
  if (body === "") return undefined;
  const space = body.indexOf(" ");
  const name = space === -1 ? body : body.slice(0, space);
  const argument = space === -1 ? "" : trimWhitespaces(body.slice(space + 1));
  const command = `/${name}`;
  if (ALWAYS_HIDDEN.has(name)) return { kind: "unavailable", name };
  switch (name) {
    case "model": return argument === "" ? { kind: "modelPicker" } : { kind: "setModel", model: argument };
    case "effort": return argument === "" ? { kind: "effortPicker" } : { kind: "setEffort", level: argument };
    case "plan": return { kind: "plan", prompt: argument };
    case "clear":
    case "new":
    case "reset":
      return { kind: "clear" };
    case "resume":
    case "continue":
      return { kind: "resume", ...(argument !== "" ? { query: argument } : {}) };
    case "rename":
    case "name":
      return argument === "" ? undefined : { kind: "rename", title: argument };
    case "exit":
    case "quit":
      return { kind: "close" };
    case "diff": return { kind: "diff" };
    case "tasks":
    case "bashes":
      return { kind: "tasks" };
    case "vim": return { kind: "vim" };
    case "keybindings": return { kind: "keybindings" };
    case "copy": {
      if (argument === "") return { kind: "copy" };
      const back = Number(argument);
      return Number.isInteger(back) && back >= 1 ? { kind: "copy", back } : undefined;
    }
    case "fork":
    case "branch":
      return { kind: "fork" };
    case "rewind":
    case "undo":
    case "checkpoint":
      return { kind: "rewind" };
    case "btw":
    case "side":
      return { kind: "sideQuestion", question: argument };
    case "context": return argument === "" ? { kind: "card", card: "context", command } : undefined;
    case "usage":
    case "cost":
      return argument === "" ? { kind: "card", card: "usage", command } : undefined;
    case "status": return argument === "" ? { kind: "card", card: "status", command } : undefined;
    case "stats": return argument === "" ? { kind: "card", card: "stats", command } : undefined;
    case "fast": {
      const lowered = argument.toLowerCase();
      if (lowered === "") return { kind: "fast" };
      if (lowered === "on" || lowered === "true") return { kind: "fast", on: true };
      if (lowered === "off" || lowered === "false") return { kind: "fast", on: false };
      return undefined;
    }
    case "export": return argument === "" ? { kind: "panel", panel: "export" } : { kind: "export", path: argument };
    case "compact": return argument === "" ? { kind: "compactConfirm" } : undefined;
    case "add-dir": return { kind: "addDir", path: argument };
    case "reload-plugins": return argument === "" ? { kind: "reloadPlugins" } : undefined;
    case "doctor": return argument === "" ? { kind: "doctor" } : undefined;
    case "output-style":
      return { kind: "option", category: "output_style", ...(argument !== "" ? { value: argument } : {}) };
    case "config":
    case "settings":
      return argument === "" ? { kind: "settings", page: "sessions" } : undefined;
    case "theme": return { kind: "settings", page: "general" };
    case "plugin":
    case "plugins":
      return { kind: "panel", panel: "plugins", ...(argument !== "" ? { argument } : {}) };
    case "skills": return argument === "" ? { kind: "panel", panel: "skills" } : undefined;
    case "hooks": return argument === "" ? { kind: "panel", panel: "hooks" } : undefined;
    case "agents": return argument === "" ? { kind: "panel", panel: "agents" } : undefined;
    case "sandbox": return argument === "" ? { kind: "panel", panel: "sandbox" } : undefined;
    case "release-notes": return argument === "" ? { kind: "panel", panel: "releaseNotes" } : undefined;
    case "cd": return { kind: "panel", panel: "cd", ...(argument !== "" ? { argument } : {}) };
    case "permissions":
      return argument === "" ? { kind: "modePicker" } : { kind: "panel", panel: "permissions", argument };
    case "allowed-tools":
      return { kind: "panel", panel: "permissions", ...(argument !== "" ? { argument } : {}) };
    case "memory":
    case "mcp":
    case "help":
      return argument === "" ? { kind: "panel", panel: name } : undefined;
    default: return undefined;
  }
}

export const CommandCatalog = {
  entries,
  completions,
  commandName,
  unknown,
  native,
};
