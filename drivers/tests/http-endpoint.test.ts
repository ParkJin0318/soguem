import { describe, expect, test } from "bun:test";
import { z } from "zod";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";
import { createToolServer, tool, toolText } from "../tools/tool-server.ts";
import { callHttpTool, mcpRequest } from "./mcp-call.ts";

const BASE = "http://soguem-test.invalid";

function make(announced?: (name: string) => Promise<boolean>) {
  const endpoints = new McpHttpEndpoints(() => BASE);
  const server = createToolServer({
    name: "turn", version: "3", instructions: "쓰는 법",
    tools: [
      tool("echo", "글을 돌려준다", { text: z.string() }, async ({ text }) => toolText(text)),
      tool("boom", "던진다", {}, async () => { throw new Error("터졌습니다"); }),
      tool("slow", "오래 걸린다", { text: z.string() }, async ({ text }) => {
        await Bun.sleep(15);
        return toolText(`천천히 ${text}`);
      }, { longRunning: true }),
    ],
  });
  const [registered] = endpoints.register("session-1", [server], announced);
  return { endpoints, registered: registered! };
}

const rpc = (id: number, method: string, params: unknown = {}) => ({ jsonrpc: "2.0", id, method, params });

describe("McpHttpEndpoints", () => {
  test("오래 걸릴 수 있다고 밝힌 도구의 호출은 SSE 흐름으로 답한다 — 응답이 곧바로 열리고 답은 사건 하나로 간다", async () => {
    const { endpoints, registered } = make();
    const headers = { "content-type": "application/json", ...Object.fromEntries(registered.headers.map((header) => [header.name, header.value])) };
    const post = (body: unknown): Promise<Response> => endpoints.handle(new Request(registered.url, { method: "POST", headers, body: JSON.stringify(body) }));
    const response = await post(rpc(7, "tools/call", { name: "slow", arguments: { text: "답" } }));
    expect(response.headers.get("content-type")).toBe("text/event-stream");
    const text = await response.text();
    expect(text.startsWith(": open\n\n")).toBe(true);
    expect(text.endsWith(`event: message\ndata: ${JSON.stringify({ jsonrpc: "2.0", id: 7, result: { content: [{ type: "text", text: "천천히 답" }], isError: false } })}\n\n`)).toBe(true);
    expect(await callHttpTool(registered, "slow", {}, endpoints)).toMatchObject({ isError: true });
    expect((await post(rpc(8, "tools/call", { name: "echo", arguments: { text: "안녕" } }))).headers.get("content-type")).toContain("application/json");
    expect((await post([rpc(9, "tools/call", { name: "slow", arguments: { text: "묶음" } })])).headers.get("content-type")).toContain("application/json");
  });

  test("주소를 모르거나 서버가 없으면 싣지 않는다", () => {
    expect(new McpHttpEndpoints(() => undefined).register("k", [createToolServer({ name: "turn", tools: [] })])).toEqual([]);
    expect(new McpHttpEndpoints(() => BASE).register("k", [])).toEqual([]);
  });

  test("세션마다 그 세션의 길과 토큰 머리를 낸다", () => {
    const { registered } = make();
    expect(registered.name).toBe("turn");
    expect(registered.url).toBe(`${BASE}/mcp/session-1/turn`);
    expect(registered.headers).toEqual([{ name: "Authorization", value: expect.stringMatching(/^Bearer [0-9a-f]{64}$/) }]);
  });

  test("initialize·ping·tools/list·tools/call — 알림은 답하지 않는다", async () => {
    const { endpoints, registered } = make();
    expect(endpoints.reached("session-1", "turn")).toBe(false);
    const init = await mcpRequest(registered, rpc(1, "initialize", { protocolVersion: "2025-03-26" }), { endpoints });
    expect(endpoints.reached("session-1", "turn")).toBe(true);
    expect(endpoints.reached("session-1", "linear")).toBe(false);
    expect(endpoints.reached("없는 세션", "turn")).toBe(false);
    expect(init).toEqual({
      status: 200,
      body: { jsonrpc: "2.0", id: 1, result: { protocolVersion: "2025-03-26", capabilities: { tools: { listChanged: false } }, serverInfo: { name: "turn", version: "3" }, instructions: "쓰는 법" } },
    });
    expect((await mcpRequest(registered, rpc(2, "ping"), { endpoints })).body).toEqual({ jsonrpc: "2.0", id: 2, result: {} });
    expect(await mcpRequest(registered, { jsonrpc: "2.0", method: "notifications/initialized" }, { endpoints })).toEqual({ status: 202, body: undefined });
    const listed = await mcpRequest(registered, rpc(3, "tools/list"), { endpoints });
    expect(((listed.body as { result: { tools: { name: string }[] } }).result.tools).map((each) => each.name)).toEqual(["echo", "boom", "slow"]);
    expect(await callHttpTool(registered, "echo", { text: "안녕" }, endpoints)).toEqual({ text: "안녕", isError: false });
    const batch = await mcpRequest(registered, [rpc(4, "ping"), rpc(5, "ping")], { endpoints });
    expect(batch.body).toEqual([{ jsonrpc: "2.0", id: 4, result: {} }, { jsonrpc: "2.0", id: 5, result: {} }]);
  });

  test("도구의 실패는 오류 결과로, 없는 도구·모르는 메서드는 JSON-RPC 오류로 답한다", async () => {
    const { endpoints, registered } = make();
    expect(await callHttpTool(registered, "boom", {}, endpoints)).toEqual({ text: "터졌습니다", isError: true });
    expect(await callHttpTool(registered, "echo", { text: 3 }, endpoints)).toMatchObject({ isError: true });
    expect((await mcpRequest(registered, rpc(6, "tools/call", { name: "nope" }), { endpoints })).body)
      .toEqual({ jsonrpc: "2.0", id: 6, error: { code: -32602, message: "없는 도구입니다: nope" } });
    expect((await mcpRequest(registered, rpc(7, "resources/list"), { endpoints })).body)
      .toEqual({ jsonrpc: "2.0", id: 7, error: { code: -32601, message: "지원하지 않는 메서드입니다: resources/list" } });
  });

  test("다른 토큰은 401, 없는 세션·서버는 404, JSON 이 아니면 파싱 오류", async () => {
    const { endpoints, registered } = make();
    expect((await mcpRequest(registered, rpc(1, "ping"), { endpoints, token: "wrong" })).status).toBe(401);
    expect((await mcpRequest({ ...registered, url: `${BASE}/mcp/session-2/turn` }, rpc(1, "ping"), { endpoints })).status).toBe(404);
    expect((await mcpRequest({ ...registered, url: `${BASE}/mcp/session-1/other` }, rpc(1, "ping"), { endpoints })).status).toBe(404);
    const headers = Object.fromEntries(registered.headers.map((header) => [header.name, header.value]));
    const broken = await endpoints.handle(new Request(registered.url, { method: "POST", headers, body: "{" }));
    expect(await broken.json()).toEqual({ jsonrpc: "2.0", id: null, error: { code: -32700, message: "JSON 이 아닙니다." } });
    expect((await endpoints.handle(new Request(registered.url, { method: "GET", headers }))).status).toBe(405);
    expect((await endpoints.handle(new Request(registered.url, { method: "DELETE", headers }))).status).toBe(200);
    endpoints.unregister("session-1");
    expect((await mcpRequest(registered, rpc(1, "ping"), { endpoints })).status).toBe(404);
  });

  test("흐름에 나오지 않은 호출은 도구를 돌리지 않고 오류 결과로 답한다 — 흐름 검사는 나중에 이을 수 있다", async () => {
    const seen: string[] = [];
    const { endpoints, registered } = make(async (name) => {
      seen.push(name);
      return false;
    });
    expect(await callHttpTool(registered, "echo", { text: "x" }, endpoints))
      .toEqual({ text: "이 도구는 세션의 도구 호출로만 부를 수 있습니다.", isError: true });
    expect(seen).toEqual(["mcp__turn__echo"]);
    endpoints.bindAnnounced("session-1", async () => true);
    expect(await callHttpTool(registered, "echo", { text: "x" }, endpoints)).toEqual({ text: "x", isError: false });
  });
});
