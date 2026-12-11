import type { GateCall, GateDecision, AppToolServer } from "../../../drivers/index.ts";
import { t } from "../../../shared/i18n.ts";

export type { GateCall, GateDecision } from "../../../drivers/index.ts";

export interface SessionExtensionContext {
  sessionID?: string;
  cwd?: string;
  worktreeOf?: string;
  workerOf?: string;
}

export interface SessionGate {
  decide(call: GateCall): GateDecision | undefined;
  turnStarted?(): void;
}

export interface SessionContribution {
  mcpServers?: Record<string, AppToolServer>;
  gates?: SessionGate[];
  pluginDirs?: string[];
  autoAllow?: string[];
  autoAllowWhen?: (toolName: string, input: unknown) => boolean;
  systemPrompt?: string;
  environment?: Record<string, string>;
  turnBox?: false;
}

export interface SessionExtension {
  readonly name: string;
  contribute(context: SessionExtensionContext): SessionContribution;
  retain?(ids: ReadonlySet<string>): void;
}

export interface MergedContribution {
  mcpServers: AppToolServer[];
  gates: SessionGate[];
  pluginDirs: string[];
  autoAllow: Set<string>;
  autoAllowWhen: ((toolName: string, input: unknown) => boolean)[];
  systemPrompt: string[];
  environment: Record<string, string>;
}

export function mergeContributions(contributions: readonly SessionContribution[]): MergedContribution {
  const servers = new Map<string, AppToolServer>();
  const merged: MergedContribution = {
    mcpServers: [], gates: [], pluginDirs: [], autoAllow: new Set(), autoAllowWhen: [], systemPrompt: [], environment: {},
  };
  for (const contribution of contributions) {
    for (const [name, server] of Object.entries(contribution.mcpServers ?? {})) {
      if (servers.has(name)) throw new Error(t("MCP server name already loaded: {name}", { name }));
      if (server.name !== name) throw new Error(t("MCP server names don't match: {name} ≠ {name2}", { name, name2: server.name }));
      servers.set(name, server);
    }
    merged.gates.push(...(contribution.gates ?? []));
    for (const path of contribution.pluginDirs ?? []) if (!merged.pluginDirs.includes(path)) merged.pluginDirs.push(path);
    for (const name of contribution.autoAllow ?? []) merged.autoAllow.add(name);
    if (contribution.autoAllowWhen !== undefined) merged.autoAllowWhen.push(contribution.autoAllowWhen);
    const prompt = contribution.systemPrompt?.trim();
    if (prompt !== undefined && prompt !== "") merged.systemPrompt.push(prompt);
    for (const [name, value] of Object.entries(contribution.environment ?? {})) {
      if (Object.hasOwn(merged.environment, name)) throw new Error(t("Session env already set: {name}", { name }));
      merged.environment[name] = value;
    }
  }
  merged.mcpServers = [...servers.values()];
  return merged;
}

export function runGates(gates: readonly SessionGate[], call: GateCall): GateDecision | undefined {
  let ask: GateDecision | undefined;
  for (const gate of gates) {
    let decision: GateDecision | undefined;
    try {
      decision = gate.decide(call);
    } catch {
      decision = { kind: "ask", reason: t("A gate couldn't judge this call, so it asks you.") };
    }
    if (decision?.kind === "deny") return decision;
    if (decision?.kind === "ask") ask ??= decision;
  }
  return ask;
}
