import { homedir } from "node:os";
import { resolve } from "node:path";
import { tildeExpanded } from "../../../shared/strings.ts";
import { DryRunAbort, UsageError } from "./errors.ts";
import type { CliIO } from "./io.ts";
import type { OutputOptions } from "./output.ts";

export interface FlagSpec {
  name: string;
  type: "string" | "boolean" | "number" | "list";
  description: string;
  alias?: string;
  default?: string;
  required?: boolean;
  choices?: readonly string[];
}

export interface Ctx {
  positional: string[];
  flags: Flags;
  out: OutputOptions;
  confirm: boolean;
  dryRun: boolean;
  io: CliIO;
  exitCode?: number;
}

export function confirmed(ctx: Ctx): boolean {
  return ctx.confirm && !ctx.dryRun;
}

export function given<T extends object>(value: T): T {
  return Object.fromEntries(Object.entries(value).filter(([, entry]) => entry !== undefined)) as T;
}

export function assertConfirmed(ctx: Ctx, action: string, preview?: string): void {
  if (confirmed(ctx)) return;
  const lines = [`dry-run: ${action}`];
  if (preview) lines.push("", preview);
  lines.push("", "실제로 실행하려면 --confirm 을 붙이세요.");
  throw new DryRunAbort(lines.join("\n"));
}

export async function readBody(ctx: Ctx, flag: string, fileFlag = `${flag}-file`): Promise<string | undefined> {
  const inline = ctx.flags.str(flag);
  if (inline !== undefined) return inline;
  const file = ctx.flags.str(fileFlag);
  if (file) return Bun.file(file).text();
  if (ctx.flags.bool("stdin")) return (await ctx.io.stdin()).trim();
  return undefined;
}

export function absolutePath(path: string): string {
  return resolve(tildeExpanded(path, homedir()));
}

export interface CommandDef {
  name: string;
  summary: string;
  usage: string;
  details?: string;
  flags?: FlagSpec[];
  examples?: string[];
  mutating?: boolean;
  writesApp?: boolean;
  passthrough?: boolean;
  tool?: ToolFace;
  run(ctx: Ctx): Promise<void>;
}

export interface ToolFace {
  name: string;
  description: string;
  args: readonly ToolArg[];
}

export interface ToolArg {
  name: string;
  flag?: string;
  description?: string;
  required?: boolean;
  schema?: Readonly<Record<string, unknown>>;
}

export interface NamespaceDef {
  name: string;
  summary: string;
  commands: CommandDef[];
}

export function flagsOf(cmd: CommandDef, globals: readonly FlagSpec[]): FlagSpec[] {
  const own = cmd.flags ?? [];
  const names = new Set(own.map((flag) => flag.name));
  return [...own, ...globals.filter((flag) => !names.has(flag.name))];
}

function keysOf(flag: FlagSpec): string[] {
  return flag.name.startsWith("no-") ? [flag.name, flag.name.slice(3)] : [flag.name];
}

export function aliasesOf(specs: readonly FlagSpec[]): Record<string, string> {
  return Object.fromEntries(specs.filter((flag) => flag.alias !== undefined).map((flag) => [flag.alias!, flag.name]));
}

export function booleansOf(specs: readonly FlagSpec[]): ReadonlySet<string> {
  return new Set(specs.filter((flag) => flag.type === "boolean").flatMap(keysOf));
}

export function bindArgs(
  cmd: CommandDef,
  argv: string[],
  globals: readonly FlagSpec[],
  where: string,
): { positional: string[]; flags: Flags } {
  const specs = flagsOf(cmd, globals);
  const parsed = parseArgv(argv, aliasesOf(specs), booleansOf(specs));
  const byKey = new Map(specs.flatMap((flag) => keysOf(flag).map((key) => [key, flag] as const)));
  const help = `\`soguem ${where} --help\``;

  const unknown = parsed.flags.keys().filter((key) => !byKey.has(key));
  if (unknown.length > 0) {
    const guesses = unknown.map((key) => nearest(key, [...byKey.keys()])).filter((guess) => guess !== undefined);
    throw new UsageError(
      `${where}에 없는 플래그: ${unknown.map((key) => `--${key}`).join(" ")}`,
      `${guesses.length > 0 ? `${guesses.map((guess) => `--${guess}`).join(", ")} 를 뜻했나요? ` : ""}받는 플래그는 ${help}`,
    );
  }
  for (const flag of specs) {
    const key = keysOf(flag).find((candidate) => parsed.flags.has(candidate));
    if (key === undefined) {
      if (flag.required) throw new UsageError(`--${flag.name} 값이 필요합니다.`, `사용법: ${cmd.usage}`);
      continue;
    }
    if (flag.type === "boolean") continue;
    if (parsed.flags.bare(key)) {
      throw new UsageError(`--${flag.name} 에 값이 없습니다.`, `값이 \`-\` 로 시작하면 --${flag.name}=<값> 으로 붙여 쓰세요. 사용법: ${cmd.usage}`);
    }
    const values = flag.type === "list" ? (parsed.flags.list(key) ?? []) : [parsed.flags.str(key) ?? ""];
    for (const value of values) {
      if (flag.type === "number" && value !== "" && !Number.isFinite(Number(value))) {
        throw new UsageError(`--${flag.name}에는 숫자가 필요합니다: ${value}`);
      }
      if (flag.choices !== undefined && value !== "") assertChoice(flag.name, value, flag.choices);
    }
  }
  const declared = new Set([...byKey.keys(), ...specs.map((flag) => `no-${flag.name}`)]);
  return { positional: parsed.positional, flags: parsed.flags.declare(declared) };
}

const PASSTHROUGH_GLOBALS: Readonly<Record<string, string>> = { "--confirm": "confirm", "--dry-run": "dry-run", "--quiet": "quiet", "-q": "quiet" };

export function passArgs(argv: string[], names: readonly string[], globals: readonly FlagSpec[]): { positional: string[]; flags: Flags } {
  const map = new Map<string, string[]>();
  const rest: string[] = [];
  let matched = 0;
  for (const token of argv) {
    const global = PASSTHROUGH_GLOBALS[token];
    if (global !== undefined) map.set(global, ["true"]);
    else if (matched < names.length) matched += token === names[matched] ? 1 : 0;
    else rest.push(token);
  }
  return { positional: rest, flags: new Flags(map, new Set(map.keys()), new Set(globals.flatMap(keysOf))) };
}

function nearest(key: string, names: readonly string[]): string | undefined {
  let best: { name: string; distance: number } | undefined;
  for (const name of names) {
    const distance = editDistance(key, name);
    if (distance <= 2 && (best === undefined || distance < best.distance)) best = { name, distance };
  }
  return best?.name;
}

function editDistance(a: string, b: string): number {
  const row = Array.from({ length: b.length + 1 }, (_, index) => index);
  for (let i = 1; i <= a.length; i++) {
    let previous = row[0]!;
    row[0] = i;
    for (let j = 1; j <= b.length; j++) {
      const current = row[j]!;
      row[j] = Math.min(row[j]! + 1, row[j - 1]! + 1, previous + (a[i - 1] === b[j - 1] ? 0 : 1));
      previous = current;
    }
  }
  return row[b.length]!;
}

export class Flags {
  constructor(
    private readonly map: Map<string, string[]>,
    private readonly bareKeys: ReadonlySet<string> = new Set(),
    private readonly declared?: ReadonlySet<string>,
  ) {}

  declare(names: ReadonlySet<string>): Flags {
    return new Flags(this.map, this.bareKeys, names);
  }

  private check(name: string): void {
    if (this.declared !== undefined && !this.declared.has(name)) {
      throw new Error(`커맨드가 선언하지 않은 플래그를 읽었습니다: --${name} — 커맨드의 flags 에 선언하세요`);
    }
  }

  has(name: string): boolean {
    this.check(name);
    return this.map.has(name);
  }

  bare(name: string): boolean {
    this.check(name);
    return this.bareKeys.has(name);
  }

  str(name: string, fallback?: string): string | undefined {
    this.check(name);
    const values = this.map.get(name);
    const value = values?.[values.length - 1];
    return value === undefined || value === "" ? fallback : value;
  }

  require(name: string, hint?: string): string {
    const value = this.str(name);
    if (value === undefined) throw new UsageError(`--${name} 값이 필요합니다.`, hint);
    return value;
  }

  bool(name: string, fallback = false): boolean {
    if (!this.has(name)) return fallback;
    const value = this.str(name);
    if (value === undefined || value === "true" || value === "") return true;
    if (value === "false") return false;
    return true;
  }

  num(name: string, fallback?: number): number | undefined {
    const value = this.str(name);
    if (value === undefined) return fallback;
    const parsed = Number(value);
    if (!Number.isFinite(parsed)) throw new UsageError(`--${name}에는 숫자가 필요합니다: ${value}`);
    return parsed;
  }

  choice<T extends string>(name: string, allowed: readonly T[]): T | undefined {
    const value = this.str(name);
    if (value !== undefined) assertChoice(name, value, allowed);
    return value as T | undefined;
  }

  choices<T extends string>(name: string, allowed: readonly T[]): T[] | undefined {
    const values = this.list(name);
    for (const value of values ?? []) assertChoice(name, value, allowed);
    return values as T[] | undefined;
  }

  values(name: string): string[] | undefined {
    this.check(name);
    const values = this.map.get(name)?.map((v) => v.trim()).filter((v) => v.length > 0);
    return values === undefined || values.length === 0 ? undefined : values;
  }

  list(name: string): string[] | undefined {
    this.check(name);
    const values = this.map.get(name);
    if (!values) return undefined;
    const out = values.flatMap((v) => v.split(",")).map((v) => v.trim()).filter((v) => v.length > 0);
    return out.length > 0 ? out : undefined;
  }

  keys(): string[] {
    return [...this.map.keys()];
  }
}

function assertChoice(name: string, value: string, allowed: readonly string[]): void {
  if (!allowed.includes(value)) throw new UsageError(`알 수 없는 --${name}: ${value}`, `${allowed.join(", ")} 중에서 고르세요.`);
}

const VALUE_TERMINATOR = /^-{1,2}[A-Za-z]/;

export function parseArgv(
  argv: string[],
  aliases: Record<string, string> = {},
  booleans?: ReadonlySet<string>,
): { positional: string[]; flags: Flags } {
  const positional: string[] = [];
  const map = new Map<string, string[]>();
  const bare = new Set<string>();
  let onlyPositional = false;

  const push = (key: string, value: string): void => {
    const list = map.get(key) ?? [];
    list.push(value);
    map.set(key, list);
  };
  const take = (key: string, index: number): number => {
    const next = argv[index + 1];
    if (next !== undefined && !VALUE_TERMINATOR.test(next) && booleans?.has(key) !== true) {
      push(key, next);
      return index + 1;
    }
    push(key, "true");
    bare.add(key);
    return index;
  };

  for (let i = 0; i < argv.length; i++) {
    const token = argv[i]!;

    if (onlyPositional) {
      positional.push(token);
      continue;
    }
    if (token === "--") {
      onlyPositional = true;
      continue;
    }

    if (token.startsWith("--")) {
      const raw = token.slice(2);
      const eq = raw.indexOf("=");
      if (eq >= 0) {
        push(normalize(raw.slice(0, eq), aliases), raw.slice(eq + 1));
        continue;
      }
      if (raw.startsWith("no-")) {
        push(normalize(raw.slice(3), aliases), "false");
        continue;
      }
      i = take(normalize(raw, aliases), i);
      continue;
    }

    if (token.startsWith("-") && token.length > 1 && !/^-\d/.test(token)) {
      i = take(normalize(token.slice(1), aliases), i);
      continue;
    }

    positional.push(token);
  }

  return { positional, flags: new Flags(map, bare) };
}

function normalize(key: string, aliases: Record<string, string>): string {
  return aliases[key] ?? key;
}

export function renderFlag(flag: FlagSpec): string {
  const alias = flag.alias ? `-${flag.alias}, ` : "";
  const type = flag.type === "boolean" ? "" : flag.choices ? ` <${flag.choices.join("|")}>` : ` <${flag.type}>`;
  const def = flag.default ? ` (기본: ${flag.default})` : "";
  const req = flag.required ? " [필수]" : "";
  return `  ${alias}--${flag.name}${type}${req}  ${flag.description}${def}`;
}

export function renderCommandHelp(ns: NamespaceDef, cmd: CommandDef): string {
  const lines: string[] = [`${cmd.usage}`, "", cmd.summary];
  if (cmd.details) lines.push("", cmd.details);
  if (cmd.mutating) lines.push("", "⚠ 외부에 영향을 주거나 되돌릴 수 없는 커맨드입니다. 기본은 dry-run이며 --confirm이 있어야 실제로 실행됩니다.");
  else if (cmd.writesApp) lines.push("", "soguem 앱의 데이터를 바꿉니다. 밖으로 나가지 않아 바로 실행됩니다.");

  if (cmd.flags && cmd.flags.length > 0) {
    lines.push("", "플래그:", ...cmd.flags.map(renderFlag));
  }
  if (cmd.examples && cmd.examples.length > 0) {
    lines.push("", "예시:");
    for (const example of cmd.examples) lines.push(`  ${example}`);
  }
  lines.push("", `공통 플래그는 \`soguem --help\` 참고. (네임스페이스: ${ns.name})`);
  return lines.join("\n");
}

export function renderNamespaceHelp(ns: NamespaceDef): string {
  const width = Math.max(...ns.commands.map((c) => c.name.length));
  const rows = ns.commands.map((c) => `  ${c.name.padEnd(width)}  ${c.summary}`);
  return [`soguem ${ns.name} — ${ns.summary}`, "", "커맨드:", ...rows, "", `상세: soguem ${ns.name} <command> --help`].join("\n");
}
