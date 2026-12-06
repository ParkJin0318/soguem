import type { Agents, ModelCatalog } from "../../../drivers/index.ts";
import { configByCategory, type SessionConfigChoice, type AgentKind } from "../../../shared/session/agent-protocol.ts";
import { modelKey, type SessionExtraOption, type SessionModelGroup, type SessionModelItem, type SessionModelMenu } from "../../../shared/session/agent-models.ts";
import type { LiveSessionStatus } from "../../../shared/session/conversation-model.ts";

export interface ModelMenuInput {
  agents: Agents;
  catalog: ModelCatalog;
  agent: AgentKind;
  status: LiveSessionStatus;
}

function items(agent: AgentKind, choices: readonly SessionConfigChoice[], current: string | undefined): SessionModelItem[] {
  return choices.map((choice) => ({
    key: modelKey({ agent, model: choice.value }), label: choice.name, current: choice.value === current,
    ...(choice.description !== undefined ? { detail: choice.description } : {}),
  }));
}

export function sessionModelMenu(input: ModelMenuInput): SessionModelMenu {
  const { agents, catalog, agent, status } = input;
  const own = configByCategory(status.configOptions, "model")?.options ?? [];
  const groups: SessionModelGroup[] = [];
  const ownChoices = own.length > 0 ? own : catalog.models(agent);
  if (ownChoices.length > 0) groups.push({ agent, label: agents.get(agent).label, items: items(agent, ownChoices, status.model) });
  for (const definition of agents.all()) {
    if (definition.kind === agent) continue;
    const choices = catalog.models(definition.kind);
    if (choices.length === 0) continue;
    groups.push({ agent: definition.kind, label: definition.label, items: items(definition.kind, choices, undefined) });
  }
  return { groups };
}

const PLACED_CATEGORIES: ReadonlySet<string> = new Set(["model", "thought_level", "mode"]);

export function sessionExtraOptions(status: LiveSessionStatus): SessionExtraOption[] {
  return status.configOptions.flatMap((option): SessionExtraOption[] => {
    const category = option.category;
    if (category === undefined || PLACED_CATEGORIES.has(category) || option.options.length < 2) return [];
    return [{
      id: option.id, label: option.name, current: option.currentValue,
      choices: option.options.map((choice) => ({
        value: choice.value, label: choice.name, ...(choice.description !== undefined ? { detail: choice.description } : {}),
      })),
    }];
  });
}
