import { z } from "zod";
import { GateHooks, ModelCatalog, probeAgentOptions, type AgentOptions, type Agents } from "../../drivers/index.ts";
import type { AgentKind } from "../../shared/session/agent-protocol.ts";
import { APP_OPERATIONS, SESSION_GATE_AGENTS, type AppSessionGate } from "../../tools/src/app/protocol.ts";
import { supportDirectory } from "../core/data/paths.ts";
import { agentExecutableSetting, agentExecutablesKey, serverAgents } from "../core/engine/agents.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import { SESSION_ENGINE } from "../core/session/engine.ts";
import { PermissionModeMemory } from "../core/session/permission-memory.ts";
import { SessionShellContext, resolveExecutable } from "../core/session/shell-environment.ts";

export const AGENT_BASE_MODULE = "agentBase";

const MODEL_PROBE_DELAY_MS = 3_000;

export interface AgentBaseOptions {
  probeModels?: boolean;
  probeAgent?: (agent: AgentKind) => Promise<AgentOptions | undefined>;
  agents?: Agents;
  delayMs?: number;
  changed?: () => void;
}

export interface AgentBase extends AppModule {
  refreshModels(): Promise<void>;
}

export function install(host: AppHost, options: AgentBaseOptions = {}): AgentBase {
  host.cli(APP_OPERATIONS.sessionGate, z.object({ key: z.string(), agent: z.enum(SESSION_GATE_AGENTS), payload: z.unknown() }),
    ({ key, agent, payload }): AppSessionGate => ({ output: GateHooks.shared.answer(key, agent, payload) }));

  const agents = options.agents ?? serverAgents();
  const shell = new SessionShellContext();
  let closed = false;
  let scheduled: string | undefined;
  let catalog: ModelCatalog | undefined;

  const probe = options.probeAgent ?? (async (agent: AgentKind): Promise<AgentOptions | undefined> => {
    if (options.probeModels !== true) return undefined;
    const environment = await shell.environment();
    const executable = resolveExecutable(agentExecutableSetting(host.settings, agent), environment.PATH);
    if (executable === undefined) return undefined;
    return probeAgentOptions({ definition: agents.get(agent), spec: { cwd: supportDirectory(), env: { ...environment }, executable } });
  });

  const owns = (): boolean => !host.onboarding && host.module(SESSION_ENGINE) === undefined;

  const refreshModels = async (): Promise<void> => {
    if (closed || !owns()) return;
    if (catalog === undefined) {
      const memory = new PermissionModeMemory(host.store);
      catalog = new ModelCatalog({
        agents, probe,
        restore: () => memory.catalog(),
        persist: (entry) => memory.rememberCatalog(entry),
        ...(options.changed !== undefined ? { changed: options.changed } : {}),
      });
    }
    await catalog.refresh();
  };

  return {
    name: AGENT_BASE_MODULE,
    refreshModels,
    reload(): void {
      if (closed || !owns()) return;
      const executables = agentExecutablesKey(host.settings);
      if (scheduled === executables) return;
      scheduled = executables;
      const timer = setTimeout(() => { void refreshModels().catch(() => undefined); }, options.delayMs ?? MODEL_PROBE_DELAY_MS);
      timer.unref?.();
    },
    shutdown(): void {
      closed = true;
    },
  };
}
