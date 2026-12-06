import { describe, expect, test } from "bun:test";
import { SessionTimes, sessionsOverCap } from "../session-times.ts";

function head(kind: "ready" | "working", itemCount: number, turnStartedAt?: number) {
  return { phase: { kind }, itemCount, status: turnStartedAt === undefined ? {} : { turnStartedAt } } as Parameters<SessionTimes["note"]>[1];
}

function session(id: string, kind = "ready", isRunning = true) {
  return { id, isRunning, phase: { kind } };
}

describe("SessionTimes", () => {
  test("위상이나 항목 수가 바뀔 때만 무언가 한 것으로 센다 — 글자가 흐르는 동안은 세지 않는다", () => {
    let now = 1_000;
    const times = new SessionTimes(() => now);
    times.launched("s1");
    expect(times.note("s1", head("working", 3))).toBe(true);
    now = 2_000;
    expect(times.note("s1", head("working", 3))).toBe(false);
    expect(times.lastActiveAt("s1")).toBe(1_000);
    expect(times.note("s1", head("working", 4))).toBe(true);
    expect(times.lastActiveAt("s1")).toBe(2_000);
  });

  test("목록의 최근 활동은 턴을 시작한 때다 — 도구 호출로는 움직이지 않고 뒤로 가지도 않는다", () => {
    let now = 1_000;
    const times = new SessionTimes(() => now);
    times.launched("s1");
    expect(times.activity("s1")).toEqual({ createdAt: 1_000, activeAt: 1_000 });
    now = 5_000;
    times.note("s1", head("working", 1, 4_000));
    times.note("s1", head("working", 2, 4_000));
    expect(times.activity("s1")).toEqual({ createdAt: 1_000, activeAt: 4_000 });
    times.note("s1", head("ready", 3, 3_000));
    expect(times.activity("s1").activeAt).toBe(4_000);
  });

  test("세션이 다른 세션으로 이어지면 띄운 때와 턴을 시작한 때를 넘겨받는다 — 목록에서 제자리를 지킨다", () => {
    let now = 1_000;
    const times = new SessionTimes(() => now);
    times.launched("s1");
    times.note("s1", head("working", 1, 4_000));
    now = 9_000;
    times.launched("s2");
    times.inherit("s1", "s2");
    expect(times.activity("s2")).toEqual({ createdAt: 1_000, activeAt: 4_000 });
    expect(times.lastActiveAt("s2")).toBe(9_000);
    times.note("s2", head("working", 5, 9_500));
    expect(times.activity("s2").activeAt).toBe(9_500);
  });

  test("닫힌 세션의 때는 버린다", () => {
    const times = new SessionTimes(() => 1_000);
    times.launched("s1");
    times.launched("s2");
    times.retain(new Set(["s2"]));
    expect(times.activity("s1")).toEqual({});
    expect(times.lastActiveAt("s1")).toBe(0);
    expect(times.activity("s2")).toEqual({ createdAt: 1_000, activeAt: 1_000 });
  });
});

describe("sessionsOverCap", () => {
  test("상한 안이면 아무도 내리지 않는다", () => {
    const sessions = [session("a"), session("b")];
    expect(sessionsOverCap(sessions, sessions[1]!, 2, new SessionTimes())).toEqual([]);
  });

  test("넘친 수만큼 오래 쉰 세션부터 — 방금 띄운 것·일하는 것·사람을 기다리는 것·이미 내려간 것은 둔다", () => {
    let now = 0;
    const times = new SessionTimes(() => now);
    const old = session("old");
    const older = session("older");
    const busy = session("busy", "working");
    const asking = session("asking", "awaitingDecision");
    const stopped = session("stopped", "ready", false);
    const fresh = session("fresh");
    for (const [at, each] of [[10, older], [20, old], [1, busy], [2, asking], [3, stopped], [30, fresh]] as const) {
      now = at;
      times.launched(each.id);
    }
    const sessions = [old, older, busy, asking, stopped, fresh];
    expect(sessionsOverCap(sessions, fresh, 4, times).map((each) => each.id)).toEqual(["older"]);
    expect(sessionsOverCap(sessions, fresh, 2, times).map((each) => each.id)).toEqual(["older", "old"]);
  });
});
