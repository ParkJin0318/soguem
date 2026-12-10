import { t } from "../i18n.ts";
import type { ContextUsage } from "./context-usage.ts";
import type { JSONValue } from "./json-value.ts";

export const AGENT_KINDS = ["claude", "agy", "local"] as const;
export type AgentKind = (typeof AGENT_KINDS)[number];

export const LEGACY_AGENT_KIND: AgentKind = "claude";

export function isAgentKind(value: unknown): value is AgentKind {
  return (AGENT_KINDS as readonly unknown[]).includes(value);
}

const AGENT_LABELS: Record<AgentKind, () => string> = { claude: () => "Claude", agy: () => "Antigravity", local: () => t("Local model") };

export function agentLabel(agent: AgentKind): string {
  return AGENT_LABELS[agent]();
}

export interface AgentCapabilities {
  ultrathinkKeyword: boolean;
}

export const NO_AGENT_CAPABILITIES: AgentCapabilities = { ultrathinkKeyword: false };

export interface ImageAttachment {
  id: string;
  mediaType: string;
  data: Uint8Array;
}

export interface PeerOrigin {
  kind: "peer";
  from: string;
  name?: string;
}

export type PromptOrigin = { kind: "human" } | { kind: "auto-continuation" } | PeerOrigin;

export const TOOL_KINDS = ["read", "edit", "delete", "move", "search", "execute", "think", "fetch", "switch_mode", "other"] as const;
export type ToolKind = (typeof TOOL_KINDS)[number];

export type ToolStatus = "pending" | "in_progress" | "completed" | "failed";

export interface ToolLocation {
  path: string;
  line?: number;
}

export interface ToolDiff {
  path: string;
  oldText?: string;
  newText: string;
}

export interface ToolImage {
  mediaType: string;
  data: string;
}

export interface ToolProgress {
  activity?: string;
  toolUses?: number;
  tokens?: number;
}

export interface SubagentLaunch {
  type?: string;
  task?: string;
  prompt?: string;
  model?: string;
}

export interface ToolInputFacts {
  command?: string;
  path?: string;
  url?: string;
  summary?: string;
}

export interface ToolCallUpdate {
  toolCallId: string;
  name?: string;
  title?: string;
  kind?: ToolKind;
  status?: ToolStatus;
  rawInput?: JSONValue;
  facts?: ToolInputFacts;
  rawOutput?: JSONValue;
  text?: string;
  images?: ToolImage[];
  diffs?: ToolDiff[];
  locations?: ToolLocation[];
  progress?: ToolProgress;
  subagent?: SubagentLaunch;
  parentToolUseID?: string;
}

export const APP_MCP_SERVERS = ["turn", "session", "preview", "genui", "device", "desktop", "knowledge", "a2ui"] as const;

export function canonicalToolName(name: string): string {
  if (name.startsWith("mcp__")) return name;
  if (!name.startsWith("mcp_")) return name;
  const rest = name.slice(4);
  for (const server of APP_MCP_SERVERS) {
    if (rest.startsWith(`${server}_`)) return `mcp__${server}__${rest.slice(server.length + 1)}`;
  }
  const split = rest.indexOf("_");
  return split <= 0 ? name : `mcp__${rest.slice(0, split)}__${rest.slice(split + 1)}`;
}

export const SESSION_MODE = {
  default: "default",
  acceptEdits: "acceptEdits",
  plan: "plan",
  auto: "auto",
  bypass: "bypassPermissions",
} as const;

const STORED_MODE_IDS: Record<string, string> = { "accept-edits": SESSION_MODE.acceptEdits };

export function canonicalModeID(id: string): string {
  return Object.hasOwn(STORED_MODE_IDS, id) ? STORED_MODE_IDS[id]! : id;
}

export interface SessionMode {
  id: string;
  name: string;
  description?: string;
}

export interface SessionConfigChoice {
  value: string;
  name: string;
  description?: string;
}

export interface SessionConfigOption {
  id: string;
  name: string;
  category?: string;
  currentValue: string;
  options: SessionConfigChoice[];
}

export interface SessionCommand {
  name: string;
  description: string;
  hint?: string;
}

export interface PlanEntry {
  content: string;
  status: "pending" | "in_progress" | "completed";
}

export interface SessionCost {
  amount: number;
  currency: string;
}

export interface RateLimit {
  status: "allowed" | "allowed_warning" | "rejected";
  resetsAt?: number;
  window?: string;
  utilization?: number;
  usingOverage?: boolean;
}

export type NoticeSeverity = "info" | "warning" | "error";
export type CompactionStatus = "in_progress" | "completed" | "failed" | "cancelled";

export type SessionUpdate =
  | { kind: "userText"; text: string; messageID?: string }
  | { kind: "userImage"; mediaType: string; data: string }
  | { kind: "userRecorded"; messageID: string }
  | { kind: "userFile"; path: string; directory: boolean }
  | { kind: "interrupted" }
  | { kind: "agentText"; text: string; messageID?: string; parentToolUseID?: string }
  | { kind: "thought"; text: string; parentToolUseID?: string }
  | { kind: "toolCall"; update: ToolCallUpdate; created: boolean }
  | { kind: "commands"; commands: SessionCommand[] }
  | { kind: "mode"; modeID: string }
  | { kind: "configOptions"; options: SessionConfigOption[] }
  | { kind: "sessionInfo"; title?: string }
  | { kind: "conversationReset"; sessionID: string }
  | { kind: "usage"; used: number; size: number; cost?: SessionCost; rateLimit?: RateLimit; breakdown?: ContextUsage }
  | { kind: "plan"; entries: PlanEntry[] }
  | { kind: "notice"; severity: NoticeSeverity; title: string; description?: string }
  | { kind: "compaction"; id: string; status: CompactionStatus; summary?: string; error?: string }
  | { kind: "suggestions"; prompts: string[] }
  | { kind: "other" };

export function configByCategory(options: readonly SessionConfigOption[] | undefined, category: string): SessionConfigOption | undefined {
  return options?.find((option) => option.category === category || (option.category === undefined && option.id === category));
}

export type PermissionOptionKind = "allow_once" | "allow_always" | "reject_once" | "reject_always";

export interface PermissionOption {
  optionId: string;
  name: string;
  kind: PermissionOptionKind;
}

export interface PermissionRequest {
  toolUseID: string;
  toolName: string;
  title?: string;
  kind?: ToolKind;
  input: JSONValue;
  facts?: ToolInputFacts;
  diffs?: ToolDiff[];
  options: PermissionOption[];
  guardReason?: string;
  autoApprove?: boolean;
}

export type PermissionDecision = { kind: "selected"; optionId: string; feedback?: string } | { kind: "cancelled" };

export function optionOf(options: readonly PermissionOption[], want: "allow" | "reject"): PermissionOption | undefined {
  return options.find((option) => option.kind === `${want}_once`) ?? options.find((option) => option.kind.startsWith(want));
}

export interface ElicitationRequest {
  message: string;
  mode: "form" | "url";
  requestedSchema?: JSONValue;
  url?: string;
}

export interface TurnUsage {
  inputTokens?: number;
  outputTokens?: number;
  totalTokens?: number;
  cachedReadTokens?: number;
}
