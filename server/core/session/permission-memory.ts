import { z } from "zod";
import type { LocalStore } from "../data/local-store.ts";
import { mainRepositoryRoot } from "../data/repository-root.ts";
import type { CatalogEntry } from "../../../drivers/index.ts";
import { AGENT_KINDS, LEGACY_AGENT_KIND, SESSION_MODE, canonicalModeID, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import type { TerminalLaunchTarget } from "../../../shared/session/launch-target.ts";
import { now } from "../../../shared/time.ts";

const MODE_KIND = "permissionModeMemory";
const CONFIG_KIND = "agentConfigMemory";

const rememberedModeSchema = z.object({
  id: z.string(),
  mode: z.string(),
  updatedAt: z.string().optional(),
});

const rememberedConfigSchema = z.object({
  id: z.string(),
  model: z.string().optional(),
  effort: z.string().optional(),
  updatedAt: z.string().optional(),
});

const AGENT_KIND = "sessionAgentMemory";
const LAST_AGENT_ID = "last";
const CATALOG_KIND = "agentModelCatalog";

const rememberedAgentSchema = z.object({
  id: z.string(),
  agent: z.enum(AGENT_KINDS),
  updatedAt: z.string().optional(),
});

const catalogSchema = z.object({
  id: z.enum(AGENT_KINDS),
  models: z.array(z.object({ value: z.string(), name: z.string(), description: z.string().optional() })),
  defaultModel: z.string().optional(),
  probedAt: z.number(),
});

export class PermissionModeMemory {
  constructor(private readonly store: LocalStore) {}

  static key(target: Pick<TerminalLaunchTarget, "directory" | "worktreeOf">, agent: AgentKind = LEGACY_AGENT_KIND): string {
    const directory = target.worktreeOf ?? target.directory;
    const root = mainRepositoryRoot(directory) ?? directory;
    return agent === LEGACY_AGENT_KIND ? root : `${agent}:${root}`;
  }

  mode(key: string): string | undefined {
    const stored = this.store.fetch(MODE_KIND, key, rememberedModeSchema)?.mode;
    return stored !== undefined && stored !== SESSION_MODE.plan ? canonicalModeID(stored) : undefined;
  }

  remember(key: string, mode: string): void {
    if (mode === SESSION_MODE.plan || mode === "") return;
    if (this.store.fetch(MODE_KIND, key, rememberedModeSchema)?.mode === mode) return;
    this.store.upsert(MODE_KIND, { id: key, mode, updatedAt: now() });
  }

  config(agent: AgentKind): { model?: string; effort?: string } {
    const stored = this.store.fetch(CONFIG_KIND, agent, rememberedConfigSchema);
    return {
      ...(stored?.model !== undefined ? { model: stored.model } : {}),
      ...(stored?.effort !== undefined ? { effort: stored.effort } : {}),
    };
  }

  rememberConfig(agent: AgentKind, change: { model?: string; effort?: string }): void {
    const current = this.store.fetch(CONFIG_KIND, agent, rememberedConfigSchema);
    const next = { id: agent, ...current, ...change, updatedAt: now() };
    if (current?.model === next.model && current?.effort === next.effort) return;
    this.store.upsert(CONFIG_KIND, next);
  }

  lastAgent(): AgentKind | undefined {
    return this.store.fetch(AGENT_KIND, LAST_AGENT_ID, rememberedAgentSchema)?.agent;
  }

  rememberAgent(agent: AgentKind): void {
    if (this.lastAgent() === agent) return;
    this.store.upsert(AGENT_KIND, { id: LAST_AGENT_ID, agent, updatedAt: now() });
  }

  catalog(): CatalogEntry[] {
    return this.store.fetchAll(CATALOG_KIND, catalogSchema).map((row) => ({
      agent: row.id,
      models: row.models.map((model) => ({ value: model.value, name: model.name, ...(model.description !== undefined ? { description: model.description } : {}) })),
      updatedAt: row.probedAt,
      ...(row.defaultModel !== undefined ? { defaultModel: row.defaultModel } : {}),
    }));
  }

  rememberCatalog(entry: CatalogEntry): void {
    this.store.upsert(CATALOG_KIND, {
      id: entry.agent, models: entry.models, probedAt: entry.updatedAt,
      ...(entry.defaultModel !== undefined ? { defaultModel: entry.defaultModel } : {}),
    });
  }
}
