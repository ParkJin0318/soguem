import { describe, expect, test } from "bun:test";
import { newConversationModel } from "../session/conversation-model.ts";
import { ConversationReducer } from "../session/conversation-reducer.ts";
import { canonicalToolName, type SessionUpdate } from "../session/agent-protocol.ts";
import type { JSONValue } from "../session/json-value.ts";
import type { TaskEntry } from "../session/task-entry.ts";
import { UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME, applyPlanUpdate, wrapUpContent } from "../session/turn-box.ts";

const done = (id: string): SessionUpdate => ({ kind: "toolCall", created: false, update: { toolCallId: id, status: "completed" } });
const toolCall = (id: string, name: string, input: JSONValue): SessionUpdate[] => [
  { kind: "toolCall", created: true, update: { toolCallId: id, name, status: "pending", rawInput: input } },
  done(id),
];

describe("턴 도구 — 할일 목록", () => {
  test("items 로 세우고 advance·done·start 로 옮긴다", () => {
    const tasks: TaskEntry[] = [];
    expect(applyPlanUpdate(tasks, { items: [{ content: "살펴보기", status: "in_progress" }, { content: "고치기", status: "pending" }, { content: "확인", status: "pending" }] }))
      .toEqual({ ok: true, summary: "Plan shown (3 steps)." });
    expect(applyPlanUpdate(tasks, { advance: true })).toEqual({ ok: true, summary: "Plan updated: step 2 of 3 is in progress." });
    expect(applyPlanUpdate(tasks, { done: [2], start: 3 }).ok).toBe(true);
    expect(tasks.map((task) => task.status)).toEqual(["completed", "completed", "in_progress"]);
    expect(applyPlanUpdate(tasks, { done: [9] })).toMatchObject({ ok: false });
    expect(applyPlanUpdate(tasks, {})).toMatchObject({ ok: false });
  });

  test("리듀서는 끝난 호출만 한 번씩 적용하고 wrap_up 은 목록을 끝낸다", () => {
    const model = newConversationModel();
    const apply = (updates: SessionUpdate[]) => {
      for (const update of updates) ConversationReducer.apply({ kind: "update", update }, model);
    };
    apply(toolCall("t1", UPDATE_PLAN_FULL_NAME, { scope: "first_task", items: [{ content: "하나", status: "in_progress" }, { content: "둘", status: "pending" }] }));
    apply(toolCall("t2", UPDATE_PLAN_FULL_NAME, { advance: true }).slice(0, 1));
    expect(model.tasks.map((task) => task.status)).toEqual(["in_progress", "pending"]);
    apply([done("t2")]);
    apply([done("t2")]);
    expect(model.tasks.map((task) => [task.subject, task.status])).toEqual([["하나", "completed"], ["둘", "in_progress"]]);
    apply(toolCall("t4", canonicalToolName("mcp_turn_wrap_up"), { recap: "다 했습니다." }));
    expect(WRAP_UP_FULL_NAME).toBe("mcp__turn__wrap_up");
    expect(model.tasks.every((task) => task.status === "completed")).toBe(true);
  });
});

describe("턴 도구 — 다음 단계 상자", () => {
  test("요약이 없으면 상자도 없고, 질문이 없으면 단추를 버린다", () => {
    expect(wrapUpContent({ ask: "할까요?" })).toBeUndefined();
    expect(wrapUpContent({ recap: "고쳤습니다.", actions: [{ label: "네" }] })).toEqual({ recap: "고쳤습니다.", actions: [] });
    expect(wrapUpContent({
      recap: "고쳤습니다.", ask: "커밋할까요?", blocked: true,
      actions: [{ action: "commit" }, { label: "아직", message: "커밋하지 말고 기다려 주십시오" }, { label: "셋째" }, { action: "deploy" }],
    })).toEqual({
      recap: "고쳤습니다.", ask: "커밋할까요?", blocked: true,
      actions: [{ kind: "app", action: "commit" }, { kind: "reply", label: "아직", message: "커밋하지 말고 기다려 주십시오" }],
    });
  });
});
