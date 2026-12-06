import { ASSIGNMENT, shellSegments, TRANSPARENT_PREFIXES } from "./shell-words.ts";

export const LOCAL_NAMESPACES: ReadonlySet<string> = new Set([
  "calendar", "meeting", "knowledge", "wiki", "server", "packs",
]);

export type ConfirmedCall = "external" | "local";

const CONFIRM = "--confirm";
const PROGRAMS: ReadonlySet<string> = new Set(["soguem"]);
const RUNNERS: ReadonlySet<string> = new Set([
  "xargs", "sudo", "doas", "exec", "eval", "nice", "timeout", "gtimeout", "caffeinate", "watch", "parallel", "unbuffer", "stdbuf", "script", "find",
]);
const LOCAL_ALTERNATION = [...LOCAL_NAMESPACES].join("|");
const NESTED_EXTERNAL = new RegExp(`(?:^|[\\s;&|(\`'"/])soguem\\s+(?!(?:${LOCAL_ALTERNATION})(?:\\s|$))\\S`, "i");
const NESTED_ANY = /(?:^|[\s;&|(`'"/])soguem\s/i;

const HEREDOC_RUNNERS: ReadonlySet<string> = new Set([
  "sh", "bash", "zsh", "dash", "ksh", "fish", "source", ".", "eval", "xargs",
  "python", "python3", "node", "bun", "deno", "ruby", "perl", "php", "osascript", "swift", "uv", "npx", "bunx", "tsx",
]);
const LITERAL_HEREDOC = /<<-?\s*(['"])([A-Za-z_][A-Za-z0-9_]*)\1/g;

export function withoutLiteralHeredocs(command: string): string {
  const lines = command.split("\n");
  const kept: string[] = [];
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]!;
    kept.push(line);
    const delimiters = [...line.matchAll(LITERAL_HEREDOC)].filter((match) => {
      const piece = line.slice(0, match.index).split(/[;&|(]/).at(-1)!.trim().split(/\s+/);
      const head = piece.find((word) => word !== "" && !ASSIGNMENT.test(word) && !TRANSPARENT_PREFIXES.has(word));
      return head === undefined || !HEREDOC_RUNNERS.has(head.split("/").at(-1)!.toLowerCase());
    }).map((match) => ({ name: match[2]!, tabs: match[0].startsWith("<<-") }));
    if (delimiters.length === 0 || delimiters.length !== [...line.matchAll(LITERAL_HEREDOC)].length) continue;
    let at = index + 1;
    let closed = true;
    for (const { name, tabs } of delimiters) {
      while (at < lines.length && (tabs ? lines[at]!.replace(/^\t+/, "") : lines[at]) !== name) at += 1;
      if (at >= lines.length) {
        closed = false;
        break;
      }
      at += 1;
    }
    if (!closed) continue;
    index = at - 1;
  }
  return kept.join("\n");
}

function isConfirm(word: string): boolean {
  return word.toLowerCase().startsWith(CONFIRM);
}

function program(word: string): string | undefined {
  const name = word.split("/").at(-1)!.toLowerCase();
  return PROGRAMS.has(name) ? name : undefined;
}

export function confirmedSoguemCall(command: string): ConfirmedCall | undefined {
  const visible = withoutLiteralHeredocs(command);
  const segments = shellSegments(visible);
  const confirmed = command.toLowerCase().includes(CONFIRM)
    || [shellSegments(command), segments].some((parsed) => parsed?.some(({ words }) => words.some(isConfirm)) ?? false);
  if (!confirmed) return undefined;
  if (segments === undefined) return NESTED_EXTERNAL.test(visible) ? "external" : NESTED_ANY.test(visible) ? "local" : undefined;
  let local = false;
  for (const { words, expanded, end } of segments) {
    if (words.some((word) => /\s/.test(word) && NESTED_EXTERNAL.test(word))) return "external";
    const head = words.findIndex((word) => !ASSIGNMENT.test(word) && !TRANSPARENT_PREFIXES.has(word));
    if (head < 0) continue;
    for (let index = head; index < words.length; index += 1) {
      const name = program(words[index]!);
      if (name === undefined) continue;
      const wrapped = index > head;
      if (wrapped && !RUNNERS.has(words[head]!.split("/").at(-1)!.toLowerCase())) continue;
      const rest = words.slice(index + 1);
      const restExpanded = expanded.slice(index + 1);
      const hidden = wrapped || end === "(" || end === "`" || restExpanded.some(Boolean);
      if (!hidden && !rest.some(isConfirm)) continue;
      const at = rest.findIndex((word) => !word.startsWith("-"));
      const namespace = at < 0 ? undefined : rest[at]!.toLowerCase();
      const isLocal = namespace !== undefined && LOCAL_NAMESPACES.has(namespace) && restExpanded[at] !== true;
      if (!isLocal) return "external";
      local = true;
    }
  }
  return local ? "local" : undefined;
}
