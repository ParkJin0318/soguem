export interface GateCall {
  toolName: string;
  input: Record<string, unknown>;
  cwd?: string;
  mode?: string;
}

export type GateDecision = { kind: "ask" | "deny"; reason: string };

export interface GateEntry {
  judge(call: GateCall): GateDecision | undefined;
  asked?(call: GateCall, reason: string): void;
  passed?(call: GateCall): void;
  mode?(): string | undefined;
}

export const BROWSER_GATE_TOOL = "AgyBrowser";
