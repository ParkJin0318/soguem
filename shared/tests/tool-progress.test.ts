import { describe, expect, test } from "bun:test";
import { newConversationModel } from "../session/conversation-model.ts";
import { toolProgressLabel, toolRunState } from "../session/conversation-presentation.ts";
import { ConversationReducer } from "../session/conversation-reducer.ts";

describe("도는 호출의 진행", () => {
  test("진행 갱신은 도는 호출의 줄에 한마디로 서고, 끝난 호출에는 보이지 않는다", () => {
    const model = newConversationModel();
    const call = () => {
      const item = model.items.find((candidate) => candidate.id === "t1")!;
      if (item.content.kind !== "tool") throw new Error("도구 항목이 아니다");
      return item.content.call;
    };
    ConversationReducer.apply({ kind: "update", update: { kind: "toolCall", created: true, update: { toolCallId: "t1", name: "Agent", status: "in_progress", rawInput: { prompt: "찾아라" } } } }, model);
    expect(toolRunState(call())).toEqual({ kind: "running" });
    ConversationReducer.apply({ kind: "update", update: { kind: "toolCall", created: false, update: { toolCallId: "t1", progress: { activity: "Running tests", toolUses: 3, tokens: 22_212 } } } }, model);
    expect(call().input).toEqual({ prompt: "찾아라" });
    expect(toolRunState(call())).toEqual({ kind: "running", detail: "Running tests · 도구 3번 · 22k 토큰" });
    ConversationReducer.apply({ kind: "update", update: { kind: "toolCall", created: false, update: { toolCallId: "t1", status: "completed", text: "끝" } } }, model);
    expect(toolRunState(call())).toEqual({ kind: "done" });
  });

  test("처음 보는 호출의 진행은 줄을 세우지 않는다", () => {
    const model = newConversationModel();
    ConversationReducer.apply({ kind: "update", update: { kind: "toolCall", created: false, update: { toolCallId: "ghost", progress: { toolUses: 1 } } } }, model);
    expect(model.items).toHaveLength(0);
  });

  test("한마디는 실린 것만 잇고 긴 글은 줄인다", () => {
    expect(toolProgressLabel({})).toBeUndefined();
    expect(toolProgressLabel({ toolUses: 0, tokens: 0 })).toBeUndefined();
    expect(toolProgressLabel({ toolUses: 2 })).toBe("도구 2번");
    expect(toolProgressLabel({ activity: `${"가".repeat(80)}\n둘째 줄` })).toBe(`${"가".repeat(59)}…`);
  });
});
