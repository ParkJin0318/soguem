import { describe, expect, test } from "bun:test";
import { newConversationItem, newToolCall, type ConversationItem } from "../session/conversation-model.ts";
import { TranscriptLayout, rowID, subagentGroupID } from "../session/transcript-layout.ts";

function tool(id: string, name: string, kind: "read" | "other" | "execute", parent?: string): ConversationItem {
  return newConversationItem({
    id, content: { kind: "tool", call: newToolCall({ toolUseID: id, name, kind, state: "succeeded" }) },
    ...(parent !== undefined ? { parentToolUseID: parent } : {}),
  });
}

const user = newConversationItem({ id: "u1", content: { kind: "user", text: "찾아 줘" } });
const answer = newConversationItem({ id: "a1", content: { kind: "assistant", text: "끝", isStreaming: false } });
const childText = newConversationItem({ id: "c3", content: { kind: "assistant", text: "하위 답", isStreaming: false }, parentToolUseID: "agent" });

describe("TranscriptLayout — 하위 에이전트", () => {
  const items = [user, tool("agent", "Agent", "other"), tool("c1", "Read", "read", "agent"), tool("c2", "Bash", "execute", "agent"), childText, answer];

  test("안쪽 항목은 본 대화에 서지 않고 띄운 호출 아래 한 줄로 접힌다", () => {
    const rows = TranscriptLayout.rows(items, new Set());
    expect(rows.map(rowID)).toEqual(["u1", "agent", `group:${subagentGroupID("agent")}`, "a1"]);
    const group = rows[2]!;
    expect(group.kind === "toolGroup" ? group.group.summary : "").toBe("하위 에이전트 · 파일 1개 읽음 · 명령 1개 실행");
  });

  test("펼치면 안쪽 대화가 그 줄 아래에 선다", () => {
    const rows = TranscriptLayout.rows(items, new Set([subagentGroupID("agent")]));
    expect(rows.map(rowID)).toEqual(["u1", "agent", `group:${subagentGroupID("agent")}`, "c1", "c2", "c3", "a1"]);
    expect(rows.slice(3, 6).every((row) => row.kind === "item" && row.group === subagentGroupID("agent"))).toBe(true);
  });

  test("띄운 호출이 대화에 없으면 본 대화에 그대로 둔다", () => {
    const rows = TranscriptLayout.rows([user, childText, answer], new Set());
    expect(rows.map(rowID)).toEqual(["u1", "c3", "a1"]);
  });

  test("도구 없이 답만 낸 하위 에이전트", () => {
    const rows = TranscriptLayout.rows([user, tool("agent", "Agent", "other"), childText], new Set());
    const group = rows[2]!;
    expect(group.kind === "toolGroup" ? group.group.summary : "").toBe("하위 에이전트의 답");
  });
});
