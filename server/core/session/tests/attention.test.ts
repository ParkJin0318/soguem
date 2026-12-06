import { describe, expect, test } from "bun:test";
import { FOCUS_LEASE_MS, SessionAttention, type AttentionNotice } from "../attention.ts";

describe("SessionAttention — 창이 앞에 있다는 보고는 임차다", () => {
  test("보고 있는 세션은 알리지 않다가, 보고가 끊긴 채 45초가 지나면 알린다 — 앱을 가려 화면이 알리지 못해도 배너가 막히지 않는다", () => {
    let now = 1_000_000;
    const notices: AttentionNotice[] = [];
    const attention = new SessionAttention({
      levels: () => ({ permission: "banner", idle: "banner", question: "banner" }),
      publish: () => {},
      notify: (notice) => notices.push(notice),
      now: () => now,
    });
    const idle = { kind: "idle" as const, sessionID: "s1", sessionTitle: "정리", detail: () => "끝났습니다" };
    attention.view("screen", "s1");
    attention.focus(true);
    attention.raise(idle);
    expect(notices).toEqual([]);
    now += FOCUS_LEASE_MS - 1_000;
    attention.focus(true);
    now += FOCUS_LEASE_MS - 1_000;
    attention.raise(idle);
    expect(notices).toEqual([]);
    now += 2_000;
    attention.raise(idle);
    expect(notices.map((notice) => notice.body)).toEqual(["정리 — 끝났습니다"]);
  });
});

describe("SessionAttention — 본 세션의 배너는 거둔다", () => {
  test("알린 세션을 사람이 보거나 세션이 없어지면 그 세션의 알림을 거둔다 — 확인하지 않은 적 없는 세션은 거두지 않는다", () => {
    const retracted: string[] = [];
    const attention = new SessionAttention({
      levels: () => ({ permission: "banner", idle: "banner", question: "banner" }),
      publish: () => {},
      notify: () => {},
      retract: (sessionID) => retracted.push(sessionID),
    });
    attention.raise({ kind: "idle", sessionID: "s1", sessionTitle: "정리", detail: () => "끝났습니다" });
    attention.raise({ kind: "permission", sessionID: "s2", sessionTitle: "배포", detail: () => "Bash" });
    attention.view("screen", "s3");
    attention.focus(true);
    expect(retracted).toEqual([]);
    attention.view("screen", "s1");
    expect(retracted).toEqual(["s1"]);
    attention.retain(new Set(["s1", "s3"]));
    expect(retracted).toEqual(["s1", "s2"]);
  });
});
