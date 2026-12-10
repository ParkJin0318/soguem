import type { ToolImage } from "../../shared/session/agent-protocol.ts";
import { jarr, jget, jobj, jstr, parseJSON, type JSONObject, type JSONValue } from "../../shared/session/json-value.ts";
import type { AgentMcpServer } from "../agents/agent.ts";

export interface McpTool {
  server: string;
  name: string;
  fullName: string;
  description: string;
  inputSchema: JSONObject;
  alwaysLoad: boolean;
}

export interface McpCallResult {
  text: string;
  images: ToolImage[];
  failed: boolean;
}

const PROTOCOL = "2025-06-18";
const ALWAYS_LOAD_META = "anthropic/alwaysLoad";
const LIST_TIMEOUT_MS = 10_000;
const CALL_TIMEOUT_MS = 10 * 60_000;

export function mcpFullName(server: string, tool: string): string {
  return `mcp__${server}__${tool}`;
}

function payloadOf(contentType: string | null, text: string): JSONValue | undefined {
  if (contentType?.startsWith("text/event-stream") === true) {
    const data = text.split("\n").filter((line) => line.startsWith("data:")).map((line) => line.slice(5).trim()).filter((line) => line !== "");
    for (const line of data.reverse()) {
      const parsed = parseJSON(line);
      if (jget(parsed, "result") !== undefined || jget(parsed, "error") !== undefined) return parsed;
    }
    return undefined;
  }
  return text === "" ? undefined : parseJSON(text);
}

class McpServerClient {
  private session: string | undefined;
  private counter = 0;
  private ready: Promise<void> | undefined;

  constructor(readonly server: AgentMcpServer, private readonly fetcher: typeof fetch) {}

  private async post(body: JSONObject, signal: AbortSignal): Promise<JSONValue | undefined> {
    const headers: Record<string, string> = { "content-type": "application/json", accept: "application/json, text/event-stream" };
    for (const header of this.server.headers) headers[header.name] = header.value;
    if (this.session !== undefined) headers["mcp-session-id"] = this.session;
    const response = await this.fetcher(this.server.url, { method: "POST", headers, body: JSON.stringify(body), signal });
    const session = response.headers.get("mcp-session-id");
    if (session !== null && session !== "") this.session = session;
    const text = await response.text();
    if (!response.ok && response.status !== 202) throw new Error(`MCP ${this.server.name}: HTTP ${response.status} ${text.slice(0, 200)}`);
    return payloadOf(response.headers.get("content-type"), text);
  }

  private async request(method: string, params: JSONObject, signal: AbortSignal): Promise<JSONValue | undefined> {
    this.counter += 1;
    const reply = await this.post({ jsonrpc: "2.0", id: this.counter, method, params }, signal);
    const error = jget(reply, "error");
    if (error !== undefined && error !== null) throw new Error(jstr(jget(error, "message")) ?? JSON.stringify(error));
    return jget(reply, "result");
  }

  private initialize(signal: AbortSignal): Promise<void> {
    this.ready ??= (async () => {
      await this.request("initialize", { protocolVersion: PROTOCOL, capabilities: {}, clientInfo: { name: "soguem-local", version: "1.0.0" } }, signal);
      await this.post({ jsonrpc: "2.0", method: "notifications/initialized" }, signal).catch(() => undefined);
    })();
    this.ready.catch(() => {
      this.ready = undefined;
    });
    return this.ready;
  }

  async tools(): Promise<McpTool[]> {
    const signal = AbortSignal.timeout(LIST_TIMEOUT_MS);
    await this.initialize(signal);
    const result = await this.request("tools/list", {}, signal);
    return (jarr(jget(result, "tools")) ?? []).flatMap((entry): McpTool[] => {
      const name = jstr(jget(entry, "name"));
      if (name === undefined || name === "") return [];
      const schema = jobj(jget(entry, "inputSchema")) ?? { type: "object", properties: {} };
      return [{
        server: this.server.name, name, fullName: mcpFullName(this.server.name, name), description: jstr(jget(entry, "description")) ?? "", inputSchema: schema,
        alwaysLoad: jget(entry, "_meta", ALWAYS_LOAD_META) === true,
      }];
    });
  }

  async call(name: string, args: JSONObject, signal: AbortSignal): Promise<McpCallResult> {
    const limited = AbortSignal.any([signal, AbortSignal.timeout(CALL_TIMEOUT_MS)]);
    await this.initialize(limited);
    const result = await this.request("tools/call", { name, arguments: args }, limited);
    const texts: string[] = [];
    const images: ToolImage[] = [];
    for (const part of jarr(jget(result, "content")) ?? []) {
      const type = jstr(jget(part, "type"));
      if (type === "text") texts.push(jstr(jget(part, "text")) ?? "");
      else if (type === "image") {
        const data = jstr(jget(part, "data"));
        const mediaType = jstr(jget(part, "mimeType"));
        if (data !== undefined && mediaType !== undefined) images.push({ mediaType, data });
        texts.push("[이미지]");
      } else if (type === "resource") texts.push(jstr(jget(part, "resource", "text")) ?? "[리소스]");
    }
    const structured = jget(result, "structuredContent");
    if (texts.length === 0 && structured !== undefined) texts.push(JSON.stringify(structured));
    return { text: texts.join("\n"), images, failed: jget(result, "isError") === true };
  }
}

export class McpTools {
  private readonly clients: Map<string, McpServerClient>;
  private listed: McpTool[] = [];
  private loading: Promise<McpTool[]> | undefined;

  constructor(servers: readonly AgentMcpServer[], fetcher: typeof fetch = fetch) {
    this.clients = new Map(servers.map((server) => [server.name, new McpServerClient(server, fetcher)]));
  }

  get tools(): readonly McpTool[] {
    return this.listed;
  }

  load(): Promise<McpTool[]> {
    this.loading ??= (async () => {
      const lists = await Promise.all([...this.clients.values()].map((client) => client.tools().catch((): McpTool[] => [])));
      this.listed = lists.flat();
      return this.listed;
    })();
    return this.loading;
  }

  find(fullName: string): McpTool | undefined {
    return this.listed.find((tool) => tool.fullName === fullName);
  }

  async call(tool: McpTool, args: JSONObject, signal: AbortSignal): Promise<McpCallResult> {
    const client = this.clients.get(tool.server);
    if (client === undefined) return { text: `MCP 서버 ${tool.server} 가 이 세션에 없습니다.`, images: [], failed: true };
    try {
      return await client.call(tool.name, args, signal);
    } catch (error) {
      return { text: error instanceof Error ? error.message : String(error), images: [], failed: true };
    }
  }
}
