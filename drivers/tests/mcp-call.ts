import type { AgentMcpServer } from "../agents/agent.ts";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";

export const TEST_MCP_BASE = "http://soguem-test.invalid";

export async function mcpRequest(
  server: AgentMcpServer, body: unknown, options: { token?: string; endpoints?: McpHttpEndpoints } = {},
): Promise<{ status: number; body: unknown }> {
  const headers: Record<string, string> = { "content-type": "application/json" };
  for (const header of server.headers) headers[header.name] = header.value;
  if (options.token !== undefined) headers.Authorization = `Bearer ${options.token}`;
  const response = await (options.endpoints ?? McpHttpEndpoints.shared).handle(new Request(server.url, { method: "POST", headers, body: JSON.stringify(body) }));
  const text = await response.text();
  const payload = response.headers.get("content-type")?.startsWith("text/event-stream") === true
    ? text.split("\n").filter((line) => line.startsWith("data: ")).at(-1)?.slice("data: ".length) ?? ""
    : text;
  let parsed: unknown = payload;
  try {
    parsed = payload === "" ? undefined : JSON.parse(payload);
  } catch {
  }
  return { status: response.status, body: parsed };
}

export async function callHttpTool(
  server: AgentMcpServer | undefined, name: string, args: unknown, endpoints?: McpHttpEndpoints,
): Promise<{ text: string; isError: boolean }> {
  if (server === undefined) throw new Error("세션에 MCP 서버가 실리지 않았습니다");
  const { body } = await mcpRequest(server, { jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } }, endpoints === undefined ? {} : { endpoints });
  const result = (body as { result?: { content?: { type: string; text?: string }[]; isError?: boolean }; error?: { message: string } }).result;
  if (result === undefined) throw new Error(`도구 호출이 오류로 끝났습니다: ${JSON.stringify(body)}`);
  return { text: result.content?.[0]?.text ?? "", isError: result.isError === true };
}
