import { afterAll, afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { AgentDefinition } from "../../../../drivers/index.ts";
import { INTEGRATION_SETTINGS_ID, newIntegrationSettings, type IntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { USAGE_INTENTS, USAGE_TOPIC, type UsageStateValue, type UsageTokensValue } from "../../../../shared/protocol/usage.ts";
import type { PlanUsage } from "../../../../shared/session/plan-usage.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { AppHost, type HostServer } from "../../../core/host/host.ts";
import { install, type UsageOptions } from "../module.ts";

class FakeServer implements HostServer {
  intents = new Map<string, IntentHandler>();
  states: UsageStateValue[] = [];
  publish(topic: string, value: unknown): void { if (topic === USAGE_TOPIC) this.states.push(value as UsageStateValue); }
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
}

const root = mkdtempSync(join(tmpdir(), "usage-module-"));
afterAll(() => rmSync(root, { recursive: true, force: true }));
const hosts: AppHost[] = [];
afterEach(async () => { for (const host of hosts.splice(0)) await host.shutdown(); });

let seq = 0;
async function make(options: UsageOptions, saved: Partial<IntegrationSettings> = {}) {
  const home = join(root, `home-${seq += 1}`);
  mkdirSync(home, { recursive: true });
  const server = new FakeServer();
  const store = LocalStore.temporary();
  store.upsert("setting", { ...newIntegrationSettings({ modules: ["usage"], ...saved }), id: INTEGRATION_SETTINGS_ID });
  const host = new AppHost({ server, store, home, assemble: () => ({ meetingNotices: [], packsRoot: "/packs" }) as BaseServices });
  hosts.push(host);
  const usage = install(host, options);
  host.use(usage);
  await host.bootstrap();
  const intent = <T>(name: string, args: unknown): Promise<T> => Promise.resolve(server.intents.get(name)!(args)) as Promise<T>;
  return { home, server, usage, intent, last: () => server.states.at(-1)! };
}

const plan = (utilization: number, extra: Partial<PlanUsage> = {}): PlanUsage => ({
  limits: [{ label: "5시간 한도", utilization, resetsAt: "11월 27일 15:00" }], fetchedAt: Date.UTC(2026, 10, 27, 3), ...extra,
});

describe("요금제 한도", () => {
  test("새로고침은 바로 답하고 — 묻는 동안은 loading, 받으면 막대가 선다. 한도를 알리는 에이전트마다 한 줄이다", async () => {
    const asked: string[] = [];
    let release: (() => void) | undefined;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const { server, usage, intent, last } = await make({
      probePlan: async (definition) => {
        asked.push(definition.kind);
        await gate;
        return definition.kind === "claude" ? plan(41.4, { subscription: "max" }) : { limits: [], fetchedAt: 1, note: "지금 걸린 한도가 없습니다." };
      },
    });
    expect(last().plans).toEqual([]);

    await intent(USAGE_INTENTS.refresh, {});
    expect(asked.sort()).toEqual(["agy", "claude"]);
    expect(last().plans.map((row) => [row.agent, row.label, row.state])).toEqual([["claude", "Claude", "loading"], ["agy", "Antigravity", "loading"]]);

    release!();
    await usage.settled();
    const [claude, agy] = last().plans;
    expect(claude).toEqual({
      agent: "claude", label: "Claude", state: "ready", subscription: "Claude Max", fetchedAt: "2026-11-27T03:00:00.000Z",
      meters: [{ label: "5시간 한도", fraction: 0.414, value: "41% 사용", detail: "11월 27일 15:00 초기화" }],
    });
    expect(agy).toMatchObject({ agent: "agy", state: "ready", meters: [], note: "지금 걸린 한도가 없습니다." });
    expect(last().scanning).toBe(false);
    expect(last().scannedAt).toBeDefined();
    expect(server.states.some((state) => state.scanning)).toBe(true);
  });

  test("받은 지 얼마 안 된 한도는 다시 묻지 않는다 — 수동 새로고침(force)과 시간이 지난 뒤에만 묻는다", async () => {
    let now = new Date(2026, 10, 27, 12, 0, 0);
    let asked = 0;
    const { usage, intent } = await make({ now: () => now, probePlan: async () => { asked += 1; return plan(asked * 10); } }, { agyExecutable: "" });
    const refresh = async (args: unknown) => { await intent(USAGE_INTENTS.refresh, args); await usage.settled(); };
    await refresh({});
    expect(asked).toBe(1);
    await refresh({});
    expect(asked).toBe(1);
    await refresh({ force: true });
    expect(asked).toBe(2);
    now = new Date(now.getTime() + 61_000);
    await refresh({});
    expect(asked).toBe(3);
  });

  test("못 받으면 까닭을 적고 직전 막대를 남긴다. 실행 파일을 못 찾은 것도 실패다", async () => {
    const answers: (() => Promise<PlanUsage | undefined>)[] = [
      async () => plan(30), async () => { throw new Error("요금제 한도 조회 시간이 지났습니다."); }, async () => undefined,
    ];
    const { usage, intent, last } = await make({ probePlan: (_definition: AgentDefinition) => answers.shift()!() }, { agyExecutable: "" });
    const refresh = async () => { await intent(USAGE_INTENTS.refresh, { force: true }); await usage.settled(); };
    await refresh();
    expect(last().plans[0]).toMatchObject({ state: "ready", meters: [{ value: "30% 사용" }] });
    await refresh();
    expect(last().plans[0]).toMatchObject({ state: "failed", note: "요금제 한도를 가져오지 못했습니다 · 요금제 한도 조회 시간이 지났습니다.", meters: [{ value: "30% 사용" }] });
    await refresh();
    expect(last().plans[0]!.state).toBe("failed");
    expect(last().plans[0]!.note).toContain("실행 파일을 찾지 못했습니다");
  });

  test("설정에서 실행 파일을 비운 에이전트는 묻지 않고 줄도 없다", async () => {
    const asked: string[] = [];
    const { usage, intent, last } = await make({ probePlan: async (definition) => { asked.push(definition.kind); return plan(10); } }, { claudeExecutable: "  " });
    await intent(USAGE_INTENTS.refresh, {});
    await usage.settled();
    expect(asked).toEqual(["agy"]);
    expect(last().plans.map((row) => row.agent)).toEqual(["agy"]);
  });
});

describe("토큰", () => {
  test("홈의 기록에서 세어 고른 기간의 합계를 낸다 — 실행 파일을 비운 에이전트의 기록도 센다", async () => {
    const now = new Date(2026, 10, 27, 12, 0);
    const { home, usage, intent, last } = await make({ now: () => now, probePlan: async () => undefined }, { claudeExecutable: "", agyExecutable: "" });
    const project = join(home, ".claude", "projects", "-Users-me-app");
    mkdirSync(project, { recursive: true });
    const at = (day: number) => new Date(2026, 10, day, 10).toISOString();
    const line = (id: string, day: number, output: number) => `${JSON.stringify({
      type: "assistant", requestId: `req-${id}`, timestamp: at(day), cwd: "/work/app",
      message: { id, model: "claude-fable-5-2", usage: { input_tokens: 1, cache_read_input_tokens: 90, cache_creation_input_tokens: 4, output_tokens: output } },
    })}\n`;
    writeFileSync(join(project, "s1.jsonl"), line("m1", 26, 5) + line("m1", 26, 5) + line("m2", 27, 15) + line("m3", 1, 25));
    const logs = join(home, ".gemini", "antigravity-cli", "brain", "conv-1", ".system_generated", "logs");
    mkdirSync(logs, { recursive: true });
    writeFileSync(join(logs, "transcript.jsonl"), `${JSON.stringify({ type: "PLANNER_RESPONSE", step_index: 1, created_at: at(27), model: "gemini-3-pro", input_tokens: 10, cache_read_tokens: 20, output_tokens: 3 })}\n`);

    expect((await intent<UsageTokensValue>(USAGE_INTENTS.tokens, { range: "7d" })).total.total).toBe(0);
    await intent(USAGE_INTENTS.refresh, {});
    await usage.settled();
    expect(last().plans).toEqual([]);
    expect(last().scanError).toBeUndefined();

    const week = await intent<UsageTokensValue>(USAGE_INTENTS.tokens, { range: "7d" });
    expect(week.total).toEqual({ input: 12, cacheRead: 200, cacheWrite: 8, output: 23, total: 243, responses: 3 });
    expect(week.series.map((entry) => entry.label)).toEqual(["claude-fable-5-2", "gemini-3-pro"]);
    expect(week.days.slice(-2).map((day) => day.values)).toEqual([[100, 0], [110, 33]]);
    expect(week.models.map((row) => [row.label, row.detail, row.total])).toEqual([["claude-fable-5-2", "Claude", 210], ["gemini-3-pro", "Antigravity", 33]]);
    expect(week.projects.map((row) => [row.label, row.detail])).toEqual([["app", "/work/app"], ["폴더 정보 없음", "기록이 폴더를 알리지 않습니다"]]);
    expect((await intent<UsageTokensValue>(USAGE_INTENTS.tokens, { range: "month" })).total.responses).toBe(4);
    await expect(intent(USAGE_INTENTS.tokens, { range: "1y" })).rejects.toThrow("잘못된 인자");
  });
});
