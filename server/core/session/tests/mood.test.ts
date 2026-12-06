import { describe, expect, test } from "bun:test";
import type { LiveSessionPhase } from "../../../../shared/session/conversation-presentation.ts";
import { sessionIndicator, sessionMood } from "../mood.ts";

type Subject = Parameters<typeof sessionIndicator>[0];

function subject(kind: LiveSessionPhase["kind"], extra: { startError?: string; pending?: number } = {}): Subject {
  return {
    phase: kind === "exited" ? { kind, code: 0 } : { kind },
    ...(extra.startError !== undefined ? { startError: extra.startError } : {}),
    model: { pending: Array.from({ length: extra.pending ?? 0 }), items: [], background: [] } as unknown as Subject["model"],
  };
}

describe("sessionIndicator", () => {
  test("기동 실패가 먼저이고, 끝난 세션은 대기 중인 요청이 남아 있어도 끝난 것이다", () => {
    expect(sessionIndicator(subject("exited", { startError: "spawn ENOENT" }))).toBe("failed");
    expect(sessionIndicator(subject("exited", { pending: 1 }))).toBe("ended");
  });

  test("사람 판단을 기다리면 응답 중이어도 입력 필요다", () => {
    expect(sessionIndicator(subject("awaitingDecision"))).toBe("needsInput");
    expect(sessionIndicator(subject("working", { pending: 1 }))).toBe("needsInput");
    expect(sessionIndicator(subject("working"))).toBe("working");
    expect(sessionIndicator(subject("ready"))).toBe("none");
  });
});

describe("sessionMood", () => {
  const none = new Set<string>();

  test("세션이 없거나 모두 쉬면 쉬는 중이다", () => {
    expect(sessionMood([], none)).toEqual({ kind: "resting", label: "쉬는 중" });
    expect(sessionMood([{ id: "a", indicator: "none" }, { id: "b", indicator: "ended" }], none).kind).toBe("resting");
  });

  test("사람 손이 필요한 것이 먼저다 — 판단 대기, 기동 실패, 작업 중의 차례", () => {
    const sessions = [
      { id: "a", indicator: "working" }, { id: "b", indicator: "failed" }, { id: "c", indicator: "needsInput" }, { id: "d", indicator: "needsInput" },
    ] as const;
    expect(sessionMood(sessions, none)).toEqual({ kind: "needs", label: "판단 대기 2건" });
    expect(sessionMood(sessions.slice(0, 2), none)).toEqual({ kind: "failed", label: "기동하지 못한 세션 있음" });
    expect(sessionMood(sessions.slice(0, 1), none)).toEqual({ kind: "working", label: "작업 중" });
    expect(sessionMood([{ id: "a", indicator: "working" }, { id: "e", indicator: "working" }], none).label).toBe("작업 2건 진행 중");
  });

  test("응답을 마쳤는데 아직 보지 않은 세션이 있으면 방금 끝냄이다 — 보면 쉬는 중으로 돌아간다", () => {
    const sessions = [{ id: "a", indicator: "none" }] as const;
    expect(sessionMood(sessions, new Set(["a"]))).toEqual({ kind: "done", label: "방금 끝냄" });
    expect(sessionMood(sessions, none).kind).toBe("resting");
  });

  test("확인하지 않은 세션이 다시 일하거나 끝났으면 방금 끝냄이 아니다", () => {
    expect(sessionMood([{ id: "a", indicator: "working" }], new Set(["a"])).kind).toBe("working");
    expect(sessionMood([{ id: "a", indicator: "ended" }], new Set(["a"])).kind).toBe("resting");
  });
});
