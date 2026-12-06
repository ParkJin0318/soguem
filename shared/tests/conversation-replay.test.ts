import { describe, expect, test } from "bun:test";
import type { SessionUpdate } from "../session/agent-protocol.ts";
import { stopBackgroundPrompt } from "../session/background-task.ts";
import { USER_SHELL_TOOL, newConversationModel, type ConversationItem, type ConversationModel } from "../session/conversation-model.ts";
import { ConversationReducer } from "../session/conversation-reducer.ts";
import { conversationHandoff } from "../session/handoff.ts";
import { peerMessagePrompt } from "../session/spawn-task.ts";
import { workerResultPrompt, workerTaskPrompt } from "../session/delegate.ts";
import { shellRecordContext, splitTurnContext } from "../session/turn-context.ts";

const REMINDER = "<system-reminder>\nContinue responding in 한국어 (Korean) after compaction.\n</system-reminder>";

function users(model: ConversationModel): string[] {
  return model.items.flatMap((item) => (item.content.kind === "user" ? [item.content.text] : []));
}

function shape(item: ConversationItem): string {
  const { content } = item;
  switch (content.kind) {
    case "user": return `user:${content.text}`;
    case "assistant": return `assistant:${content.text}`;
    case "thinking": return `thinking:${content.text}`;
    case "tool": return `tool:${content.call.name}:${content.call.state}`;
    case "notice": return `notice:${content.notice.kind}`;
    case "card": return `card:${content.card.command}`;
  }
}

const said = (text: string, messageID?: string): SessionUpdate => ({ kind: "userText", text, ...(messageID !== undefined ? { messageID } : {}) });
const answered = (text: string): SessionUpdate => ({ kind: "agentText", text });

describe("splitTurnContext", () => {
  test("글머리에 붙은 안내·셸 기록·넘겨받은 앞 대화만 떼고 사람이 친 글을 남긴다", () => {
    const shell = shellRecordContext({ command: "git status", stdout: "On branch <main> & clean\n", stderr: "" });
    const handoff = conversationHandoff([{ id: "u", imageCount: 0, content: { kind: "user", text: "앞 대화" } }])!.prompt;
    const split = splitTurnContext(`${REMINDER}\n${shell}\n${handoff}\n\n남은 작업 알려줘`);
    expect(split.text).toBe("남은 작업 알려줘");
    expect(split.shells).toEqual([{ command: "git status", stdout: "On branch <main> & clean\n", stderr: "" }]);
  });

  test("붙은 것이 없으면 받은 글 그대로다 — 본문 가운데의 꼬리표는 사람이 친 글이다", () => {
    const text = "  이 태그가 뭐야?\n<system-reminder>x</system-reminder>";
    expect(splitTurnContext(text)).toEqual({ text, shells: [] });
    expect(splitTurnContext("<system-reminder>닫히지 않았다")).toEqual({ text: "<system-reminder>닫히지 않았다", shells: [] });
  });
});

describe("기록 재생", () => {
  test("앱이 사람 턴 앞에 붙인 기록 줄은 사람 말에 보이지 않는다", () => {
    const model = ConversationReducer.replay([said(`${REMINDER}\n\n남은 작업 알려줘`, "u1"), answered("둘 남았습니다")]);
    expect(model.items.map(shape)).toEqual(["user:남은 작업 알려줘", "assistant:둘 남았습니다"]);
    expect(model.items[0]!.messageID).toBe("u1");
  });

  test("`!` 로 돌린 셸은 돌릴 때처럼 그 사람 줄 앞의 카드로 선다", () => {
    const first = shellRecordContext({ command: "echo hi", stdout: "hi\n", stderr: "" });
    const second = shellRecordContext({ command: "ls nope", stdout: "", stderr: "ls: nope: No such file\n" });
    const model = ConversationReducer.replay([answered("앞 답"), said(`${first}\n${second}\n\n결과를 봐 줘`, "u2"), answered("봤습니다")]);
    expect(model.items.map(shape)).toEqual([
      "assistant:앞 답", `tool:${USER_SHELL_TOOL}:succeeded`, `tool:${USER_SHELL_TOOL}:succeeded`, "user:결과를 봐 줘", "assistant:봤습니다",
    ]);
    const cards = model.items.flatMap((item) => (item.content.kind === "tool" ? [item.content.call] : []));
    expect(cards.map((call) => [call.input, call.result])).toEqual([
      [{ command: "echo hi" }, "hi\n"], [{ command: "ls nope" }, "ls: nope: No such file\n"],
    ]);
    for (const [index, item] of model.items.entries()) expect(model.indexByID.get(item.id)).toBe(index);
  });

  test("기록 줄을 뗀 뒤 남은 것이 없는 사람 줄은 세우지 않는다", () => {
    const model = ConversationReducer.replay([said(REMINDER, "u1"), answered("답")]);
    expect(model.items.map(shape)).toEqual(["assistant:답"]);
  });

  test("앱이 사람 대신 보낸 턴은 보낼 때의 화면 문장으로 선다 — 다른 세션의 메시지·작업 멈추기", () => {
    const model = ConversationReducer.replay([
      said(peerMessagePrompt({ id: "s2", title: "로그인 구현" }, "PR-1 머지됐어요.\n이어 가세요")),
      answered("확인했습니다"),
      said(stopBackgroundPrompt({ id: "bg1", title: "npm run dev" })),
      answered("멈췄습니다"),
      said(stopBackgroundPrompt({ id: "tool:t1", title: "sleep 100" })),
    ]);
    expect(users(model)).toEqual(["↪ 로그인 구현: PR-1 머지됐어요.\n이어 가세요", "백그라운드 작업을 멈춰 주십시오 · npm run dev", "백그라운드 작업을 멈춰 주십시오 · sleep 100"]);
  });

  test("다른 세션이 맡긴 일과 돌아온 결과도 보낼 때의 화면 문장으로 선다", () => {
    const model = ConversationReducer.replay([
      said(workerTaskPrompt({ id: "p1", title: "조율" }, "src/a.ts 를 검토해 주십시오.")),
      answered("문제 없습니다."),
      said(workerResultPrompt({ id: "w1", title: "검토", agent: "agy" }, "finished", "문제 없습니다.")),
      answered("확인했습니다"),
    ]);
    expect(users(model)).toEqual(["↪ 조율 에서 맡긴 일: src/a.ts 를 검토해 주십시오.", "↩ 검토 결과: 문제 없습니다."]);
  });

  test("결과 없이 끝난 호출은 재생이 끝날 때 닫는다 — 기록 속 호출은 더 돌지 않는다", () => {
    const model = ConversationReducer.replay([
      said("읽어 줘"),
      { kind: "toolCall", created: true, update: { toolCallId: "t1", name: "Read", kind: "read", status: "in_progress", rawInput: { file_path: "/a" } } },
      { kind: "toolCall", created: false, update: { toolCallId: "t1", status: "completed", text: "본문" } },
      { kind: "toolCall", created: true, update: { toolCallId: "t2", name: "Agent", kind: "other", status: "in_progress", rawInput: { description: "조사" } } },
    ]);
    expect(model.items.map(shape)).toEqual(["user:읽어 줘", "tool:Read:succeeded", "tool:Agent:failed"]);
    expect(model.status.isTurnActive).toBe(false);
  });

  test("멈춘 턴의 기록은 살아 있는 턴과 같은 줄을 남긴다 — 살아 있는 흐름에서는 턴의 끝이 남긴다", () => {
    const model = ConversationReducer.replay([said("길게"), answered("하는 중"), { kind: "interrupted" }, { kind: "interrupted" }, said("다시")]);
    expect(model.items.map(shape)).toEqual(["user:길게", "assistant:하는 중", "notice:interrupted", "user:다시"]);
    const live = newConversationModel();
    ConversationReducer.apply({ kind: "update", update: { kind: "interrupted" } }, live);
    expect(live.items).toEqual([]);
  });
});

describe("에이전트가 스스로 연 턴", () => {
  test("사람 줄 없이 턴이 열리고, 끝나면 흘리던 답과 생각을 닫는다", () => {
    const model = newConversationModel();
    model.status.promptSuggestion = "다음은 이것";
    ConversationReducer.apply({ kind: "turnStarted" }, model, 1_000);
    expect(model.status).toMatchObject({ isTurnActive: true, turnStartedAt: 1_000 });
    expect(model.status.promptSuggestion).toBeUndefined();
    ConversationReducer.apply({ kind: "update", update: { kind: "thought", text: "생각" } }, model, 1_100);
    ConversationReducer.apply({ kind: "update", update: answered("빌드가 끝났습니다") }, model, 1_200);
    expect(model.items.at(-1)?.content).toEqual({ kind: "assistant", text: "빌드가 끝났습니다", isStreaming: true });
    ConversationReducer.apply({ kind: "turnEnded", stopReason: "end_turn", durationMS: 3_000 }, model, 4_000);
    expect(model.items.map(shape)).toEqual(["thinking:생각", "assistant:빌드가 끝났습니다", "notice:turnStats"]);
    expect(model.items.every((item) => (item.content.kind !== "assistant" && item.content.kind !== "thinking") || !item.content.isStreaming)).toBe(true);
    expect(model.status.isTurnActive).toBe(false);
  });
});
