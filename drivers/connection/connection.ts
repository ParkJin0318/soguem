import type {
  ElicitationRequest, ImageAttachment, PermissionDecision, PermissionRequest, PromptOrigin, SessionConfigOption, SessionMode, SessionUpdate, TurnUsage,
} from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import type { PlanUsage } from "../../shared/session/plan-usage.ts";
import type { McpAction, McpServerState } from "../../shared/session/session-panel.ts";

export interface PromptInput {
  text: string;
  images: readonly ImageAttachment[];
  files: readonly { path: string; directory: boolean }[];
  origin?: PromptOrigin;
}

export type SessionOpen =
  | { kind: "new" }
  | { kind: "resume"; sessionID: string; replay: boolean }
  | { kind: "fork"; sessionID: string; at?: string };

export interface SessionAbilities {
  fork: boolean;
  steering: boolean;
  denyFeedback: boolean;
  sideQuestion: boolean;
  stopTask: boolean;
  mcpControl: boolean;
  taskOutput: boolean;
  fileRewind: boolean;
  reload: boolean;
  inspect: boolean;
  background: boolean;
  rename: boolean;
}

export const NO_SESSION_ABILITIES: SessionAbilities = {
  fork: false, steering: false, denyFeedback: false, sideQuestion: false, stopTask: false, mcpControl: false,
  taskOutput: false, fileRewind: false, reload: false, inspect: false, background: false, rename: false,
};

export interface SessionOpened {
  sessionID: string;
  modes?: { current?: string; modes: SessionMode[] };
  configOptions?: SessionConfigOption[];
  abilities: SessionAbilities;
  agentVersion?: string;
}

export interface TurnResult {
  stopReason: string;
  usage?: TurnUsage;
}

export type ForkPoint = { cursor: string } | { message: string } | { turn: number };

export interface ListedSession {
  sessionID: string;
  title?: string;
  updatedAt?: string;
  cwd?: string;
}

export interface SessionClose {
  discard?: boolean;
}

export interface AgentOptions {
  modes: SessionMode[];
  configOptions: SessionConfigOption[];
}

export interface TaskOutput {
  text: string;
  truncated: boolean;
}

export interface FileRewind {
  canRewind: boolean;
  files: string[];
  removed?: string[];
  restored?: string[];
  insertions?: number;
  deletions?: number;
  error?: string;
}

export const AGENT_INSPECT_TOPICS = ["status", "permissions", "hooks"] as const;
export type AgentInspectTopic = (typeof AGENT_INSPECT_TOPICS)[number];

export interface InspectSection {
  title: string;
  rows: { title: string; detail?: string; trailing?: string }[];
}

export interface ReloadOutcome {
  summary: string;
}

export type SteerOutcome = "injected" | "idle";

export type AgentTurnEvent = { kind: "began" } | { kind: "ended"; result: TurnResult; failure?: string };

export interface AgentConnectionEvents {
  update(update: SessionUpdate): void;
  permission(request: PermissionRequest, withdrawn?: AbortSignal): Promise<PermissionDecision>;
  elicitation(request: ElicitationRequest, withdrawn?: AbortSignal): Promise<JSONValue>;
  backgroundTask?(update: BackgroundTaskUpdate): void;
  mcpServers?(servers: McpServerState[]): void;
  agentTurn?(event: AgentTurnEvent): void;
  exited(code: number, stderrTail: string): void;
}

export interface McpSignIn {
  url?: string;
  reconnects: boolean;
}

export interface AgentMcpControl {
  status(): Promise<McpServerState[]>;
  act(action: McpAction, server: string): Promise<void>;
  signIn?(server: string): Promise<McpSignIn>;
}

export interface AgentConnection {
  readonly isRunning: boolean;
  start(events: AgentConnectionEvents): number | undefined;
  open(): Promise<SessionOpened>;
  prompt(input: PromptInput): Promise<TurnResult>;
  steer(input: PromptInput): Promise<SteerOutcome>;
  cancel(): void;
  setConfig(configID: string, value: string): Promise<SessionConfigOption[] | undefined>;
  listSessions(cwd: string): Promise<ListedSession[]>;
  fork(point?: ForkPoint): Promise<SessionOpen>;
  options(): Promise<AgentOptions>;
  readonly subagents?: { readonly tool: string; transcripts(): Promise<SessionUpdate[][]> };
  sideQuestion?(question: string): Promise<string | undefined>;
  stopTask?(taskID: string): Promise<void>;
  taskOutput?(taskID: string): Promise<TaskOutput | undefined>;
  rewindFiles?(point: ForkPoint, options: { dryRun: boolean }): Promise<FileRewind>;
  reload?(): Promise<ReloadOutcome>;
  inspect?(topic: AgentInspectTopic): Promise<InspectSection[]>;
  sendToBackground?(toolUseID?: string): Promise<void>;
  rename?(title: string): Promise<void>;
  planUsage?(): Promise<PlanUsage>;
  readonly mcp?: AgentMcpControl;
  close(options?: SessionClose): Promise<void>;
  closeInput(): void;
  signal(signal: number): void;
}

export { AgentAuthRequired, AgentError, AgentUnsupported, agentErrorCode, connectionErrorText, type AgentErrorCode } from "./errors.ts";
