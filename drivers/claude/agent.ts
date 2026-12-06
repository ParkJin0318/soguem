import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { JSONObject } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import { claudeExtras } from "../agents/agent-extras.ts";
import type { AgentDefinition, AgentGateDialect, AgentHookDialect, AgentSessionSpec, AgentTerminal } from "../agents/agent.ts";
import type { SessionOpen } from "../connection/connection.ts";
import type { AgentLaunchCommand } from "../connection/process.ts";
import type { GateCall } from "../gate/gate-call.ts";
import { ClaudeConnection } from "./connection.ts";
import { latestClaudeSessionIn, searchClaudeSessions } from "./history.ts";
import { claudeSessionRecords } from "./records.ts";
import { claudeTokenLedgers } from "./usage.ts";
import { claudeSessionStore } from "./store.ts";

export interface ClaudeAgentOptions {
  flagSettings?: () => JSONObject;
}

export const CLAUDE_FILE_CHECKPOINT_ENV = "CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING";

export const CLAUDE_ARTIFACT_ENV = "CLAUDE_CODE_ARTIFACT";

export const CLAUDE_CLIENT_APP_ENV = "CLAUDE_AGENT_SDK_CLIENT_APP";

const CLIENT_APP = "soguem";

function personSession(spec: AgentSessionSpec): boolean {
  return spec.bare !== true && spec.isolated !== true && spec.noBuiltinTools !== true;
}

export const CLAUDE_GATED_TOOLS = "Bash|Monitor|Grep|Glob|mcp__.*";

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

function text(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

export const claudeGate: AgentGateDialect = {
  toolName: (name) => name,
  call(payload): GateCall | undefined {
    const root = record(payload);
    const toolName = text(root.tool_name);
    if (toolName === undefined) return undefined;
    const cwd = text(root.cwd);
    const mode = text(root.permission_mode);
    return { toolName, input: record(root.tool_input), ...(cwd !== undefined ? { cwd } : {}), ...(mode !== undefined ? { mode } : {}) };
  },
  command: (input) => text(record(input).command),
  output(decision) {
    if (decision === undefined) return {};
    return { hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: decision.kind, permissionDecisionReason: decision.reason } };
  },
  hookCommand: (command) => command,
};

export interface ClaudeLaunchSession {
  sessionID: string;
  open: SessionOpen;
}

function flagLayer(spec: AgentSessionSpec, options: ClaudeAgentOptions): JSONObject {
  return {
    ...options.flagSettings?.(),
    ...(spec.isolated === true ? { disableClaudeAiConnectors: true } : {}),
  };
}

export function claudeArguments(spec: AgentSessionSpec, options: ClaudeAgentOptions, session?: ClaudeLaunchSession): string[] {
  const argv = [
    "--output-format", "stream-json", "--verbose", "--input-format", "stream-json",
    "--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool=stdio",
  ];
  if (spec.bare === true) {
    argv.push("--no-session-persistence");
    return argv;
  }
  argv.push("--forward-subagent-text");
  if (spec.thinkingOff === true) argv.push("--thinking=disabled");
  else argv.push("--thinking=adaptive", "--thinking-display", spec.thinkingDisplay ?? "summarized");
  if (spec.isolated === true) argv.push("--setting-sources", "", "--strict-mcp-config");
  const settings = flagLayer(spec, options);
  if (Object.keys(settings).length > 0) argv.push("--settings", JSON.stringify(settings));
  if (spec.noBuiltinTools === true) argv.push("--tools", "");
  if (spec.allowedTools !== undefined && spec.allowedTools.length > 0) argv.push("--allowedTools", spec.allowedTools.join(","));
  if (spec.deniedTools !== undefined && spec.deniedTools.length > 0) argv.push("--disallowedTools", spec.deniedTools.join(","));
  if (spec.persona !== undefined && spec.persona !== "") argv.push("--agent", spec.persona);
  if (spec.subagents !== undefined && Object.keys(spec.subagents).length > 0) argv.push("--agents", JSON.stringify(spec.subagents));
  if (spec.skipPermissions === true && process.getuid?.() !== 0) argv.push("--permission-mode", "bypassPermissions");
  if (process.getuid?.() !== 0) argv.push("--allow-dangerously-skip-permissions");
  for (const pack of spec.packs) argv.push("--plugin-dir", pack);
  for (const directory of spec.additionalDirectories) argv.push("--add-dir", directory);
  if (spec.mcpServers.length > 0) {
    const mcpServers: JSONObject = {};
    for (const server of spec.mcpServers) {
      mcpServers[server.name] = { type: "http", url: server.url, headers: Object.fromEntries(server.headers.map((header) => [header.name, header.value])) };
    }
    argv.push("--mcp-config", JSON.stringify({ mcpServers }));
  }
  if (session !== undefined) {
    const { open } = session;
    if (open.kind === "new") {
      argv.push("--session-id", session.sessionID);
    } else if (open.kind === "resume") {
      argv.push("--resume", open.sessionID);
    } else {
      argv.push("--resume", open.sessionID, "--fork-session", "--session-id", session.sessionID);
      if (open.at !== undefined) argv.push("--resume-session-at", open.at);
    }
  }
  return argv;
}

export function claudeCommand(spec: AgentSessionSpec, options: ClaudeAgentOptions, session?: ClaudeLaunchSession): AgentLaunchCommand {
  const { NODE_OPTIONS: _node, ...env } = spec.env;
  return {
    argv: [spec.executable, ...claudeArguments(spec, options, session)],
    cwd: spec.cwd,
    env: {
      ...env, CLAUDE_CODE_ENTRYPOINT: env.CLAUDE_CODE_ENTRYPOINT || "sdk-cli",
      [CLAUDE_CLIENT_APP_ENV]: env[CLAUDE_CLIENT_APP_ENV] || CLIENT_APP,
      CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS: "1",
      ...(spec.bare === true ? {} : { [CLAUDE_FILE_CHECKPOINT_ENV]: "true" }),
      ...(personSession(spec) ? { [CLAUDE_ARTIFACT_ENV]: env[CLAUDE_ARTIFACT_ENV] || "1" } : {}),
    },
  };
}

export const claudeHooks: AgentHookDialect = {
  edit(payload) {
    const root = typeof payload === "object" && payload !== null ? payload as Record<string, unknown> : {};
    const input = typeof root.tool_input === "object" && root.tool_input !== null ? root.tool_input as Record<string, unknown> : {};
    const path = input.file_path;
    if (typeof path !== "string" || path === "") return undefined;
    return {
      path,
      ...(typeof root.session_id === "string" ? { conversation: root.session_id } : {}),
      ...(typeof root.agent_id === "string" ? { subagent: root.agent_id } : {}),
    };
  },
  conversation: (payload) => {
    const id = typeof payload === "object" && payload !== null ? (payload as Record<string, unknown>).session_id : undefined;
    return typeof id === "string" ? id : undefined;
  },
  afterEdit(note) {
    if (note === undefined) return { code: 0 };
    if (note.blocking) return { code: 2, stderr: `${note.text}\n` };
    return { code: 0, stdout: `${JSON.stringify({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: note.text } })}\n` };
  },
  inject: () => ({ code: 0 }),
};

export const claudeTerminal: AgentTerminal = {
  hasMcpServer(home, name) {
    let source: string;
    try {
      source = readFileSync(join(home, ".claude.json"), "utf8");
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
  addMcpServer: (name, command) => ["mcp", "add", "--scope", "user", name, "--", ...command],
  removeMcpHint: (name) => `claude mcp remove ${name}`,
};

export function claudeAgent(options: ClaudeAgentOptions = {}): AgentDefinition {
  const definition: AgentDefinition = {
    kind: "claude",
    label: "Claude",
    capabilities: { ultrathinkKeyword: true },
    gate: claudeGate,
    get loginHint() { return t("You need to sign in to Claude. Sign in from Terminal, then open it again."); },
    places: {
      instructionFiles: ({ home, cwd }) => [
        { path: join(home, ".claude", "CLAUDE.md"), label: t("User") },
        { path: join(cwd, "CLAUDE.md"), label: t("Project") },
        { path: join(cwd, ".claude", "CLAUDE.md"), label: t("Project · .claude") },
        { path: join(cwd, "CLAUDE.local.md"), label: t("Local") },
      ],
      userScopes: (home) => [{ id: "~/.claude", title: t("Global"), root: join(home, ".claude") }],
      settingsFiles: ({ home, cwd }) => [
        { path: join(home, ".claude", "settings.json"), label: t("User") },
        { path: join(cwd, ".claude", "settings.json"), label: t("Project") },
        { path: join(cwd, ".claude", "settings.local.json"), label: t("Local") },
      ],
    },
    mcp: { action: () => undefined },
    history: { search: searchClaudeSessions, latestIn: latestClaudeSessionIn, records: claudeSessionRecords },
    sessions: claudeSessionStore,
    usage: { plan: true, ledgers: claudeTokenLedgers },
    extras: claudeExtras,
    hooks: claudeHooks,
    terminal: claudeTerminal,
    validate: () => undefined,
    command: (spec) => claudeCommand(spec, options),
    connect(spec, open, transport) {
      return new ClaudeConnection({
        spec, open,
        command: (session) => claudeCommand(spec, options, session),
        ...(transport !== undefined ? { transport } : {}),
      });
    },
  };
  return definition;
}
