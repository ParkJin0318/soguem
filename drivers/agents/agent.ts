import type { AgentCapabilities, AgentKind } from "../../shared/session/agent-protocol.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import type { SessionHistoryEntry, SessionSearchResult } from "../../shared/session/history.ts";
import type { LocalTokenUsage } from "../../shared/session/plan-usage.ts";
import type { TokenLedgers } from "./token-ledger.ts";
import type { McpAction, McpServerState } from "../../shared/session/session-panel.ts";
import type { AgentConnection, SessionOpen } from "../connection/connection.ts";
import type { AgentLaunchCommand, AgentTransport } from "../connection/process.ts";
import type { GateCall, GateDecision } from "../gate/gate-call.ts";
import type { AgentExtras } from "./agent-extras.ts";
import type { SessionRecords } from "./session-records.ts";
import type { SessionStore } from "./session-store.ts";

export interface AgentMcpServer {
  name: string;
  url: string;
  headers: { name: string; value: string }[];
}

export interface AgentSessionSpec {
  agent: AgentKind;
  cwd: string;
  env: Record<string, string>;
  executable: string;
  systemPromptAppend?: string;
  packs: string[];
  mcpServers: AgentMcpServer[];
  additionalDirectories: string[];
  gateCommand?: string;
  gate?: (call: GateCall) => GateDecision | undefined;
  isolated?: boolean;
  noBuiltinTools?: boolean;
  thinkingOff?: boolean;
  thinkingDisplay?: "summarized" | "omitted";
  bare?: boolean;
  persona?: string;
  subagents?: Record<string, SubagentDefinition>;
  allowedTools?: string[];
  deniedTools?: string[];
  skipPermissions?: boolean;
}

export interface SubagentDefinition {
  description: string;
  prompt: string;
  tools?: string[];
  model?: string;
}

export interface AgentGateDialect {
  toolName(name: string): string;
  call(payload: unknown): GateCall | undefined;
  command(input: JSONValue): string | undefined;
  output(decision: GateDecision | undefined): unknown;
  hookCommand(command: string): string;
}

export interface AgentHookReply {
  code: number;
  stdout?: string;
  stderr?: string;
}

export interface AgentHookEdit {
  path: string;
  conversation?: string;
  subagent?: string;
}

export interface AgentHookNote {
  text: string;
  blocking: boolean;
}

export interface AgentHookDialect {
  edit(payload: unknown): AgentHookEdit | undefined;
  conversation(payload: unknown): string | undefined;
  afterEdit(note: AgentHookNote | undefined): AgentHookReply & { deferred?: boolean };
  inject(text: string | undefined): AgentHookReply;
}

export interface TerminalPackRow {
  name: string;
  state: "linked" | "missing" | "stale" | "blocked";
  path: string;
}

export interface TerminalPackSync {
  rows: TerminalPackRow[];
  created: string[];
  removed: string[];
}

export interface AgentTerminal {
  hasMcpServer(home: string, name: string): boolean | undefined;
  addMcpServer(name: string, command: readonly string[]): string[];
  removeMcpHint(name: string): string;
  packs?: {
    present(home: string): boolean;
    directory(home: string): string;
    status(home: string, packs: readonly string[], known: readonly string[]): TerminalPackRow[];
    sync(home: string, packs: readonly string[], known: readonly string[]): TerminalPackSync;
  };
}

export interface AgentRoots {
  home: string;
  cwd: string;
}

export interface AgentUserScope {
  id: string;
  title: string;
  root: string;
}

export interface AgentFile {
  path: string;
  label: string;
}

export interface AgentPlaces {
  instructionFiles(roots: AgentRoots): AgentFile[];
  userScopes(home: string): AgentUserScope[];
  settingsFiles(roots: AgentRoots): AgentFile[];
}

export interface AgentMcp {
  list?(context: { executable: string; env: Readonly<Record<string, string>>; cwd: string }): Promise<McpServerState[]>;
  action(action: McpAction, server: string): { argv: string[] } | undefined;
}

export interface AgentHistory {
  search(query: string, options: { home: string; limit: number; projectsRoot?: string }): Promise<SessionSearchResult>;
  latestIn(cwd: string, options: { home: string; excluding: ReadonlySet<string>; projectsRoot?: string }): SessionHistoryEntry | undefined;
  records?(options: { home: string; root?: string }): SessionRecords;
}

export interface AgentUsage {
  readonly plan?: boolean;
  localTokens?(home: string, now?: Date): LocalTokenUsage;
  ledgers?(options: { home: string; root?: string }): TokenLedgers;
}

export interface AgentDefinition {
  readonly kind: AgentKind;
  readonly label: string;
  readonly capabilities: AgentCapabilities;
  readonly gate: AgentGateDialect;
  readonly loginHint: string;
  validate(spec: AgentSessionSpec): void;
  command(spec: AgentSessionSpec): AgentLaunchCommand;
  connect(spec: AgentSessionSpec, open: SessionOpen, transport?: AgentTransport): AgentConnection;
  readonly places: AgentPlaces;
  readonly mcp: AgentMcp;
  readonly history?: AgentHistory;
  sessions(options: { home: string }): SessionStore;
  readonly usage?: AgentUsage;
  readonly extras?: AgentExtras;
  readonly hooks?: AgentHookDialect;
  readonly terminal?: AgentTerminal;
}

export function gateHookArguments(agent: AgentKind): string {
  return `session hook pre-tool-use --agent ${agent}`;
}

export function shellQuote(value: string): string {
  return `'${value.replaceAll("'", `'\\''`)}'`;
}

export function gateHookCommand(definition: AgentDefinition, spec: AgentSessionSpec): string | undefined {
  if (spec.gateCommand === undefined) return undefined;
  return definition.gate.hookCommand(`${spec.gateCommand} ${gateHookArguments(definition.kind)}`);
}

export const GATE_HOOK_TIMEOUT_SECONDS = 60;

export function gateCommandFor(env: Readonly<Record<string, string>>, resolve: (name: string, path: string | undefined) => string | undefined): string {
  const cli = env.SOGUEM_CLI_BIN || resolve("soguem", env.PATH) || "soguem";
  return shellQuote(cli);
}
