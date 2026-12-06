import { createHash } from "node:crypto";
import { cpSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";

export const AGY_PLUGIN_MARK = ".soguem-pack";
export const AGY_PACK_HOOKS = join("hooks", "agy-hooks.json");
const PACK_FOLDERS = ["skills", "agents", "hooks"] as const;
const CONVERSION = "3";

export function agyPackName(pack: string, name: string): string {
  return `${pack}-${name}`;
}

const AGENT_TOOLS: Readonly<Record<string, readonly string[]>> = {
  Read: ["read_file"], Glob: ["read_file"], Grep: ["read_file"],
  Edit: ["edit_file"], MultiEdit: ["edit_file"], Write: ["write_file"],
  Bash: ["run_command", "manage_task"], WebSearch: ["search_web"], WebFetch: ["search_web"],
};
const ALL_AGENT_TOOLS = ["read_file", "edit_file", "write_file", "run_command", "manage_task", "search_web"] as const;

function agentTools(granted: string | undefined): string[] {
  if (granted === undefined || granted.trim() === "") return [...ALL_AGENT_TOOLS];
  const names = granted.replace(/^\[|\]$/g, "").split(",").map((name) => name.trim().replace(/^["']|["']$/g, "")).filter((name) => name !== "");
  const mapped = names.flatMap((name) => {
    const native = AGENT_TOOLS[name];
    if (native !== undefined) return native;
    const mcp = /^mcp__([^_]+(?:_[^_]+)*)__(.+)$/.exec(name);
    return mcp === null ? [] : [`mcp_${mcp[1]}_${mcp[2]}`];
  });
  return [...new Set(mapped)];
}

function splitFrontmatter(text: string): { lines: string[]; body: string } {
  const match = /^---\r?\n([\s\S]*?)\r?\n---[ \t]*\r?\n?/.exec(text);
  if (match === null) return { lines: [], body: text };
  return { lines: match[1]!.split(/\r?\n/), body: text.slice(match[0].length) };
}

function frontmatterField(lines: readonly string[], key: string): string | undefined {
  const at = lines.findIndex((line) => line.startsWith(`${key}:`));
  if (at < 0) return undefined;
  const rest: string[] = [];
  for (let index = at + 1; index < lines.length && /^\s/.test(lines[index]!); index += 1) rest.push(lines[index]!);
  return [lines[at]!.slice(key.length + 1).trim(), ...rest].join("\n");
}

function fieldLines(key: string, value: string): string {
  const [first = "", ...rest] = value.split("\n");
  return [`${key}: ${first}`, ...rest].join("\n");
}

function convertSkill(text: string, name: string): string {
  const { lines, body } = splitFrontmatter(text);
  const kept: string[] = [];
  for (let index = 0; index < lines.length; index += 1) {
    if (!lines[index]!.startsWith("name:")) kept.push(lines[index]!);
    else while (index + 1 < lines.length && /^\s/.test(lines[index + 1]!)) index += 1;
  }
  return `---\nname: ${name}\n${kept.join("\n")}${kept.length > 0 ? "\n" : ""}---\n${body}`;
}

function convertAgent(text: string, name: string): string {
  const { lines, body } = splitFrontmatter(text);
  const description = frontmatterField(lines, "description") ?? JSON.stringify(body.trim().split("\n")[0]?.slice(0, 200) ?? name);
  const tools = agentTools(frontmatterField(lines, "tools"));
  return [
    "---", `name: ${name}`, fieldLines("description", description), "subagent: true", "mainAgent: false",
    `tools: [${tools.join(", ")}]`, "---", body,
  ].join("\n");
}

export type AgyPluginState =
  | "ours"
  | "stale"
  | "foreign"
  | "absent";

interface PluginManifest {
  name: string;
  version?: string;
  description?: string;
}

function readJson(path: string): Record<string, unknown> | undefined {
  try {
    const parsed: unknown = JSON.parse(readFileSync(path, "utf8"));
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) ? parsed as Record<string, unknown> : undefined;
  } catch {
    return undefined;
  }
}

function packManifest(pack: string): PluginManifest {
  const source = readJson(join(pack, ".claude-plugin", "plugin.json")) ?? {};
  const text = (key: string): string | undefined => (typeof source[key] === "string" && source[key] !== "" ? source[key] as string : undefined);
  const version = text("version");
  const description = text("description");
  return { name: text("name") ?? basename(pack), ...(version !== undefined ? { version } : {}), ...(description !== undefined ? { description } : {}) };
}

function readMark(target: string): { source: string; fingerprint: string } | undefined {
  try {
    const [source = "", fingerprint = ""] = readFileSync(join(target, AGY_PLUGIN_MARK), "utf8").split("\n");
    return { source: source.trim(), fingerprint: fingerprint.trim() };
  } catch {
    return undefined;
  }
}

export function agyPluginState(target: string, pack?: string): AgyPluginState {
  let stat;
  try {
    stat = lstatSync(target);
  } catch {
    return "absent";
  }
  if (!stat.isDirectory()) return "foreign";
  const mark = readMark(target);
  if (mark === undefined) return "foreign";
  return pack === undefined || mark.source === pack ? "ours" : "stale";
}

export function agyPluginSource(target: string): string | undefined {
  return readMark(target)?.source;
}

export function packFingerprint(pack: string): string {
  const hash = createHash("sha256").update(CONVERSION);
  const visit = (path: string, relative: string): void => {
    let stat;
    try {
      stat = statSync(path);
    } catch {
      return;
    }
    if (stat.isDirectory()) {
      for (const name of readdirSync(path).sort()) visit(join(path, name), relative === "" ? name : `${relative}/${name}`);
      return;
    }
    hash.update(`${relative}:${stat.size}:${Math.trunc(stat.mtimeMs)}\n`);
  };
  for (const folder of PACK_FOLDERS) visit(join(pack, folder), folder);
  visit(join(pack, ".claude-plugin", "plugin.json"), "plugin.json");
  return hash.digest("hex").slice(0, 24);
}

const STAGING = /\.\d+\.\d{13}$/;
const STAGING_STALE_MS = 60_000;

function staleStaging(path: string): boolean {
  try {
    return Date.now() - statSync(path).mtimeMs > STAGING_STALE_MS;
  } catch {
    return false;
  }
}

function swapDirectory(target: string, build: (staging: string) => void): void {
  const staging = `${target}.${process.pid}.${Date.now()}`;
  rmSync(staging, { recursive: true, force: true });
  mkdirSync(staging, { recursive: true });
  try {
    build(staging);
    rmSync(target, { recursive: true, force: true });
    renameSync(staging, target);
  } catch (error) {
    rmSync(staging, { recursive: true, force: true });
    throw error;
  }
}

export function writeAgyPlugin(target: string, pack: string): boolean {
  const fingerprint = packFingerprint(pack);
  const mark = readMark(target);
  if (mark !== undefined && mark.source === pack && mark.fingerprint === fingerprint) return false;
  const manifest = packManifest(pack);
  swapDirectory(target, (staging) => {
    writeFileSync(join(staging, "plugin.json"), `${JSON.stringify(manifest, null, 2)}\n`);
    const hooks = join(pack, AGY_PACK_HOOKS);
    if (existsSync(hooks)) writeFileSync(join(staging, "hooks.json"), readFileSync(hooks, "utf8"));
    if (existsSync(join(pack, "hooks"))) {
      cpSync(join(pack, "hooks"), join(staging, "hooks"), { recursive: true, dereference: true });
      for (const definition of ["hooks.json", "agy-hooks.json"]) rmSync(join(staging, "hooks", definition), { force: true });
    }
    for (const skill of folderNames(join(pack, "skills"))) {
      const source = join(pack, "skills", skill);
      if (!existsSync(join(source, "SKILL.md"))) continue;
      const name = agyPackName(manifest.name, skill);
      cpSync(source, join(staging, "skills", name), { recursive: true, dereference: true });
      writeFileSync(join(staging, "skills", name, "SKILL.md"), convertSkill(readFileSync(join(source, "SKILL.md"), "utf8"), name));
    }
    for (const file of fileNames(join(pack, "agents")).filter((entry) => entry.endsWith(".md"))) {
      const name = agyPackName(manifest.name, file.slice(0, -".md".length));
      mkdirSync(join(staging, "agents"), { recursive: true });
      writeFileSync(join(staging, "agents", `${name}.md`), convertAgent(readFileSync(join(pack, "agents", file), "utf8"), name));
    }
    writeFileSync(join(staging, AGY_PLUGIN_MARK), `${pack}\n${fingerprint}\n`);
  });
  return true;
}

function entries(directory: string, wanted: "folder" | "file"): string[] {
  try {
    return readdirSync(directory).filter((name) => {
      if (name.startsWith(".")) return false;
      try {
        const stat = statSync(join(directory, name));
        return wanted === "folder" ? stat.isDirectory() : stat.isFile();
      } catch {
        return false;
      }
    }).sort();
  } catch {
    return [];
  }
}

const folderNames = (directory: string): string[] => entries(directory, "folder");
const fileNames = (directory: string): string[] => entries(directory, "file");

export function writeAgyPluginStub(target: string, name: string): boolean {
  const mark = readMark(target);
  if (mark !== undefined && mark.source === "" && mark.fingerprint === "stub") return false;
  swapDirectory(target, (staging) => {
    writeFileSync(join(staging, "plugin.json"), `${JSON.stringify({ name, description: "soguem 앱이 이 세션에 싣지 않는 팩의 자리입니다." }, null, 2)}\n`);
    writeFileSync(join(staging, AGY_PLUGIN_MARK), "\nstub\n");
  });
  return true;
}

export interface AgyPluginSync {
  directory: string;
  packs: readonly string[];
  shadow?: readonly string[];
}

export interface AgyPluginSyncResult {
  written: string[];
  removed: string[];
  blocked: string[];
}

export function syncAgyPlugins(input: AgyPluginSync): AgyPluginSyncResult {
  mkdirSync(input.directory, { recursive: true });
  const result: AgyPluginSyncResult = { written: [], removed: [], blocked: [] };
  const wanted = new Map(input.packs.map((pack) => [basename(pack), pack]));
  const shadows = new Set((input.shadow ?? []).filter((name) => !wanted.has(name)));
  for (const [name, pack] of wanted) {
    const target = join(input.directory, name);
    if (agyPluginState(target) === "foreign") {
      result.blocked.push(name);
      continue;
    }
    if (writeAgyPlugin(target, pack)) result.written.push(name);
  }
  for (const name of shadows) {
    const target = join(input.directory, name);
    if (agyPluginState(target) === "foreign") {
      result.blocked.push(name);
      continue;
    }
    writeAgyPluginStub(target, name);
  }
  for (const entry of readdirSync(input.directory)) {
    if (wanted.has(entry) || shadows.has(entry)) continue;
    const target = join(input.directory, entry);
    if (STAGING.test(entry) && staleStaging(target)) {
      rmSync(target, { recursive: true, force: true });
      continue;
    }
    if (agyPluginState(target) !== "ours") continue;
    rmSync(target, { recursive: true, force: true });
    result.removed.push(entry);
  }
  return result;
}

export function agyPackBins(packs: readonly string[]): string[] {
  return packs.map((pack) => join(pack, "bin")).filter((path) => existsSync(path));
}
