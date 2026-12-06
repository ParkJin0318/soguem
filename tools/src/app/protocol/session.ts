export const SESSION_GATE_ENV = "SOGUEM_SESSION_GATE";

export const SESSION_GATE_AGENTS = ["claude", "agy"] as const;
export type SessionGateAgent = (typeof SESSION_GATE_AGENTS)[number];

export interface SessionGateArgs {
  key: string;
  agent: SessionGateAgent;
  payload: unknown;
}

export interface AppSessionGate {
  output: unknown;
}
