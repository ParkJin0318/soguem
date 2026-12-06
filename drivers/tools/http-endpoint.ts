import { jget, jobj, jstr, type JSONValue } from "../../shared/session/json-value.ts";
import type { AgentMcpServer } from "../agents/agent.ts";
import { toolListing, type AppToolServer } from "./tool-server.ts";

export const MCP_PATH = "/mcp/";

const LATEST_PROTOCOL = "2025-06-18";
const SSE_BEAT_MS = 5_000;

interface Registration {
  token: string;
  servers: Map<string, AppToolServer>;
  reached: Set<string>;
  announced?: (toolName: string) => Promise<boolean>;
}

export class McpHttpEndpoints {
  static readonly shared = new McpHttpEndpoints(() => undefined);

  private readonly sessions = new Map<string, Registration>();

  constructor(private base: () => string | undefined) {}

  configure(base: () => string | undefined): void {
    this.base = base;
  }

  register(key: string, servers: readonly AppToolServer[], announced?: (toolName: string) => Promise<boolean>): AgentMcpServer[] {
    const base = this.base();
    if (base === undefined || servers.length === 0) return [];
    const token = crypto.randomUUID().replaceAll("-", "") + crypto.randomUUID().replaceAll("-", "");
    this.sessions.set(key, {
      token, servers: new Map(servers.map((server) => [server.name, server])), reached: new Set(), ...(announced !== undefined ? { announced } : {}),
    });
    return servers.map((server) => ({
      name: server.name,
      url: `${base}${MCP_PATH}${encodeURIComponent(key)}/${encodeURIComponent(server.name)}`,
      headers: [{ name: "Authorization", value: `Bearer ${token}` }],
    }));
  }

  bindAnnounced(key: string, announced: (toolName: string) => Promise<boolean>): void {
    const registration = this.sessions.get(key);
    if (registration !== undefined) registration.announced = announced;
  }

  unregister(key: string): void {
    this.sessions.delete(key);
  }

  reached(key: string, serverName: string): boolean {
    return this.sessions.get(key)?.reached.has(serverName) === true;
  }

  async handle(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const [key, serverName] = url.pathname.slice(MCP_PATH.length).split("/").map((part) => decodeURIComponent(part));
    const registration = key === undefined ? undefined : this.sessions.get(key);
    const server = serverName === undefined ? undefined : registration?.servers.get(serverName);
    if (registration === undefined || server === undefined) return new Response("no such server", { status: 404 });
    if (request.headers.get("authorization") !== `Bearer ${registration.token}`) return new Response("unauthorized", { status: 401 });
    if (request.method === "DELETE") return new Response(null, { status: 200 });
    if (request.method !== "POST") return new Response("method not allowed", { status: 405, headers: { Allow: "POST, DELETE" } });
    let body: unknown;
    try {
      body = await request.json();
    } catch {
      return json({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "JSON 이 아닙니다." } });
    }
    const messages = Array.isArray(body) ? body as JSONValue[] : [body as JSONValue];
    if (!Array.isArray(body) && this.isLongCall(server, messages[0]!)) return this.stream(server, registration, messages[0]!);
    const replies: JSONValue[] = [];
    for (const message of messages) {
      const reply = await this.answer(server, registration, message);
      if (reply !== undefined) replies.push(reply);
    }
    if (replies.length === 0) return new Response(null, { status: 202 });
    return json(Array.isArray(body) ? replies : replies[0]!);
  }

  private isLongCall(server: AppToolServer, message: JSONValue): boolean {
    if (jstr(jget(message, "method")) !== "tools/call" || jget(message, "id") === undefined) return false;
    const name = jstr(jget(message, "params", "name"));
    return server.tools.find((candidate) => candidate.name === name)?.longRunning === true;
  }

  private stream(server: AppToolServer, registration: Registration, message: JSONValue): Response {
    const encoder = new TextEncoder();
    let beat: ReturnType<typeof setInterval> | undefined;
    const body = new ReadableStream<Uint8Array>({
      start: (controller) => {
        const write = (text: string): void => {
          try {
            controller.enqueue(encoder.encode(text));
          } catch {
          }
        };
        write(": open\n\n");
        beat = setInterval(() => write(": keep-alive\n\n"), SSE_BEAT_MS);
        const id = jget(message, "id") ?? null;
        void this.answer(server, registration, message)
          .catch((error: unknown): JSONValue => ({ jsonrpc: "2.0", id, error: { code: -32603, message: error instanceof Error ? error.message : String(error) } }))
          .then((reply) => {
            clearInterval(beat);
            if (reply !== undefined) write(`event: message\ndata: ${JSON.stringify(reply)}\n\n`);
            try {
              controller.close();
            } catch {
            }
          });
      },
      cancel: () => clearInterval(beat),
    });
    return new Response(body, { headers: { "content-type": "text/event-stream", "cache-control": "no-cache" } });
  }

  private async answer(server: AppToolServer, registration: Registration, message: JSONValue): Promise<JSONValue | undefined> {
    const method = jstr(jget(message, "method"));
    const id = jget(message, "id");
    if (id === undefined || id === null || method === undefined) return undefined;
    const reply = (result: JSONValue): JSONValue => ({ jsonrpc: "2.0", id, result });
    const fail = (code: number, text: string): JSONValue => ({ jsonrpc: "2.0", id, error: { code, message: text } });
    switch (method) {
      case "initialize":
        registration.reached.add(server.name);
        return reply({
          protocolVersion: jstr(jget(message, "params", "protocolVersion")) ?? LATEST_PROTOCOL,
          capabilities: { tools: { listChanged: false } },
          serverInfo: { name: server.name, version: server.version },
          ...(server.instructions !== undefined ? { instructions: server.instructions } : {}),
        });
      case "ping":
        return reply({});
      case "tools/list":
        return reply({ tools: server.tools.map(toolListing) });
      case "tools/call": {
        const name = jstr(jget(message, "params", "name"));
        const tool = server.tools.find((candidate) => candidate.name === name);
        if (tool === undefined) return fail(-32602, `없는 도구입니다: ${name ?? ""}`);
        const canonical = `mcp__${server.name}__${tool.name}`;
        if (registration.announced !== undefined && !(await registration.announced(canonical))) {
          return reply({ content: [{ type: "text", text: "이 도구는 세션의 도구 호출로만 부를 수 있습니다." }], isError: true });
        }
        const args = jobj(jget(message, "params", "arguments")) ?? {};
        try {
          const result = await tool.call(args);
          return reply(result as unknown as JSONValue);
        } catch (error) {
          return reply({ content: [{ type: "text", text: error instanceof Error ? error.message : String(error) }], isError: true });
        }
      }
      default:
        return fail(-32601, `지원하지 않는 메서드입니다: ${method}`);
    }
  }
}

function json(value: JSONValue): Response {
  return new Response(JSON.stringify(value), { status: 200, headers: { "Content-Type": "application/json" } });
}
