import { describe, expect, test } from "bun:test";
import type { AgentBucket } from "../ledger.ts";
import { rangeDays, seriesSlots, tokenSummary } from "../tokens.ts";

const NOW = new Date(2026, 10, 27, 15, 30);
const HOME = "/Users/me";

function bucket(day: string, model: string, total: number, extra: Partial<AgentBucket> = {}): AgentBucket {
  return { agent: "claude", day, model, project: `${HOME}/app`, input: 1, cacheRead: total - 4, cacheWrite: 2, output: 1, responses: 1, ...extra };
}

const summary = (buckets: AgentBucket[], range: "7d" | "30d" | "month" = "7d") =>
  tokenSummary({ buckets, range, now: NOW, home: HOME, agentLabel: (agent) => (agent === "claude" ? "Claude" : "Antigravity") });

describe("기간", () => {
  test("오늘까지 7일·30일, 이번 달은 1일부터 — 오래된 날부터", () => {
    const stamp = (at: Date) => `${at.getMonth() + 1}/${at.getDate()}`;
    expect(rangeDays("7d", NOW).map(stamp)).toEqual(["11/21", "11/22", "11/23", "11/24", "11/25", "11/26", "11/27"]);
    expect(rangeDays("30d", NOW)).toHaveLength(30);
    expect(stamp(rangeDays("30d", NOW)[0]!)).toBe("10/29");
    expect(rangeDays("month", NOW)).toHaveLength(27);
    expect(stamp(rangeDays("month", NOW)[0]!)).toBe("11/1");
    expect(rangeDays("month", new Date(2026, 11, 1, 0, 5))).toHaveLength(1);
  });

  test("기간 밖의 날은 세지 않고, 쓰지 않은 날도 0 으로 선다", () => {
    const value = summary([bucket("2026-11-20", "fable", 500), bucket("2026-11-21", "fable", 100), bucket("2026-11-27", "fable", 300)]);
    expect(value.rangeLabel).toBe("11월 21일 ~ 11월 27일");
    expect(value.total).toEqual({ input: 2, cacheRead: 392, cacheWrite: 4, output: 2, total: 400, responses: 2 });
    expect(value.days.map((day) => day.total)).toEqual([100, 0, 0, 0, 0, 0, 300]);
    expect(value.days[0]).toMatchObject({ date: "2026-11-21", label: "11월 21일 (토)" });
    expect(value.days[6]!.label).toBe("11월 27일 (금)");
    expect(summary([bucket("2026-11-20", "fable", 500)], "30d").total.total).toBe(500);
  });

  test("센 것이 없으면 계열과 표가 비고 날은 그대로 선다", () => {
    const value = summary([]);
    expect(value.total.total).toBe(0);
    expect(value.series).toEqual([]);
    expect(value.days).toHaveLength(7);
    expect(value.days.every((day) => day.total === 0 && day.values.length === 0)).toBe(true);
    expect(value.models).toEqual([]);
    expect(value.projects).toEqual([]);
  });
});

describe("계열", () => {
  const buckets = [
    bucket("2026-10-01", "fable", 9000), bucket("2026-10-01", "opus", 8000), bucket("2026-10-01", "haiku", 7000),
    bucket("2026-10-01", "gemini", 6000, { agent: "agy" }), bucket("2026-10-01", "flash", 5000, { agent: "agy" }), bucket("2026-10-01", "mini", 4000),
    bucket("2026-11-25", "haiku", 900), bucket("2026-11-25", "fable", 100), bucket("2026-11-26", "flash", 50, { agent: "agy" }), bucket("2026-11-26", "mini", 30),
  ];

  test("색 자리는 센 기록 전체에서 많이 쓴 넷이다 — 같은 모델이 에이전트가 다르면 다른 계열이다", () => {
    expect([...seriesSlots(buckets)]).toEqual([["claude:fable", 1], ["claude:opus", 2], ["claude:haiku", 3], ["agy:gemini", 4]]);
    expect([...seriesSlots([bucket("2026-11-01", "same", 10), bucket("2026-11-01", "same", 10, { agent: "agy" })])]).toEqual([["agy:same", 1], ["claude:same", 2]]);
  });

  test("기간에 쓴 모델만 자리 차례로 서고 자리가 없는 모델은 맨 뒤의 「그 밖」으로 모인다", () => {
    const value = summary(buckets);
    expect(value.series).toEqual([
      { id: "claude:fable", label: "fable", slot: 1 }, { id: "claude:haiku", label: "haiku", slot: 3 }, { id: "(other)", label: "그 밖", slot: 0 },
    ]);
    const day25 = value.days.find((day) => day.date === "2026-11-25")!;
    const day26 = value.days.find((day) => day.date === "2026-11-26")!;
    expect(day25.values).toEqual([100, 900, 0]);
    expect(day26.values).toEqual([0, 0, 80]);
    expect(day26.total).toBe(80);
    expect(value.models.map((row) => [row.label, row.detail, row.slot, row.total])).toEqual([
      ["haiku", "Claude", 3, 900], ["fable", "Claude", 1, 100], ["flash", "Antigravity", 0, 50], ["mini", "Claude", 0, 30],
    ]);
    expect(value.models[0]!.share).toBeCloseTo(900 / 1080);
  });
});

describe("폴더", () => {
  test("worktree 는 레포로, 평가·임시 폴더는 한 줄로 모으고 홈은 ~ 로 줄인다", () => {
    const value = summary([
      bucket("2026-11-27", "fable", 100),
      bucket("2026-11-27", "fable", 200, { project: `${HOME}/app/.claude/worktrees/fix-login` }),
      bucket("2026-11-27", "fable", 50, { project: `${HOME}/app/.claude/worktrees/fix-login/server` }),
      bucket("2026-11-27", "fable", 40, { project: "/private/var/folders/ab/cd/T/eval-1" }),
      bucket("2026-11-27", "fable", 30, { project: "/var/folders/ab/cd/T/eval-2" }),
      bucket("2026-11-27", "gemini", 20, { agent: "agy", project: "" }),
      bucket("2026-11-27", "fable", 10, { project: "/opt/tool" }),
    ]);
    expect(value.projects.map((row) => [row.label, row.detail, row.total])).toEqual([
      ["app", "~/app", 350], ["임시 폴더", "평가·임시 실행", 70], ["폴더 정보 없음", "기록이 폴더를 알리지 않습니다", 20], ["tool", "/opt/tool", 10],
    ]);
  });

  test("폴더가 많으면 여덟 줄 뒤를 「그 밖」 한 줄로 접는다 — 한 줄만 넘치면 접지 않는다", () => {
    const folders = (count: number) => Array.from({ length: count }, (_, index) => bucket("2026-11-27", "fable", 1000 - index, { project: `/work/p${index}` }));
    expect(summary(folders(9)).projects.map((row) => row.label)).toEqual(["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"]);
    const folded = summary(folders(11)).projects;
    expect(folded.map((row) => row.label)).toEqual(["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "그 밖 3곳"]);
    expect(folded.at(-1)).toMatchObject({ id: "(other)", total: 992 + 991 + 990, responses: 3 });
    expect(folded.reduce((sum, row) => sum + row.share, 0)).toBeCloseTo(1);
  });
});
