import type { AgentKind } from "../../../shared/session/agent-protocol.ts";

export interface SummaryRunRequest {
  runID: string;
  agent?: AgentKind;
  executable: string;
  prompt: string;
  model: string;
  effort: string;
  outputSchema: Record<string, unknown>;
  cwd?: string;
  timeout: number;
}

export interface SummaryRunResult {
  text: string;
  structured?: Record<string, unknown>;
  failure?: string;
  exitCode: number;
  stderr: string;
}

export interface SummaryRunning {
  run(request: SummaryRunRequest): Promise<SummaryRunResult>;
}
