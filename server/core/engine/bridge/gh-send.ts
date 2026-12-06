import { ASSIGNMENT, shellSegments, TRANSPARENT_PREFIXES } from "./shell-words.ts";

const SUBCOMMANDS: readonly { words: readonly string[]; sends: (args: readonly string[], expanded: readonly boolean[]) => boolean }[] = [
  { words: ["api"], sends: (args, expanded) => !readsOnly(args, expanded) },
  { words: ["pr", "edit"], sends: editsText },
  { words: ["issue", "edit"], sends: editsText },
];
const NESTED = /gh\s+(api|pr\s+edit|issue\s+edit)\b/i;

export function hasGhSend(command: string): boolean {
  const segments = shellSegments(command);
  if (segments === undefined) return NESTED.test(command);
  for (const { words, expanded, end } of segments) {
    if (words.some((word) => NESTED.test(word))) return true;
    for (let index = 0; index < words.length; index += 1) {
      if (words[index]!.split("/").at(-1)!.toLowerCase() !== "gh") continue;
      const rest = words.slice(index + 1);
      const subcommand = SUBCOMMANDS.find(({ words: names }) => names.every((name, at) => rest[at]?.toLowerCase() === name));
      if (subcommand === undefined) continue;
      const wrapped = words.slice(0, index).some((word) => !ASSIGNMENT.test(word) && !TRANSPARENT_PREFIXES.has(word));
      const from = index + 1 + subcommand.words.length;
      if (wrapped || end === "(" || end === "`" || subcommand.sends(words.slice(from), expanded.slice(from))) return true;
    }
  }
  return false;
}

function readsOnly(args: readonly string[], expanded: readonly boolean[]): boolean {
  if (args.some((arg) => arg.toLowerCase() === "graphql" || arg.toLowerCase().endsWith("/graphql"))) return graphqlReadsOnly(args, expanded);
  let fields = false;
  let explicitGet = false;
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index]!;
    if (arg.startsWith("$")) return false;
    if (arg === "--input" || arg.startsWith("--input=")) return false;
    if (["--field", "--raw-field"].some((flag) => arg === flag || arg.startsWith(`${flag}=`))) {
      fields = true;
      continue;
    }
    let method: string | undefined;
    if (arg === "--method") method = args[++index] ?? "";
    else if (arg.startsWith("--method=")) method = arg.slice("--method=".length);
    else {
      const short = /^-([ih]*)([^ih-])(.*)$/s.exec(arg);
      if (short?.[2] === "f" || short?.[2] === "F") fields = true;
      if (short?.[2] === "X") method = short[3]!.replace(/^=/, "") || (args[++index] ?? "");
    }
    if (method === undefined) continue;
    if (method.toUpperCase() !== "GET") return false;
    explicitGet = true;
  }
  return !fields || explicitGet;
}

function graphqlReadsOnly(args: readonly string[], expanded: readonly boolean[]): boolean {
  let query = false;
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index]!;
    if (arg === "--input" || arg.startsWith("--input=")) return false;
    let at = index;
    let value: string | undefined;
    const long = /^--(?:raw-)?field(?:=(.*))?$/s.exec(arg);
    const short = /^-([ih]*)([fF])(.*)$/s.exec(arg);
    if (long !== null) {
      if (long[1] !== undefined) value = long[1];
      else value = args[(at = ++index)];
    } else if (short !== null) {
      if (short[3] !== "") value = short[3];
      else value = args[(at = ++index)];
    }
    if (value === undefined) continue;
    if (expanded[at] === true) return false;
    const equals = value.indexOf("=");
    const body = equals < 0 ? "" : value.slice(equals + 1);
    if (body.startsWith("@") || /\bmutation\b/i.test(body)) return false;
    if (value.slice(0, Math.max(equals, 0)) === "query" && body.trim() !== "") query = true;
  }
  return query;
}

function editsText(args: readonly string[]): boolean {
  return args.some((arg) => arg.startsWith("$") || /^-[bFt]/.test(arg)
    || ["--body", "--body-file", "--title"].some((flag) => arg === flag || arg.startsWith(`${flag}=`)));
}
