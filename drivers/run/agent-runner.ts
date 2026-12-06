import type { AgentKind } from "../../shared/session/agent-protocol.ts";

export interface AgentRunPlan {
  prompt: string;
  agent?: AgentKind;
  model: string;
  effort?: string;
  outputSchema?: Record<string, unknown>;
  builtinTools?: string[];
  pluginDirs: string[];
  addDirs: string[];
  appendSystemPrompt?: string;
}

export interface AgentRunRequest {
  runID: string;
  executable: string;
  plan: AgentRunPlan;
  cwd?: string;
  timeout: number;
  environment?: Readonly<Record<string, string>>;
}

export interface AgentRunResult {
  readonly text: string;
  readonly structured?: Record<string, unknown>;
  readonly failure?: string;
  readonly exitCode: number;
  readonly stderr: string;
}

export class AgentRunError extends Error {
  constructor(readonly kind: "launchFailed" | "timedOut", message: string, readonly detail: string = message) {
    super(message);
    this.name = "AgentRunError";
  }

  static launchFailed(detail: string): AgentRunError {
    return new AgentRunError("launchFailed", `launchFailed("${detail}")`, detail);
  }

  static timedOut(seconds: number): AgentRunError {
    return new AgentRunError("timedOut", `timedOut(${seconds})`);
  }
}

export interface AgentRunner {
  run(request: AgentRunRequest): Promise<AgentRunResult>;
}
