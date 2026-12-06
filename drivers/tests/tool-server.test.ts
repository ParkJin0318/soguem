import { describe, expect, test } from "bun:test";
import { z } from "zod";
import { createToolServer, tool, toolListing, toolText } from "../tools/tool-server.ts";

describe("tool", () => {
  const calls: unknown[] = [];
  const echo = tool("echo", "글을 돌려준다", { text: z.string(), count: z.number().int().min(1).optional() }, async (args) => {
    calls.push(args);
    return toolText(args.text.repeat(args.count ?? 1));
  }, { alwaysLoad: true });

  test("광고 스키마는 zod 모양의 JSON Schema 다 — $schema 는 싣지 않는다", () => {
    expect(echo.inputSchema).toMatchObject({ type: "object", properties: { text: { type: "string" }, count: { type: "integer", minimum: 1 } }, required: ["text"] });
    expect("$schema" in echo.inputSchema).toBe(false);
    expect(toolListing(echo)).toEqual({ name: "echo", description: "글을 돌려준다", inputSchema: echo.inputSchema, _meta: { "anthropic/alwaysLoad": true } });
  });

  test("맞는 입력은 핸들러가 받는다", async () => {
    expect(await echo.call({ text: "가", count: 2 })).toEqual({ content: [{ type: "text", text: "가가" }], isError: false });
    expect(calls.at(-1)).toEqual({ text: "가", count: 2 });
  });

  test("틀린 입력은 칸마다 고칠 말을 오류 글로 돌려주고 핸들러에 닿지 않는다", async () => {
    const before = calls.length;
    const wrong = await echo.call({ count: 0 });
    expect(wrong.isError).toBe(true);
    const text = wrong.content[0]!.type === "text" ? wrong.content[0]!.text : "";
    expect(text).toStartWith("입력이 스키마와 맞지 않습니다 — ");
    expect(text).toContain("text: ");
    expect(text).toContain("count: ");
    expect((await echo.call(undefined)).isError).toBe(true);
    const notObject = await echo.call("글");
    expect(notObject.content[0]!.type === "text" && notObject.content[0]!.text).toContain("(인자)");
    expect(calls.length).toBe(before);
  });
});

describe("createToolServer", () => {
  test("이름·판·안내·도구를 싣는다 — 판이 없으면 1.0.0", () => {
    const server = createToolServer({ name: "turn", instructions: "쓰는 법", tools: [] });
    expect(server).toEqual({ name: "turn", version: "1.0.0", instructions: "쓰는 법", tools: [] });
    expect(createToolServer({ name: "x", version: "2", tools: [] })).toEqual({ name: "x", version: "2", tools: [] });
  });
});
