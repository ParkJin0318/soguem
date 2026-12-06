import { gateCommandFor, type AgentMcpServer, type AgentSessionSpec } from "../agents/agent.ts";
import type { GateCall, GateDecision, GateEntry } from "../gate/gate-call.ts";
import { GateHooks } from "../gate/gate-hooks.ts";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";
import type { AppToolServer } from "../tools/tool-server.ts";

export interface SessionWiringInput {
  key: string;
  toolsKey?: string;
  env: Readonly<Record<string, string>>;
  servers?: readonly AppToolServer[];
  gate: GateEntry;
  tools?: Pick<AgentSessionSpec, "deniedTools" | "noBuiltinTools">;
  resolveExecutable?: (name: string, path: string | undefined) => string | undefined;
  announced?: (toolName: string) => Promise<boolean>;
  endpoints?: McpHttpEndpoints;
  gates?: GateHooks;
}

export interface SessionServerSwitch {
  readonly names: readonly string[];
  enabled(name: string): boolean;
  reached(name: string): boolean;
  set(name: string, enabled: boolean): boolean;
}

export interface SessionWiring {
  readonly spec: Pick<AgentSessionSpec, "mcpServers" | "gateCommand" | "gate">;
  readonly servers: SessionServerSwitch;
  bindAnnounced(announced: (toolName: string) => Promise<boolean>): void;
  release(): void;
}

export function wireSession(input: SessionWiringInput): SessionWiring {
  const endpoints = input.endpoints ?? McpHttpEndpoints.shared;
  const gates = input.gates ?? GateHooks.shared;
  const toolsKey = input.toolsKey ?? input.key;
  const mcpServers: AgentMcpServer[] = endpoints.register(toolsKey, input.servers ?? [], input.announced);
  const policy = input.tools;
  const names = (input.servers ?? []).map((server) => server.name);
  const off = new Set<string>();
  const switchedOff = (toolName: string): GateDecision | undefined => {
    const server = mcpServerOf(toolName);
    return server !== undefined && off.has(server)
      ? { kind: "deny", reason: `MCP 서버 ${server} 는 이 세션에서 꺼져 있습니다. 그 도구를 다시 부르지 않습니다 — 필요하면 사람에게 /mcp 에서 켜 달라고 합니다.` }
      : undefined;
  };
  const entry: GateEntry = {
    ...input.gate,
    judge: (call) => switchedOff(call.toolName) ?? (policy === undefined ? undefined : toolPolicyDecision(policy, call.toolName)) ?? input.gate.judge(call),
  };
  const unregisterGate = gates.register(input.key, entry);
  const resolve = input.resolveExecutable ?? ((name) => (name.startsWith("/") ? name : Bun.which(name) ?? undefined));
  let released = false;
  return {
    spec: {
      mcpServers,
      gateCommand: gateCommandFor(input.env, resolve),
      gate: (call: GateCall): GateDecision | undefined => gates.judge(input.key, call),
    },
    servers: {
      names,
      enabled: (name) => !off.has(name),
      reached: (name) => endpoints.reached(toolsKey, name),
      set(name, enabled) {
        if (!names.includes(name)) return false;
        if (enabled) off.delete(name);
        else off.add(name);
        return true;
      },
    },
    bindAnnounced: (announced) => endpoints.bindAnnounced(toolsKey, announced),
    release() {
      if (released) return;
      released = true;
      unregisterGate();
      endpoints.unregister(toolsKey);
    },
  };
}

export function mcpServerOf(toolName: string): string | undefined {
  return /^mcp__(.+?)__/.exec(toolName)?.[1];
}

export function toolPolicyDecision(policy: Pick<AgentSessionSpec, "deniedTools" | "noBuiltinTools">, toolName: string): GateDecision | undefined {
  if (policy.deniedTools?.includes(toolName) === true) return { kind: "deny", reason: `이 세션에서는 ${toolName} 도구를 쓰지 않습니다.` };
  if (policy.noBuiltinTools === true && !toolName.startsWith("mcp__")) return { kind: "deny", reason: "이 세션에는 내장 도구가 없습니다. 앱이 실은 도구만 씁니다." };
  return undefined;
}
