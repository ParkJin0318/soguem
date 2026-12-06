import { describe, expect, test } from "bun:test";
import { contextUsageFromResponse, listedCategories } from "../session/context-usage.ts";
import { newConversationModel } from "../session/conversation-model.ts";
import { ConversationReducer } from "../session/conversation-reducer.ts";

describe("컨텍스트 사용량의 갱신", () => {
  test("나눈 것이 실린 갱신은 통째로 받고, 총량만 실린 갱신은 총량만 바꾼다", () => {
    const model = newConversationModel();
    const breakdown = contextUsageFromResponse({
      totalTokens: 1200, maxTokens: 200_000, isAutoCompactEnabled: true, autoCompactThreshold: 180_000,
      categories: [{ name: "System prompt", tokens: 900, kind: "used" }, { name: "Messages", tokens: 300, kind: "used" }, { name: "MCP tools (deferred)", tokens: 0, isDeferred: true }],
    })!;
    ConversationReducer.apply({ kind: "update", update: { kind: "usage", used: 1200, size: 200_000, breakdown } }, model);
    expect(listedCategories(model.status.contextUsage!).map((category) => category.name)).toEqual(["System prompt", "Messages"]);

    ConversationReducer.apply({ kind: "update", update: { kind: "usage", used: 5400, size: 200_000 } }, model);
    expect(model.status.contextUsage).toMatchObject({ totalTokens: 5400, maxTokens: 200_000, isAutoCompactEnabled: true, autoCompactThreshold: 180_000 });
    expect(listedCategories(model.status.contextUsage!).map((category) => category.name)).toEqual(["System prompt", "Messages"]);
  });

  test("나눠 알리지 않는 에이전트의 갱신은 총량만 선다", () => {
    const model = newConversationModel();
    ConversationReducer.apply({ kind: "update", update: { kind: "usage", used: 800, size: 1_000_000 } }, model);
    expect(model.status.contextUsage).toEqual({ categories: [], totalTokens: 800, maxTokens: 1_000_000, isAutoCompactEnabled: false });
  });
});
