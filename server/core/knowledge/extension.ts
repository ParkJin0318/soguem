import type { CliCall } from "../../../shared/protocol/daemon.ts";
import type { KnowledgeIndexStatus } from "../../../shared/protocol/knowledge.ts";
import type { SessionContribution, SessionExtension, SessionExtensionContext } from "../session/extensions.ts";
import { KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL, KNOWLEDGE_MCP_SERVER, KNOWLEDGE_SEARCH_TOOL, knowledgeMcpServer } from "./tools.ts";
import { knowledgeGate, type KnowledgeGateContext } from "./gate.ts";

export const KNOWLEDGE_EXTENSION = "knowledge";

export interface KnowledgeExtensionHost {
  hasSources(): boolean;
  status(): KnowledgeIndexStatus;
  callCli(operation: string, args: unknown, call: CliCall): Promise<unknown>;
  gateContext(): KnowledgeGateContext;
  readonly packDirectory: string | undefined;
}

export class KnowledgeExtension implements SessionExtension {
  readonly name = KNOWLEDGE_EXTENSION;

  constructor(private readonly module: KnowledgeExtensionHost) {}

  contribute(context: SessionExtensionContext): SessionContribution {
    if (!this.module.hasSources()) return {};
    return {
      mcpServers: { [KNOWLEDGE_MCP_SERVER]: knowledgeMcpServer(this.module, context.cwd) },
      autoAllow: [KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL],
      gates: [knowledgeGate(() => this.module.gateContext())],
      ...(this.module.packDirectory !== undefined ? { pluginDirs: [this.module.packDirectory] } : {}),
    };
  }
}
