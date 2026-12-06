import { createToolServer, tool, advertisedShape, toolText, type AppToolServer } from "../../../drivers/index.ts";
import type { CliCall } from "../../../shared/protocol/daemon.ts";
import type { KnowledgeIndexStatus } from "../../../shared/protocol/knowledge.ts";
import { knowledgeInstructions } from "../../../tools/src/app/knowledge-text.ts";
import { inProcessTransport } from "../../../tools/src/app/client.ts";
import { callTool, toolDefinitions } from "../../../tools/src/app/mcp.ts";
import { KNOWLEDGE_MCP_NAME, KNOWLEDGE_TOOL_NAMES, knowledgeNamespace } from "../../../tools/src/commands/knowledge.ts";

export const KNOWLEDGE_MCP_SERVER = KNOWLEDGE_MCP_NAME;
export const KNOWLEDGE_SEARCH_TOOL = `mcp__${KNOWLEDGE_MCP_SERVER}__${KNOWLEDGE_TOOL_NAMES.search}`;
export const KNOWLEDGE_GET_TOOL = `mcp__${KNOWLEDGE_MCP_SERVER}__${KNOWLEDGE_TOOL_NAMES.get}`;
export const KNOWLEDGE_LINKS_TOOL = `mcp__${KNOWLEDGE_MCP_SERVER}__${KNOWLEDGE_TOOL_NAMES.links}`;

export interface KnowledgeToolBackend {
  status(): KnowledgeIndexStatus;
  callCli(operation: string, args: unknown, call: CliCall): Promise<unknown>;
}

export function knowledgeMcpServer(backend: KnowledgeToolBackend, cwd?: string): AppToolServer {
  let status: KnowledgeIndexStatus | undefined;
  try {
    status = backend.status();
  } catch {
    status = undefined;
  }
  const scope = { transport: inProcessTransport((operation, args, call) => backend.callCli(operation, args, call)), ...(cwd !== undefined ? { cwd } : {}) };
  return createToolServer({
    name: KNOWLEDGE_MCP_SERVER,
    version: "1.0.0",
    instructions: knowledgeInstructions(status),
    tools: toolDefinitions(knowledgeNamespace).map((definition) =>
      tool(definition.name, definition.description, advertisedShape(JSON.stringify(definition.inputSchema)) ?? {}, async (args) => {
        const reply = await callTool(knowledgeNamespace, definition.name, args as Record<string, unknown>, scope);
        return toolText(reply.text, reply.isError);
      }, { alwaysLoad: true })),
  });
}
