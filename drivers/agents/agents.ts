import { AGENT_KINDS, type AgentKind } from "../../shared/session/agent-protocol.ts";
import type { AgentDefinition } from "./agent.ts";
import { agyAgent, type AgyAgentOptions } from "../agy/agent.ts";
import { claudeAgent, type ClaudeAgentOptions } from "../claude/agent.ts";
import { localAgent, type LocalAgentOptions } from "../local/agent.ts";
import { t } from "../../shared/i18n.ts";

export interface AgentsOptions {
  claude?: ClaudeAgentOptions;
  agy: AgyAgentOptions;
  local?: LocalAgentOptions;
}

export class Agents {
  private readonly definitions: ReadonlyMap<AgentKind, AgentDefinition>;

  constructor(definitions: readonly AgentDefinition[]) {
    this.definitions = new Map(definitions.map((definition) => [definition.kind, definition]));
  }

  get(kind: AgentKind): AgentDefinition {
    const definition = this.definitions.get(kind);
    if (definition === undefined) throw new Error(t("No agent definition for {kind}.", { kind }));
    return definition;
  }

  all(): AgentDefinition[] {
    return AGENT_KINDS.flatMap((kind) => {
      const definition = this.definitions.get(kind);
      return definition === undefined ? [] : [definition];
    });
  }
}

export function createAgents(options: AgentsOptions): Agents {
  return new Agents([claudeAgent(options.claude), agyAgent(options.agy), ...(options.local !== undefined ? [localAgent(options.local)] : [])]);
}
