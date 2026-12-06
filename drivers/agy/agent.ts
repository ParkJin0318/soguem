import { existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, delimiter, join } from "node:path";
import { canonicalToolName } from "../../shared/session/agent-protocol.ts";
import type { McpServerState } from "../../shared/session/session-panel.ts";
import type { JSONObject } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import { BROWSER_GATE_TOOL, type GateCall } from "../gate/gate-call.ts";
import {
  GATE_HOOK_TIMEOUT_SECONDS, gateHookCommand,
  type AgentDefinition, type AgentGateDialect, type AgentHookDialect, type AgentSessionSpec, type AgentTerminal, type TerminalPackRow,
} from "../agents/agent.ts";
import { agyExtras, agySandboxEnabled } from "../agents/agent-extras.ts";
import { AgentUnsupported } from "../connection/errors.ts";
import { AgyBlanks } from "./blanks.ts";
import { AgyConnection } from "./connection.ts";
import { agySubagentSpawns, agyToolResults } from "./conversation-db.ts";
import { latestAgySessionIn, searchAgySessions } from "./history.ts";
import { agyPackBins, agyPluginSource, agyPluginState, syncAgyPlugins } from "./plugin.ts";
import { agySessionRecords } from "./records.ts";
import { agySessionStore } from "./store.ts";
import { agyTokenLedgers, readAgyMonthlyUsage } from "./usage.ts";

const STDIO_SUBCOMMAND = "acp";

export interface AgyAgentOptions {
  workspace: string;
  knownPacks?: readonly string[];
  isolatedHome?: string;
}

export function agyWorkspace(dataDirectory: string): string {
  return join(dataDirectory, "agy-workspace");
}

export function agyIsolatedHome(dataDirectory: string): string {
  return join(dataDirectory, "agy-isolated");
}

function agyHome(home: string): string {
  return join(home, ".gemini");
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

function text(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

function gateToolName(name: string): string {
  switch (name) {
    case "run_command":
    case "send_command_input":
      return "Bash";
    case "grep_search":
      return "Grep";
    case "find_by_name":
      return "Glob";
    default:
      return name.startsWith("browser") ? BROWSER_GATE_TOOL : canonicalToolName(name);
  }
}

export const agyGate: AgentGateDialect = {
  toolName: gateToolName,
  call(payload): GateCall | undefined {
    const root = record(payload);
    const call = record(root.toolCall);
    const name = text(call.name);
    if (name === undefined) return undefined;
    const { toolSummary: _summary, ...args } = record(call.args);
    const at = text(args.Cwd) ?? text(root.cwd);
    const where = at !== undefined ? { cwd: at } : {};
    const toolName = gateToolName(name);
    switch (name) {
      case "run_command":
        return { toolName, input: { command: text(args.CommandLine) ?? "" }, ...where };
      case "send_command_input":
        return { toolName, input: { command: text(args.Input) ?? "" }, ...where };
      case "grep_search":
        return { toolName, input: { pattern: text(args.Query) ?? "", ...(text(args.SearchPath) !== undefined ? { path: text(args.SearchPath) } : {}) }, ...where };
      case "find_by_name":
        return { toolName, input: { pattern: text(args.Pattern) ?? "", ...(text(args.SearchDirectory) !== undefined ? { path: text(args.SearchDirectory) } : {}) }, ...where };
      default:
        return { toolName, input: args, ...where };
    }
  },
  command: (input) => text(record(input).CommandLine) ?? text(record(input).Input) ?? text(record(input).command),
  output(decision) {
    if (decision === undefined) return null;
    return { decision: decision.kind === "ask" ? "force_ask" : "deny", reason: decision.reason };
  },
  hookCommand: (command) => command,
};

export function prepareAgyWorkspace(workspace: string, hook: string | undefined, packs: readonly string[], shadow: readonly string[] = []): void {
  const agents = join(workspace, ".agents");
  mkdirSync(agents, { recursive: true });
  const hooks: JSONObject = hook === undefined ? {} : {
    soguem: { PreToolUse: [{ matcher: "*", hooks: [{ type: "command", command: hook, timeout: GATE_HOOK_TIMEOUT_SECONDS }] }] },
  };
  const target = join(agents, "hooks.json");
  const staging = `${target}.${process.pid}.${Date.now()}`;
  writeFileSync(staging, `${JSON.stringify(hooks, null, 2)}\n`, { mode: 0o444 });
  renameSync(staging, target);
  syncAgyPlugins({ directory: join(agents, "plugins"), packs, shadow });
  dropSkillLinks(join(agents, "skills"));
}

function dropSkillLinks(skills: string): void {
  let entries: string[];
  try {
    entries = readdirSync(skills);
  } catch {
    return;
  }
  for (const entry of entries) {
    const path = join(skills, entry);
    try {
      if (lstatSync(path).isSymbolicLink()) rmSync(path, { force: true });
    } catch {
    }
  }
}

export function agySubagentSessions(sessionID: string, dataRoot: string): string[] {
  return agySubagentSpawns(dataRoot, sessionID).map((entry) => entry.id);
}

export function parseAgyMcpList(output: string): McpServerState[] {
  return output.split("\n").flatMap((line): McpServerState[] => {
    const fields = line.trim().split(/\s{2,}/);
    if (fields.length < 3 || fields[0] === "NAME") return [];
    const [name, type, status, ...rest] = fields as [string, string, string, ...string[]];
    const detail = [type, rest.join(" ")].filter((part) => part !== "").join(" · ");
    return [{ name, status, ...(detail !== "" ? { detail } : {}) }];
  });
}

async function agyMcpList(context: { executable: string; env: Readonly<Record<string, string>>; cwd: string }): Promise<McpServerState[]> {
  const process = Bun.spawn([context.executable, "mcp", "list"], { cwd: context.cwd, env: { ...context.env }, stdin: "ignore", stdout: "pipe", stderr: "ignore" });
  const timer = setTimeout(() => process.kill(), 15_000);
  try {
    const output = await new Response(process.stdout).text();
    return (await process.exited) === 0 ? parseAgyMcpList(output) : [];
  } finally {
    clearTimeout(timer);
  }
}

function agyRuleFiles(cwd: string): { path: string; label: string }[] {
  const directory = join(cwd, ".agents", "rules");
  try {
    return readdirSync(directory).filter((name) => name.endsWith(".md")).sort().map((name) => ({ path: join(directory, name), label: t("Rule · {name}", { name }) }));
  } catch {
    return [];
  }
}

const EDIT_TOOLS: ReadonlySet<string> = new Set(["write_file", "write_to_file", "replace_file_content", "multi_replace_file_content", "edit_file"]);
const EDIT_PATH_KEYS = ["Path", "TargetFile", "AbsolutePath", "file_path"] as const;

export const agyHooks: AgentHookDialect = {
  edit(payload) {
    const root = record(payload);
    const call = record(root.toolCall);
    const name = text(call.name);
    if (name === undefined || !EDIT_TOOLS.has(name)) return undefined;
    const args = record(call.args);
    const path = EDIT_PATH_KEYS.map((key) => text(args[key])).find((value) => value !== undefined && value !== "");
    if (path === undefined) return undefined;
    const conversation = text(root.conversationId);
    return { path, ...(conversation !== undefined ? { conversation } : {}) };
  },
  conversation: (payload) => text(record(payload).conversationId),
  afterEdit: (note) => ({ code: 0, stdout: "{}\n", ...(note !== undefined ? { deferred: true } : {}) }),
  inject: (note) => ({
    code: 0,
    stdout: `${JSON.stringify(note === undefined || note === "" ? {} : { injectSteps: [{ systemMessage: { systemMessage: note } }] })}\n`,
  }),
};

function agyMcpConfig(home: string): string {
  return join(agyHome(home), "config", "mcp_config.json");
}

function agyUserPlugins(home: string): string {
  return join(agyHome(home), "config", "plugins");
}

function terminalPackRows(home: string, packs: readonly string[]): TerminalPackRow[] {
  const directory = agyUserPlugins(home);
  return packs.map((pack): TerminalPackRow => {
    const path = join(directory, basename(pack));
    const state = agyPluginState(path, pack);
    return { name: basename(pack), path, state: state === "ours" ? "linked" : state === "stale" ? "stale" : state === "foreign" ? "blocked" : "missing" };
  });
}

export const agyTerminal: AgentTerminal = {
  hasMcpServer(home, name) {
    let source: string;
    try {
      source = readFileSync(agyMcpConfig(home), "utf8");
    } catch (error) {
      return (error as NodeJS.ErrnoException).code === "ENOENT" ? false : undefined;
    }
    try {
      const servers = (JSON.parse(source) as { mcpServers?: unknown }).mcpServers;
      return typeof servers === "object" && servers !== null && Object.hasOwn(servers, name);
    } catch {
      return undefined;
    }
  },
  addMcpServer: (name, command) => ["mcp", "add", name, "--", ...command],
  removeMcpHint: (name) => `agy mcp remove ${name}`,
  packs: {
    present: (home) => existsSync(agyHome(home)),
    directory: agyUserPlugins,
    status: (home, packs) => terminalPackRows(home, packs),
    sync(home, packs) {
      const directory = agyUserPlugins(home);
      const before = new Set(packs.filter((pack) => agyPluginSource(join(directory, basename(pack))) === pack).map((pack) => basename(pack)));
      const result = syncAgyPlugins({ directory, packs });
      return { rows: terminalPackRows(home, packs), created: result.written.filter((name) => !before.has(name)), removed: result.removed };
    },
  },
};

export function agyAgent(options: AgyAgentOptions): AgentDefinition {
  const isolatedHome = (spec: AgentSessionSpec): string | undefined => (spec.isolated === true ? options.isolatedHome : undefined);
  const dataRoot = (spec: AgentSessionSpec): string => join(isolatedHome(spec) ?? agyHome(spec.env.HOME || homedir()), "antigravity-cli");
  const definition: AgentDefinition = {
    kind: "agy",
    label: "Antigravity",
    capabilities: { ultrathinkKeyword: false },
    gate: agyGate,
    places: {
      instructionFiles: ({ home, cwd }) => [
        { path: join(home, ".gemini", "AGENTS.md"), label: t("User") },
        { path: join(cwd, "AGENTS.md"), label: t("Project") },
        { path: join(cwd, "GEMINI.md"), label: t("Project · GEMINI") },
        ...agyRuleFiles(cwd),
      ],
      userScopes: (home) => [
        { id: "~/.agents", title: t("Global · Antigravity"), root: join(home, ".agents") },
        { id: "~/.gemini/config", title: t("Global · Antigravity (gemini)"), root: join(agyHome(home), "config") },
      ],
      settingsFiles: ({ home }) => [{ path: join(home, ".gemini", "antigravity-cli", "settings.json"), label: t("User") }],
    },
    mcp: {
      list: agyMcpList,
      action: (action, server) => (action === "reconnect" ? undefined : { argv: ["mcp", action, server] }),
    },
    history: { search: searchAgySessions, latestIn: latestAgySessionIn, records: agySessionRecords },
    sessions: agySessionStore,
    usage: { plan: true, localTokens: readAgyMonthlyUsage, ledgers: agyTokenLedgers },
    extras: agyExtras,
    hooks: agyHooks,
    terminal: agyTerminal,
    get loginHint() { return t("You need to sign in to Antigravity (agy). Sign in from Terminal, then open it again."); },
    validate(spec: AgentSessionSpec) {
      if (spec.bare === true) return;
      if (spec.isolated === true && options.isolatedHome === undefined) throw new AgentUnsupported(t("Antigravity wasn't given a place to start a session that skips your settings."));
      if (spec.thinkingOff === true) throw new AgentUnsupported(t("Antigravity can't start a session with thinking turned off."));
      if (spec.subagents !== undefined && Object.keys(spec.subagents).length > 0) {
        throw new AgentUnsupported(t("Antigravity doesn't take session-only subagent definitions. Put them in the plugin's agents folder."));
      }
      const blocks = spec.noBuiltinTools === true || (spec.deniedTools?.length ?? 0) > 0;
      if (blocks && spec.gateCommand === undefined) throw new AgentUnsupported(t("Antigravity's tools are blocked through the gate, so it can't start a session that removes tools without a gate."));
    },
    command(spec: AgentSessionSpec) {
      if (spec.bare === true) return { argv: [spec.executable, STDIO_SUBCOMMAND], cwd: spec.cwd, env: { ...spec.env } };
      const isolated = isolatedHome(spec);
      const workspace = isolated === undefined ? options.workspace : join(isolated, "workspace");
      const loaded = new Set(spec.packs.map((pack) => basename(pack)));
      prepareAgyWorkspace(workspace, gateHookCommand(definition, spec), spec.packs, (options.knownPacks ?? []).filter((name) => !loaded.has(name)));
      const bins = agyPackBins(spec.packs);
      const env = bins.length === 0 ? { ...spec.env } : { ...spec.env, PATH: [...bins, ...(spec.env.PATH ? [spec.env.PATH] : [])].join(delimiter) };
      const flags = [
        ...(isolated !== undefined ? ["--gemini-dir", isolated] : agySandboxEnabled(spec.env.HOME || homedir()) ? ["--sandbox"] : []),
        ...(spec.persona !== undefined && spec.persona !== "" ? ["--agent", spec.persona] : []),
      ];
      return { argv: [spec.executable, STDIO_SUBCOMMAND, ...flags, "--add-dir", workspace], cwd: spec.cwd, env };
    },
    connect(spec, open, transport) {
      const append = spec.systemPromptAppend;
      return new AgyConnection({
        spec, open,
        command: definition.command(spec),
        sessionParams: {
          ...(spec.additionalDirectories.length > 0 ? { additionalDirectories: spec.additionalDirectories } : {}),
          ...(spec.bare !== true && append !== undefined && append !== "" ? { _meta: { antigravity: { systemPrompt: { append } } } } : {}),
        },
        dataRoot: dataRoot(spec),
        subagentSessions: (sessionID) => agySubagentSessions(sessionID, dataRoot(spec)),
        toolResults: (sessionID) => agyToolResults(dataRoot(spec), sessionID),
        blanks: AgyBlanks.shared,
        ...(transport !== undefined ? { transport } : {}),
      });
    },
  };
  return definition;
}
