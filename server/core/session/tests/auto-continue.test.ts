import { describe, expect, test } from "bun:test";
import { QUIT_RESUME, SleepWatch, pickInterrupted, type InterruptedTurn, type SleepWatchTarget } from "../auto-continue.ts";
import { SLEEP_CONTINUATION } from "../../../../shared/session/auto-continuation.ts";
import { ConversationReducer } from "../../../../shared/session/conversation-reducer.ts";

const HOUR = 60 * 60 * 1000;

function turn(at: number): InterruptedTurn {
  return { at, resume: async () => {}, dismiss: () => {} };
}

describe("pickInterrupted — 꺼진 사이 멈춘 턴", () => {
  test("하루 안의 것 가운데 최근 넷을 고르고, 나머지는 지울 것으로 돌려준다", () => {
    const now = 100 * HOUR;
    const turns = [turn(now - 1 * HOUR), turn(now - 30 * HOUR), turn(now - 2 * HOUR), turn(now - 3 * HOUR), turn(now - 4 * HOUR), turn(now - 5 * HOUR)];
    const { resume, dismiss } = pickInterrupted(turns, now);
    expect(resume.map((entry) => (now - entry.at) / HOUR)).toEqual([1, 2, 3, 4]);
    expect(dismiss.map((entry) => (now - entry.at) / HOUR).sort((a, b) => a - b)).toEqual([5, 30]);
    expect(QUIT_RESUME.limit).toBe(4);
  });
});

class Target implements SleepWatchTarget {
  continued = 0;
  started: number | undefined;
  rev = 0;
  busy = false;
  constructor(readonly id: string, started?: number) {
    this.started = started;
  }
  turnStartedAt(): number | undefined { return this.started; }
  revision(): number { return this.rev; }
  waiting(): boolean { return this.busy; }
  continueAfterSleep(): void { this.continued += 1; }
}

describe("SleepWatch — 잠든 사이 끊긴 턴", () => {
  const t0 = 1_000_000;
  const watch = (targets: Target[]) => new SleepWatch({ sessions: () => targets, gapMs: 30_000, graceMs: 60_000 });

  test("잠들기 전에 시작한 턴이 깨어난 뒤 60초 동안 조용하면 한 번 이어 간다", () => {
    const stuck = new Target("stuck", t0 - 10_000);
    const sleeper = watch([stuck]);
    sleeper.tick(t0);
    sleeper.tick(t0 + 5_000);
    sleeper.tick(t0 + 3_600_000);
    expect(stuck.continued).toBe(0);
    sleeper.tick(t0 + 3_600_000 + 30_000);
    expect(stuck.continued).toBe(0);
    sleeper.tick(t0 + 3_600_000 + 60_000);
    expect(stuck.continued).toBe(1);
    sleeper.tick(t0 + 3_600_000 + 65_000);
    expect(stuck.continued).toBe(1);
  });

  test("마지막 틱 뒤에 시작해 곧 잠든 턴도 건넌 것으로 친다 — 잠든 때는 마지막 틱보다 늦을 수 있다", () => {
    const late = new Target("late", t0 + 3_000);
    const sleeper = new SleepWatch({ sessions: () => [late], tickMs: 5_000, gapMs: 30_000, graceMs: 60_000 });
    sleeper.tick(t0);
    sleeper.tick(t0 + 600_000);
    for (let at = t0 + 605_000; at <= t0 + 660_000; at += 5_000) sleeper.tick(at);
    expect(late.continued).toBe(1);
  });

  test("틱 간격이 짧으면 잠든 것이 아니다", () => {
    const busy = new Target("busy", t0 - 10_000);
    const sleeper = watch([busy]);
    for (let at = t0; at <= t0 + 300_000; at += 5_000) sleeper.tick(at);
    expect(busy.continued).toBe(0);
  });

  const awake = (sleeper: SleepWatch, from: number, to: number) => {
    for (let at = from; at <= to; at += 5_000) sleeper.tick(at);
  };

  test("깨어난 뒤 무언가 냈거나, 기다리는 것이 있거나, 끝났거나, 깨어난 뒤 시작한 턴은 두고 본다", () => {
    const recovered = new Target("recovered", t0 - 10_000);
    const waiting = new Target("waiting", t0 - 10_000);
    const finished = new Target("finished", t0 - 10_000);
    const fresh = new Target("fresh", t0 + 50_000);
    const idle = new Target("idle");
    const control = new Target("control", t0 - 10_000);
    const sleeper = watch([recovered, waiting, finished, fresh, idle, control]);
    sleeper.tick(t0);
    sleeper.tick(t0 + 40_000);
    recovered.rev += 1;
    waiting.busy = true;
    finished.started = undefined;
    awake(sleeper, t0 + 45_000, t0 + 40_000 + 60_000);
    expect([recovered, waiting, finished, fresh, idle, control].map((target) => target.continued)).toEqual([0, 0, 0, 0, 0, 1]);
  });

  test("세션마다 60초에 한 번 — 유예가 짧아도 곧바로 다시 잠들었다 깬 같은 세션에 두 번 보내지 않는다", () => {
    const stuck = new Target("stuck", t0 - 10_000);
    const sleeper = new SleepWatch({ sessions: () => [stuck], gapMs: 30_000, graceMs: 10_000 });
    sleeper.tick(t0);
    sleeper.tick(t0 + 40_000);
    awake(sleeper, t0 + 45_000, t0 + 50_000);
    expect(stuck.continued).toBe(1);
    sleeper.tick(t0 + 50_000 + 35_000);
    awake(sleeper, t0 + 90_000, t0 + 105_000);
    expect(stuck.continued).toBe(1);
  });
});

describe("이어 가기 턴의 재생", () => {
  test("기록을 다시 읽어도 보낼 때처럼 화면 문장으로 그린다 — 사람이 친 같은 글자가 아니면 그대로다", () => {
    const user = (text: string) => ({ kind: "userText" as const, text });
    const answer = { kind: "agentText" as const, text: "네" };
    const replayed = ConversationReducer.replay([user(QUIT_RESUME.prompt), answer, user(SLEEP_CONTINUATION.prompt), answer, user("이어서 해 줘")]);
    expect(replayed.items.flatMap((item) => (item.content.kind === "user" ? [item.content.text] : []))).toEqual([
      QUIT_RESUME.display, SLEEP_CONTINUATION.display, "이어서 해 줘",
    ]);
  });
});
