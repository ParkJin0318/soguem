import { toolListing, type AppToolServer } from "../tools/tool-server.ts";

interface ListedTool {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
  _meta?: Record<string, unknown>;
}

function required(server: AppToolServer | undefined): AppToolServer {
  if (server === undefined) throw new Error("MCP 서버가 없습니다");
  return server;
}

export function listTools(server: AppToolServer | undefined): ListedTool[] {
  return required(server).tools.map((tool) => toolListing(tool) as unknown as ListedTool);
}

export async function callTool(server: AppToolServer | undefined, name: string, args: unknown): Promise<{ text: string; isError: boolean }> {
  const tool = required(server).tools.find((candidate) => candidate.name === name);
  if (tool === undefined) throw new Error(`도구가 없습니다: ${name}`);
  const result = await tool.call(args);
  const first = result.content[0];
  return { text: first?.type === "text" ? first.text : "", isError: result.isError === true };
}
