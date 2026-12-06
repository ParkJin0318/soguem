import { describe, expect, test } from "bun:test";
import { KNOWLEDGE_MCP_NAME, knowledgeNamespace, knowledgeStdioServer } from "../src/commands/knowledge.ts";
import { answerMcp, callTool, toolDefinitions } from "../src/app/mcp.ts";
import { inProcessTransport } from "../src/app/client.ts";
import { APP_OPERATIONS, type AppKnowledgeSearch } from "../src/app/protocol.ts";
import { KNOWLEDGE_SOURCES } from "../../shared/protocol/knowledge.ts";
import { FRAME_HEADINGS_DESCRIPTION, FRAME_TYPES_DESCRIPTION, GET_DESCRIPTION, LINKS_DESCRIPTION, QUERY_DESCRIPTION, SEARCH_DESCRIPTION, WITHIN_DESCRIPTION, searchText } from "../src/app/knowledge-text.ts";
import { WtError } from "../src/core/errors.ts";

const SEARCH_RESULT: AppKnowledgeSearch = {
  mode: "hybrid", reranked: true,
  hits: [{
    rank: 1, id: "meeting:m1", source: "meeting", sourceLabel: "미팅", title: "주간 회의", heading: "주간 회의 > 결정",
    snippet: "로그인 기기는 셋까지", text: "로그인 기기는 셋까지로 정했다", location: "soguem meeting show m1",
  }],
};

function transport(calls: { operation: string; args: unknown }[] = []) {
  return inProcessTransport(async (operation, args) => {
    calls.push({ operation, args });
    switch (operation) {
      case APP_OPERATIONS.knowledgeStatus:
        return { sources: [{ name: "wiki", label: "위키", documents: 3 }], chunks: 3, denseChunks: 3, embeddedChunks: 3, embedding: true, rerank: true, indexing: { running: false } };
      case APP_OPERATIONS.knowledgeLinks:
        return { id: "wiki:a.html", title: "A", outgoing: [{ id: "wiki:b.html", title: "B", rel: "contradicts" }], incoming: [], near: [] };
      case APP_OPERATIONS.knowledgeSearch:
        return SEARCH_RESULT;
      case APP_OPERATIONS.knowledgeGet:
        throw new WtError(`색인에 없는 문서입니다: ${(args as { id: string }).id}`, { hint: "search 결과의 id 를 그대로 넘긴다." });
      default:
        throw new Error(`모르는 연산 ${operation}`);
    }
  });
}

describe("도구 정의", () => {
  test("커맨드 선언에서 지은 스키마가 손으로 짜던 것과 같다 — 세션이 받는 도구 계약이 그대로다", () => {
    expect(toolDefinitions(knowledgeNamespace)).toEqual([
      {
        name: "search", description: SEARCH_DESCRIPTION,
        inputSchema: {
          type: "object", required: ["query"],
          properties: {
            query: { type: "string", description: QUERY_DESCRIPTION },
            sources: { type: "array", items: { type: "string", enum: [...KNOWLEDGE_SOURCES] }, description: "찾을 소스 — 없으면 wiki·meeting. 지난 세션은 session 을 줄 때만 찾는다" },
            within: { type: "string", description: WITHIN_DESCRIPTION },
            k: { type: "integer", minimum: 1, maximum: 30, description: "결과 수(기본 10)" },
          },
        },
      },
      {
        name: "get", description: GET_DESCRIPTION,
        inputSchema: {
          type: "object", required: ["id"],
          properties: { id: { type: "string", description: "search 결과의 id(`<소스>:<열쇠>`)" }, offset: { type: "integer", minimum: 0, description: "앞 답의 next" } },
        },
      },
      {
        name: "links", description: LINKS_DESCRIPTION,
        inputSchema: {
          type: "object",
          properties: {
            id: { type: "string", description: "search 결과의 id·vault 상대 경로(`wiki/concepts/x.html`)·slug" },
            file: { type: "string", description: "색인 밖의 위키 파일 절대 경로 — worktree 에서 방금 쓴 쪽" },
            k: { type: "integer", minimum: 1, maximum: 30, description: "가까운 쪽 수(기본 5)" },
            frameHeadings: { type: "array", items: { type: "string" }, description: FRAME_HEADINGS_DESCRIPTION },
            frameHeadTypes: { type: "array", items: { type: "string" }, description: FRAME_TYPES_DESCRIPTION },
          },
        },
      },
    ]);
  });
});

describe("도구 호출 — 같은 커맨드가 돈다", () => {
  test("search 는 서버의 연산으로 가고 CLI 의 compact 글을 그대로 돌려준다. `-` 로 시작하는 질의도 질의다", async () => {
    const calls: { operation: string; args: unknown }[] = [];
    const reply = await callTool(knowledgeNamespace, "search", { query: "-로그인 기기", sources: ["meeting"], k: 3 }, { transport: transport(calls) });
    expect(calls).toEqual([{ operation: APP_OPERATIONS.knowledgeSearch, args: { query: "-로그인 기기", sources: ["meeting"], k: 3 } }]);
    expect(reply).toEqual({ text: searchText("-로그인 기기", SEARCH_RESULT), isError: false });
  });

  test("선언이 받지 않는 값은 커맨드가 돌기 전에 끊고 까닭을 오류 글로 돌려준다 — 서버에 닿지 않는다", async () => {
    const calls: { operation: string; args: unknown }[] = [];
    const reply = await callTool(knowledgeNamespace, "search", { query: "x", sources: ["nope"] }, { transport: transport(calls) });
    expect(reply.isError).toBe(true);
    expect(reply.text).toContain("알 수 없는 --source: nope");
    expect(calls).toEqual([]);
  });

  test("서버의 실패는 오류와 안내를 함께 싣는다", async () => {
    const reply = await callTool(knowledgeNamespace, "get", { id: "wiki:없음.html", offset: 20000 }, { transport: transport() });
    expect(reply).toEqual({ text: "error: 색인에 없는 문서입니다: wiki:없음.html\nhint:  search 결과의 id 를 그대로 넘긴다.", isError: true });
  });

  test("배열 인자는 원소마다 플래그가 되고 선언에 없는 인자는 버린다", async () => {
    const calls: { operation: string; args: unknown }[] = [];
    await callTool(knowledgeNamespace, "links", { file: "/vault/wiki/a.html", frameHeadings: ["한계", "이어진 쪽"], extra: 1 }, { transport: transport(calls) });
    expect(calls).toEqual([{ operation: APP_OPERATIONS.knowledgeLinks, args: { file: "/vault/wiki/a.html", frameHeadings: ["한계", "이어진 쪽"] } }]);
  });

  test("도구가 아닌 커맨드는 부를 수 없다", async () => {
    expect(await callTool(knowledgeNamespace, "sync", {}, { transport: transport() })).toEqual({ text: "모르는 도구입니다: sync", isError: true });
  });
});

describe("터미널 MCP", () => {
  test("터미널 세션은 search·get·links 를 앱 세션과 같은 이름으로 받는다 — 서버가 띄운 세션에는 도구가 없다", async () => {
    const server = knowledgeStdioServer({ appSession: false, transport: transport() });
    const tools = await answerMcp(server, { jsonrpc: "2.0", id: 1, method: "tools/list" });
    const listed = (tools!.result as { tools: { name: string; _meta?: unknown }[] }).tools;
    expect(listed.map((tool) => tool.name)).toEqual(["search", "get", "links"]);
    expect(listed.every((tool) => (tool._meta as Record<string, unknown>)["anthropic/alwaysLoad"] === true)).toBe(true);
    const inApp = await answerMcp(knowledgeStdioServer({ appSession: true, transport: transport() }), { jsonrpc: "2.0", id: 2, method: "tools/list" });
    expect((inApp!.result as { tools: unknown[] }).tools).toEqual([]);
    const init = await answerMcp(server, { jsonrpc: "2.0", id: 3, method: "initialize", params: { protocolVersion: "2025-06-18" } });
    expect(init!.result).toMatchObject({ protocolVersion: "2025-06-18", serverInfo: { name: KNOWLEDGE_MCP_NAME } });
    expect((init!.result as { instructions: string }).instructions).toContain("위키 3건");
    expect(await answerMcp(server, { jsonrpc: "2.0", method: "notifications/initialized" })).toBeUndefined();
  });

  test("links 는 서버의 연산으로 가고 rel 을 글에 싣는다", async () => {
    const calls: { operation: string; args: unknown }[] = [];
    const server = knowledgeStdioServer({ appSession: false, transport: transport(calls) });
    const reply = await answerMcp(server, { jsonrpc: "2.0", id: 4, method: "tools/call", params: { name: "links", arguments: { id: "a" } } });
    expect(calls.at(-1)).toEqual({ operation: APP_OPERATIONS.knowledgeLinks, args: { id: "a" } });
    const result = reply!.result as { content: { text: string }[]; isError: boolean };
    expect(result.isError).toBe(false);
    expect(result.content[0]!.text).toContain("rel=contradicts");
  });
});
