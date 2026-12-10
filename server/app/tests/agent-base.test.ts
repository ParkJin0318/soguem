import { afterEach, describe, expect, test } from "bun:test";
import type { AgentOptions } from "../../../drivers/index.ts";
import { INTEGRATION_SETTINGS_ID, newIntegrationSettings, type IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { IntentHandler } from "../../../shared/protocol/daemon.ts";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import { AppHost, type AppModule, type HostServer } from "../../core/host/host.ts";
import { SESSION_ENGINE } from "../../core/session/engine.ts";
import { PermissionModeMemory } from "../../core/session/permission-memory.ts";
import type { CoreServices } from "../assembly.ts";
import { install } from "../agent-base.ts";
import { summaryModelOptions } from "../settings-form.ts";
import { serverAgents } from "../../core/engine/agents.ts";

class FakeServer implements HostServer {
  intents = new Map<string, IntentHandler>();
  publish(): void {}
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
}

const hosts: AppHost[] = [];
afterEach(async () => { for (const host of hosts.splice(0)) await host.shutdown(); });

function make(saved?: Partial<IntegrationSettings>) {
  const server = new FakeServer();
  const store = LocalStore.temporary();
  if (saved !== undefined) store.upsert("setting", { ...newIntegrationSettings(saved), id: INTEGRATION_SETTINGS_ID });
  const host = new AppHost({
    server, store, home: "/nonexistent-home",
    assemble: () => ({ sources: [], meetingNotices: [], packsRoot: "/packs" }) as unknown as CoreServices,
    defaultSettings: () => newIntegrationSettings({ soguemRepoPath: "/default" }),
  });
  hosts.push(host);
  return { host, store, server };
}

const options = (models: string[]): AgentOptions => ({
  modes: [],
  configOptions: [{ id: "model", name: "모델", category: "model", currentValue: models[0]!, options: models.map((value) => ({ value, name: value.toUpperCase() })) }],
} as unknown as AgentOptions);

describe("모델 카탈로그", () => {
  test("세션 엔진이 없으면 세션 없이 물어 채우고 저장한다 — 요약 모델의 선택지에 그 에이전트의 모델이 선다", async () => {
    const { host, store } = make({ modules: ["meetings"] });
    const asked: AgentKind[] = [];
    let changed = 0;
    const base = install(host, {
      probeAgent: async (agent) => { asked.push(agent); return agent === "agy" ? options(["gemini-x", "gemini-y"]) : undefined; },
      changed: () => { changed += 1; },
    });
    host.use(base);
    await host.bootstrap();
    await base.refreshModels();
    expect(asked.sort()).toEqual(["agy", "claude", "local"]);
    expect(changed).toBeGreaterThan(0);
    const catalog = new PermissionModeMemory(store).catalog();
    expect(catalog.map((entry) => [entry.agent, entry.models.map((model) => model.value)])).toEqual([["agy", ["gemini-x", "gemini-y"]]]);

    const choices = summaryModelOptions(host.settings, serverAgents(), catalog);
    expect(choices.map((choice) => choice.value)).toEqual(["claude:opus", "claude:sonnet", "claude:haiku", "claude:fable", "agy:gemini-x", "agy:gemini-y"]);
    expect(choices.at(-1)).toEqual({ value: "agy:gemini-y", label: "Antigravity · GEMINI-Y" });
    const kept = summaryModelOptions({ ...host.settings, summaryModel: "agy:gone" }, serverAgents(), []);
    expect(kept.at(-1)).toEqual({ value: "agy:gone", label: "Antigravity · gone" });
  });

  test("실행 파일 설정이 바뀌면 다시 묻는다 — 늦게 설정한 에이전트도 목록에 선다", async () => {
    const { host } = make({ modules: ["meetings"] });
    const asked: AgentKind[] = [];
    const base = install(host, {
      delayMs: 0,
      probeAgent: async (agent) => {
        asked.push(agent);
        return agent === "local" && host.settings.localExecutable !== "" ? options(["qwen4"]) : undefined;
      },
    });
    host.use(base);
    await host.bootstrap();
    const wait = async (done: () => boolean) => {
      for (let tries = 0; tries < 200 && !done(); tries += 1) await Bun.sleep(5);
    };
    await wait(() => asked.includes("local"));
    const before = asked.length;
    await host.saveSettings({ ...host.settings });
    await Bun.sleep(20);
    expect(asked.length).toBe(before);
    await host.saveSettings({ ...host.settings, localExecutable: "/Users/dev/.local/bin/qwen4" });
    await wait(() => asked.filter((agent) => agent === "local").length === 2);
    expect(asked.filter((agent) => agent === "local")).toHaveLength(2);
  });

  test("세션 엔진이 꽂혀 있으면 엔진이 채운다 — 여기서는 묻지 않는다. 온보딩 동안에도 묻지 않는다", async () => {
    const withEngine = make({ modules: ["sessions"] });
    let asked = 0;
    const probeAgent = async (): Promise<AgentOptions | undefined> => { asked += 1; return undefined; };
    withEngine.host.use({ name: SESSION_ENGINE } as AppModule);
    const base = install(withEngine.host, { probeAgent });
    withEngine.host.use(base);
    await withEngine.host.bootstrap();
    await base.refreshModels();

    const onboarding = make();
    const fresh = install(onboarding.host, { probeAgent });
    onboarding.host.use(fresh);
    await onboarding.host.bootstrap();
    expect(onboarding.host.onboarding).toBe(true);
    await fresh.refreshModels();
    expect(asked).toBe(0);
  });
});
