import { isAgentKind, type AgentKind } from "./agent-protocol.ts";

export interface ModelRef {
  agent: AgentKind;
  model: string;
}

export function modelKey(ref: ModelRef): string {
  return `${ref.agent}:${ref.model}`;
}

export function parseModelKey(key: string): ModelRef | undefined {
  const split = key.indexOf(":");
  if (split <= 0) return undefined;
  const agent = key.slice(0, split);
  const model = key.slice(split + 1);
  return isAgentKind(agent) && model !== "" ? { agent, model } : undefined;
}

export interface SessionModelItem {
  key: string;
  label: string;
  detail?: string;
  current: boolean;
}

export interface SessionModelGroup {
  agent: AgentKind;
  label: string;
  items: SessionModelItem[];
}

export interface SessionModelMenu {
  groups: SessionModelGroup[];
}

export interface SessionExtraOption {
  id: string;
  label: string;
  current: string;
  choices: { value: string; label: string; detail?: string }[];
}
