import { configByCategory, type SessionConfigChoice, type SessionConfigOption, type AgentKind } from "../../shared/session/agent-protocol.ts";
import type { Agents } from "../agents/agents.ts";
import type { AgentOptions } from "./probe.ts";

export interface CatalogEntry {
  agent: AgentKind;
  models: SessionConfigChoice[];
  defaultModel?: string;
  updatedAt: number;
}

export interface ModelCatalogInit {
  agents: Agents;
  probe: (agent: AgentKind) => Promise<AgentOptions | undefined>;
  restore?: () => CatalogEntry[];
  persist?: (entry: CatalogEntry) => void;
  changed?: () => void;
  now?: () => number;
  staleAfterMs?: number;
}

const DAY_MS = 24 * 3600 * 1000;

function sameChoices(a: readonly SessionConfigChoice[], b: readonly SessionConfigChoice[]): boolean {
  return a.length === b.length && a.every((choice, index) => {
    const other = b[index]!;
    return choice.value === other.value && choice.name === other.name && choice.description === other.description;
  });
}

export class ModelCatalog {
  private readonly entries = new Map<AgentKind, CatalogEntry>();
  private readonly reported = new WeakMap<object, readonly SessionConfigChoice[]>();
  private refreshing: Promise<void> | undefined;
  private readonly now: () => number;
  private readonly staleAfterMs: number;

  constructor(private readonly init: ModelCatalogInit) {
    this.now = init.now ?? Date.now;
    this.staleAfterMs = init.staleAfterMs ?? DAY_MS;
    for (const entry of init.restore?.() ?? []) this.entries.set(entry.agent, entry);
  }

  models(agent: AgentKind): readonly SessionConfigChoice[] {
    return this.entries.get(agent)?.models ?? [];
  }

  defaultModel(agent: AgentKind): string | undefined {
    return this.entries.get(agent)?.defaultModel;
  }

  known(): AgentKind[] {
    return this.init.agents.all().map((definition) => definition.kind).filter((agent) => this.models(agent).length > 0);
  }

  agentOf(model: string, prefer?: AgentKind): AgentKind | undefined {
    const owners = this.known().filter((agent) => this.models(agent).some((choice) => choice.value === model));
    return prefer !== undefined && owners.includes(prefer) ? prefer : owners[0];
  }

  observe(agent: AgentKind, configOptions: readonly SessionConfigOption[], reporter: object): void {
    const option = configByCategory(configOptions, "model");
    if (option === undefined || option.options.length === 0) return;
    const last = this.reported.get(reporter);
    if (last !== undefined && sameChoices(last, option.options)) return;
    this.reported.set(reporter, option.options);
    this.accept(agent, option.options, this.entries.get(agent)?.defaultModel);
  }

  private accept(agent: AgentKind, models: readonly SessionConfigChoice[], defaultModel: string | undefined): void {
    const current = this.entries.get(agent);
    const unchanged = current !== undefined && sameChoices(current.models, models) && current.defaultModel === defaultModel;
    const entry: CatalogEntry = {
      agent, models: unchanged ? current.models : [...models], updatedAt: this.now(),
      ...(defaultModel !== undefined ? { defaultModel } : {}),
    };
    this.entries.set(agent, entry);
    if (unchanged && current.updatedAt + this.staleAfterMs / 2 > entry.updatedAt) {
      this.entries.set(agent, current);
      return;
    }
    this.init.persist?.(entry);
    if (!unchanged) this.init.changed?.();
  }

  refresh(): Promise<void> {
    this.refreshing ??= this.refreshOnce().finally(() => {
      this.refreshing = undefined;
    });
    return this.refreshing;
  }

  private async refreshOnce(): Promise<void> {
    await Promise.all(this.init.agents.all().map(async (definition) => {
      const agent = definition.kind;
      const current = this.entries.get(agent);
      if (current !== undefined && current.models.length > 0 && this.now() - current.updatedAt < this.staleAfterMs) return;
      try {
        const options = await this.init.probe(agent);
        if (options === undefined) return;
        const option = configByCategory(options.configOptions, "model");
        if (option === undefined || option.options.length === 0) return;
        this.accept(agent, option.options, option.currentValue);
      } catch {
      }
    }));
  }
}
