import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import type { AgentRoots } from "./agent.ts";
import { t } from "../../shared/i18n.ts";

export interface AgentCliContext {
  executable: string;
  env: Readonly<Record<string, string>>;
  cwd: string;
}

export interface AgentPluginItem {
  name: string;
  enabled: boolean;
  version?: string;
  source?: string;
  description?: string;
  path?: string;
}

export type AgentPluginAction = "enable" | "disable" | "uninstall" | "install";

export interface AgentSkillItem {
  name: string;
  source: string;
  path: string;
  description?: string;
}

export interface AgentHookItem {
  event: string;
  matcher?: string;
  command: string;
  source: string;
  path: string;
}

export interface AgentSubagentItem {
  name: string;
  source: string;
  description?: string;
  path?: string;
}

export interface AgentSandboxState {
  mode: string;
  path: string;
  choices: { value: string; label: string; detail: string }[];
}

export interface AgentReleaseNotes {
  version?: string;
  lines: { version: string; text: string }[];
}

export interface AgentExtras {
  listPlugins(context: AgentCliContext): Promise<AgentPluginItem[]>;
  pluginAction(action: AgentPluginAction, target: string): { argv: string[] };
  listSkills(roots: AgentRoots): AgentSkillItem[];
  listHooks(roots: AgentRoots): AgentHookItem[];
  listAgents(context: AgentCliContext, roots: AgentRoots): Promise<AgentSubagentItem[]>;
  sandboxState(roots: AgentRoots): AgentSandboxState;
  setSandboxMode(roots: AgentRoots, mode: string): void;
  releaseNotes(context: AgentCliContext, roots: AgentRoots): Promise<AgentReleaseNotes>;
  doctorCommand(executable: string): { executable: string; args: string[]; label: string };
}

async function runQuick(executable: string, args: string[], context: AgentCliContext, timeoutMs = 15_000): Promise<{ ok: boolean; stdout: string; stderr: string }> {
  const proc = Bun.spawn([executable, ...args], {
    cwd: context.cwd, env: { ...context.env }, stdin: "ignore", stdout: "pipe", stderr: "pipe",
  });
  const timer = setTimeout(() => proc.kill(), timeoutMs);
  try {
    const [stdout, stderr, code] = await Promise.all([
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
      proc.exited,
    ]);
    return { ok: code === 0, stdout, stderr };
  } catch {
    return { ok: false, stdout: "", stderr: "" };
  } finally {
    clearTimeout(timer);
  }
}

function readJsonObject(path: string): Record<string, unknown> {
  try {
    if (!existsSync(path)) return {};
    const parsed: unknown = JSON.parse(readFileSync(path, "utf8"));
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) ? parsed as Record<string, unknown> : {};
  } catch {
    return {};
  }
}

function writeJsonObject(path: string, data: Record<string, unknown>): void {
  mkdirSync(dirname(path), { recursive: true });
  const temp = `${path}.soguem-${process.pid}.tmp`;
  writeFileSync(temp, `${JSON.stringify(data, null, 2)}\n`);
  renameSync(temp, path);
}

function readSkillFrontmatter(file: string): { name?: string; description?: string } {
  try {
    const text = readFileSync(file, "utf8").slice(0, 2048);
    const match = /^---\r?\n([\s\S]*?)\r?\n---/.exec(text);
    if (match === null) return {};
    const body = match[1]!;
    const name = /^name:\s*(.+)$/m.exec(body)?.[1]?.trim().replace(/^["']|["']$/g, "");
    const descMatch = /^description:\s*(.*)$/m.exec(body);
    let description = descMatch?.[1]?.trim().replace(/^["']|["']$/g, "");
    if (description === ">-" || description === ">" || description === "|" || description === "") {
      const idx = (descMatch?.index ?? 0) + (descMatch?.[0].length ?? 0);
      const next = body.slice(idx).split("\n").find((line) => /^\s+\S/.test(line))?.trim();
      description = next;
    }
    return { ...(name ? { name } : {}), ...(description ? { description } : {}) };
  } catch {
    return {};
  }
}

function scanSkillsDir(dir: string, source: string, out: AgentSkillItem[], seen: Set<string>): void {
  if (!existsSync(dir)) return;
  let entries: string[];
  try { entries = readdirSync(dir).sort(); } catch { return; }
  for (const entry of entries) {
    const skillFile = join(dir, entry, "SKILL.md");
    if (!existsSync(skillFile)) continue;
    const meta = readSkillFrontmatter(skillFile);
    const name = meta.name ?? entry;
    const key = `${source}:${name}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ name, source, path: skillFile, ...(meta.description !== undefined ? { description: meta.description } : {}) });
  }
}

function scanAgentsDir(dir: string, source: string, out: AgentSubagentItem[], seen: Set<string>): void {
  if (!existsSync(dir)) return;
  let entries: string[];
  try { entries = readdirSync(dir).sort(); } catch { return; }
  for (const entry of entries) {
    if (!entry.endsWith(".md")) continue;
    const path = join(dir, entry);
    const meta = readSkillFrontmatter(path);
    const name = meta.name ?? entry.slice(0, -3);
    if (seen.has(name)) continue;
    seen.add(name);
    out.push({ name, source, path, ...(meta.description !== undefined ? { description: meta.description } : {}) });
  }
}

function extractHookGroups(raw: unknown, source: string, path: string, out: AgentHookItem[]): void {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return;
  for (const [event, groups] of Object.entries(raw as Record<string, unknown>)) {
    if (!Array.isArray(groups)) continue;
    for (const group of groups) {
      if (typeof group !== "object" || group === null) continue;
      const g = group as Record<string, unknown>;
      if (typeof g.command === "string") {
        out.push({ event, command: g.command, source, path });
        continue;
      }
      const matcher = typeof g.matcher === "string" && g.matcher !== "" ? g.matcher : undefined;
      const handlers = Array.isArray(g.hooks) ? g.hooks : [];
      for (const handler of handlers) {
        if (typeof handler === "object" && handler !== null && typeof (handler as Record<string, unknown>).command === "string") {
          out.push({
            event, command: (handler as Record<string, unknown>).command as string, source, path,
            ...(matcher !== undefined ? { matcher } : {}),
          });
        }
      }
    }
  }
}

function parseChangelog(text: string): AgentReleaseNotes {
  const lines: { version: string; text: string }[] = [];
  let version = "";
  let firstVersion: string | undefined;
  for (const raw of text.split("\n")) {
    const trimmed = raw.trim();
    if (trimmed === "") continue;
    const heading = /^(?:##\s+v?([0-9]+\.[0-9]+\.[0-9]+[^\s]*)|([0-9]+\.[0-9]+\.[0-9]+):)$/.exec(trimmed);
    if (heading !== null) {
      version = (heading[1] ?? heading[2] ?? "").trim();
      firstVersion ??= version;
      continue;
    }
    const bullet = /^[·•*-]\s+(.+)$/.exec(trimmed);
    if (bullet !== null && version !== "") {
      lines.push({ version, text: bullet[1]!.trim() });
      if (lines.length >= 60) break;
    }
  }
  return { ...(firstVersion !== undefined ? { version: firstVersion } : {}), lines };
}

const claudeSandboxChoices = () => [
  { value: "auto-allow", label: t("Sandbox · Auto-allow"), detail: t("Doesn't ask about commands that run in the sandbox") },
  { value: "regular", label: t("Sandbox · Regular permissions"), detail: t("Runs in the sandbox and asks for permission as usual") },
  { value: "disabled", label: t("Turn off sandbox"), detail: t("Runs commands without a sandbox") },
];

export const claudeExtras: AgentExtras = {
  async listPlugins(context): Promise<AgentPluginItem[]> {
    const res = await runQuick(context.executable, ["plugin", "list", "--json"], context);
    if (!res.ok) return [];
    const start = res.stdout.indexOf("[");
    const objStart = res.stdout.indexOf("{");
    const jsonAt = start !== -1 && (objStart === -1 || start < objStart) ? start : objStart;
    if (jsonAt === -1) return [];
    try {
      const parsed: unknown = JSON.parse(res.stdout.slice(jsonAt));
      const list = Array.isArray(parsed) ? parsed
        : (typeof parsed === "object" && parsed !== null && Array.isArray((parsed as { installed?: unknown }).installed)
          ? (parsed as { installed: unknown[] }).installed : []);
      return list.flatMap((item): AgentPluginItem[] => {
        if (typeof item !== "object" || item === null) return [];
        const obj = item as Record<string, unknown>;
        const name = typeof obj.id === "string" ? obj.id : typeof obj.name === "string" ? obj.name : undefined;
        if (name === undefined) return [];
        return [{
          name,
          enabled: obj.enabled !== false,
          ...(typeof obj.version === "string" ? { version: obj.version } : {}),
          ...(typeof obj.scope === "string" ? { source: obj.scope } : {}),
          ...(typeof obj.installPath === "string" ? { path: obj.installPath } : {}),
        }];
      });
    } catch {
      return [];
    }
  },
  pluginAction(action, target) {
    return { argv: ["plugin", action, target] };
  },
  listSkills(roots) {
    const out: AgentSkillItem[] = [];
    const seen = new Set<string>();
    scanSkillsDir(join(roots.cwd, ".claude", "skills"), t("Project"), out, seen);
    scanSkillsDir(join(roots.home, ".claude", "skills"), t("User"), out, seen);
    return out;
  },
  listHooks(roots) {
    const out: AgentHookItem[] = [];
    const files = [
      { path: join(roots.home, ".claude", "settings.json"), label: t("User") },
      { path: join(roots.cwd, ".claude", "settings.json"), label: t("Project") },
      { path: join(roots.cwd, ".claude", "settings.local.json"), label: t("Local") },
    ];
    for (const file of files) {
      const settings = readJsonObject(file.path);
      extractHookGroups(settings.hooks, file.label, file.path, out);
    }
    return out;
  },
  async listAgents(_context, roots) {
    const out: AgentSubagentItem[] = [];
    const seen = new Set<string>();
    scanAgentsDir(join(roots.cwd, ".claude", "agents"), t("Project"), out, seen);
    scanAgentsDir(join(roots.home, ".claude", "agents"), t("User"), out, seen);
    return out;
  },
  sandboxState(roots) {
    const path = join(roots.home, ".claude", "settings.json");
    const settings = readJsonObject(path);
    const sandbox = typeof settings.sandbox === "object" && settings.sandbox !== null ? settings.sandbox as Record<string, unknown> : {};
    const mode = sandbox.enabled === true ? (sandbox.autoAllowBashIfSandboxed === true ? "auto-allow" : "regular") : "disabled";
    return { mode, path, choices: claudeSandboxChoices() };
  },
  setSandboxMode(roots, mode) {
    const path = join(roots.home, ".claude", "settings.json");
    const settings = readJsonObject(path);
    const sandbox = typeof settings.sandbox === "object" && settings.sandbox !== null ? { ...(settings.sandbox as Record<string, unknown>) } : {};
    if (mode === "disabled") {
      sandbox.enabled = false;
      sandbox.autoAllowBashIfSandboxed = false;
    } else {
      sandbox.enabled = true;
      sandbox.autoAllowBashIfSandboxed = mode === "auto-allow";
    }
    writeJsonObject(path, { ...settings, sandbox });
  },
  async releaseNotes(context) {
    const versionRes = await runQuick(context.executable, ["--version"], context, 5_000);
    const version = versionRes.ok ? versionRes.stdout.trim().split("\n")[0] : undefined;
    return {
      ...(version !== undefined ? { version } : {}),
      lines: version !== undefined ? [{ version, text: t("Installed Claude Code version: {version}", { version }) }] : [],
    };
  },
  doctorCommand(executable) {
    return { executable, args: ["doctor"], label: t("Claude diagnostics (claude doctor)") };
  },
};

const agySandboxChoices = () => [
  {
    value: "enabled", label: t("Turn on terminal sandbox"),
    detail: t("Limits the terminal with `--sandbox` starting with the next agy session"),
  },
  { value: "disabled", label: t("Turn off terminal sandbox"), detail: t("Runs commands without sandbox limits") },
];

export function agySandboxEnabled(home: string): boolean {
  const settings = readJsonObject(join(home, ".gemini", "antigravity-cli", "settings.json"));
  const sandbox = settings.sandbox;
  if (typeof sandbox === "boolean") return sandbox;
  if (typeof sandbox === "object" && sandbox !== null) return (sandbox as { enabled?: unknown }).enabled === true;
  return false;
}

export const agyExtras: AgentExtras = {
  async listPlugins(context): Promise<AgentPluginItem[]> {
    const res = await runQuick(context.executable, ["plugin", "list", "--json"], context);
    if (!res.ok) return [];
    const start = res.stdout.indexOf("[");
    if (start === -1) return [];
    try {
      const parsed: unknown = JSON.parse(res.stdout.slice(start));
      if (!Array.isArray(parsed)) return [];
      return parsed.flatMap((item): AgentPluginItem[] => {
        if (typeof item !== "object" || item === null) return [];
        const obj = item as Record<string, unknown>;
        const name = typeof obj.name === "string" ? obj.name : undefined;
        if (name === undefined) return [];
        const skills = Array.isArray(obj.skills) ? obj.skills.filter((s): s is string => typeof s === "string") : [];
        return [{
          name,
          enabled: obj.enabled !== false,
          ...(typeof obj.version === "string" ? { version: obj.version } : {}),
          ...(typeof obj.source === "string" ? { source: obj.source } : {}),
          ...(skills.length > 0 ? { description: t("Skills: {skills}", { skills: skills.join(", ") }) } : {}),
          ...(typeof obj.path === "string" ? { path: obj.path } : {}),
        }];
      });
    } catch {
      return [];
    }
  },
  pluginAction(action, target) {
    return { argv: ["plugin", action, target] };
  },
  listSkills(roots) {
    const out: AgentSkillItem[] = [];
    const seen = new Set<string>();
    scanSkillsDir(join(roots.cwd, ".agents", "skills"), t("Project"), out, seen);
    scanSkillsDir(join(roots.home, ".gemini", "config", "skills"), t("Global · gemini"), out, seen);
    scanSkillsDir(join(roots.home, ".agents", "skills"), t("User · agents"), out, seen);
    const pluginsDir = join(roots.home, ".gemini", "config", "plugins");
    if (existsSync(pluginsDir)) {
      try {
        for (const plugin of readdirSync(pluginsDir).sort()) {
          scanSkillsDir(join(pluginsDir, plugin, "skills"), t("Plugin · {plugin}", { plugin }), out, seen);
        }
      } catch {
      }
    }
    scanSkillsDir(join(roots.home, ".gemini", "antigravity-cli", "builtin", "skills"), t("Built-in"), out, seen);
    return out;
  },
  listHooks(roots) {
    const out: AgentHookItem[] = [];
    const files: { path: string; label: string }[] = [
      { path: join(roots.cwd, ".agents", "hooks.json"), label: t("Project") },
      { path: join(roots.home, ".gemini", "config", "hooks.json"), label: t("Global") },
    ];
    const pluginsDir = join(roots.home, ".gemini", "config", "plugins");
    if (existsSync(pluginsDir)) {
      try {
        for (const plugin of readdirSync(pluginsDir).sort()) {
          const hookFile = join(pluginsDir, plugin, "hooks.json");
          if (existsSync(hookFile)) files.push({ path: hookFile, label: t("Plugin · {plugin}", { plugin }) });
        }
      } catch {
      }
    }
    for (const file of files) {
      const root = readJsonObject(file.path);
      for (const [hookName, spec] of Object.entries(root)) {
        if (typeof spec !== "object" || spec === null || Array.isArray(spec)) continue;
        if ((spec as { enabled?: unknown }).enabled === false) continue;
        extractHookGroups(spec, `${file.label} · ${hookName}`, file.path, out);
      }
    }
    return out;
  },
  async listAgents(context, roots) {
    const out: AgentSubagentItem[] = [];
    const seen = new Set<string>();
    const res = await runQuick(context.executable, ["agents"], context, 8_000);
    if (res.ok) {
      for (const line of res.stdout.split("\n")) {
        const trimmed = line.trim();
        if (trimmed === "" || trimmed.startsWith("NAME") || trimmed.startsWith("No ")) continue;
        const [name, ...rest] = trimmed.split(/\s{2,}|\t/);
        if (name && !seen.has(name)) {
          seen.add(name);
          const description = rest.join(" · ").trim();
          out.push({ name, source: "agy", ...(description !== "" ? { description } : {}) });
        }
      }
    }
    scanAgentsDir(join(roots.cwd, ".agents", "agents"), t("Project"), out, seen);
    return out;
  },
  sandboxState(roots) {
    const path = join(roots.home, ".gemini", "antigravity-cli", "settings.json");
    return {
      mode: agySandboxEnabled(roots.home) ? "enabled" : "disabled",
      path,
      choices: agySandboxChoices(),
    };
  },
  setSandboxMode(roots, mode) {
    const path = join(roots.home, ".gemini", "antigravity-cli", "settings.json");
    const settings = readJsonObject(path);
    writeJsonObject(path, { ...settings, sandbox: mode === "enabled" });
  },
  async releaseNotes(context, roots) {
    const res = await runQuick(context.executable, ["changelog"], context, 10_000);
    if (res.ok && res.stdout.trim() !== "") return parseChangelog(res.stdout);
    const cached = join(roots.home, ".gemini", "antigravity-cli", "cache", "CHANGELOG.md");
    if (existsSync(cached)) {
      try { return parseChangelog(readFileSync(cached, "utf8")); } catch {}
    }
    return { lines: [] };
  },
  doctorCommand(executable) {
    return { executable, args: ["--version"], label: t("Check Antigravity CLI (agy --version)") };
  },
};
