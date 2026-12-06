import { ASSIGNMENT, shellSegments, TRANSPARENT_PREFIXES } from "./shell-words.ts";
import { withoutLiteralHeredocs } from "./soguem-send.ts";

export interface CliShellSpec {
  program: string;
  reads: ReadonlySet<string>;
  valueFlags: ReadonlySet<string>;
}

const APPENDING_RUNNERS: ReadonlySet<string> = new Set([
  "xargs", "sudo", "doas", "exec", "eval", "nice", "timeout", "gtimeout", "caffeinate", "watch", "parallel", "unbuffer", "stdbuf", "script", "find",
]);
const PACKAGE_RUNNERS: ReadonlySet<string> = new Set(["npx", "bunx", "npm", "pnpm", "yarn", "bun"]);
const STRING_RUNNERS: ReadonlySet<string> = new Set(["sh", "bash", "zsh", "dash", "ksh", "fish", "eval", "ssh", "osascript", "watch", "su", "sudo"]);

const baseName = (word: string): string => word.split("/").at(-1)!.toLowerCase();
const escaped = (text: string): string => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export function cliActionCheck(spec: CliShellSpec): (command: string) => boolean {
  const program = spec.program.toLowerCase();
  const readAlternation = [...spec.reads].map(escaped).join("|");
  const nestedAction = new RegExp(`(?:^|[\\s;&|(\`'"/])${escaped(program)}\\s+(?!(?:${readAlternation})(?:\\s|$))\\S`, "i");

  const subcommand = (rest: readonly string[], expanded: readonly boolean[]): string | null | undefined => {
    for (let index = 0; index < rest.length; index += 1) {
      const word = rest[index]!;
      if (word.startsWith("-") && expanded[index] !== true) {
        if (spec.valueFlags.has(word)) index += 1;
        continue;
      }
      return expanded[index] === true ? null : word.toLowerCase();
    }
    return undefined;
  };

  return (command) => {
    if (!command.toLowerCase().includes(program)) return false;
    const visible = withoutLiteralHeredocs(command);
    if (!visible.toLowerCase().includes(program)) return false;
    const segments = shellSegments(visible);
    if (segments === undefined) return nestedAction.test(visible);
    for (const { words, expanded, end } of segments) {
      const head = words.findIndex((word) => !ASSIGNMENT.test(word) && !TRANSPARENT_PREFIXES.has(word));
      if (head < 0) continue;
      const first = baseName(words[head]!);
      if (STRING_RUNNERS.has(first) && words.some((word) => /\s/.test(word) && nestedAction.test(word))) return true;
      for (let index = head; index < words.length; index += 1) {
        if (baseName(words[index]!) !== program) continue;
        const wrapped = index > head;
        const appending = wrapped && APPENDING_RUNNERS.has(first);
        if (wrapped && !appending && !PACKAGE_RUNNERS.has(first)) continue;
        const name = subcommand(words.slice(index + 1), expanded.slice(index + 1));
        if (name === null) return true;
        if (name !== undefined) {
          if (!spec.reads.has(name)) return true;
          continue;
        }
        if (appending || end === "(" || end === "`") return true;
      }
    }
    return false;
  };
}
