import { describe, expect, test } from "bun:test";
import type { SessionConfigOption, AgentKind } from "../../shared/session/agent-protocol.ts";
import { createAgents } from "../agents/agents.ts";
import { ModelCatalog, type CatalogEntry } from "../models/model-catalog.ts";
import { probeAgentOptions, type AgentOptions } from "../models/probe.ts";
import { FakeAgent } from "./fake-agent.ts";

const agents = createAgents({ agy: { workspace: "/tmp/soguem-drivers-test-agy" } });
const spec = { cwd: "/tmp", env: {}, executable: "/bin/agent" };

function modelOption(values: string[], current = values[0]!): SessionConfigOption {
  return { id: "model", name: "Model", category: "model", currentValue: current, options: values.map((value) => ({ value, name: value.toUpperCase() })) };
}

describe("probeAgentOptions", () => {
  test("세션을 열지 않고 연결에 묻는다 — 끝나면 프로세스를 남기지 않는다", async () => {
    const fake = new FakeAgent();
    const options = await probeAgentOptions({ definition: agents.get("claude"), spec, connection: () => fake });
    expect(fake.calls).toEqual(["options"]);
    expect(options.configOptions.find((option) => option.category === "model")?.options.map((choice) => choice.value)).toEqual(["sonnet", "haiku"]);
    expect(options.modes.map((mode) => mode.id)).toContain("plan");
    expect(fake.isRunning).toBe(false);
  });

  test("못 물으면 던지고 프로세스를 남기지 않는다", async () => {
    const fake = new FakeAgent();
    fake.options = async () => { throw new Error("Authentication required"); };
    await expect(probeAgentOptions({ definition: agents.get("agy"), spec, connection: () => fake })).rejects.toThrow("Authentication required");
    expect(fake.isRunning).toBe(false);
  });

  test("Claude 의 설정만 묻는 기동은 훅·팩·도구를 싣지 않고 기록도 남기지 않는다", () => {
    const command = agents.get("claude").command({ ...spec, agent: "claude", packs: ["/packs/a"], mcpServers: [], additionalDirectories: [], bare: true });
    expect(command.argv).toEqual([
      "/bin/agent", "--output-format", "stream-json", "--verbose", "--input-format", "stream-json",
      "--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool=stdio", "--no-session-persistence",
    ]);
  });

  test("agy 의 설정만 묻는 기동은 앱 폴더를 붙이지 않는다 — 떠 있는 세션이 그 폴더의 훅을 읽고 있다", () => {
    const command = agents.get("agy").command({ ...spec, agent: "agy", packs: [], mcpServers: [], additionalDirectories: [], bare: true });
    expect(command.argv).toEqual(["/bin/agent", "acp"]);
  });
});

describe("ModelCatalog", () => {
  function catalog(init: {
    probe?: (agent: AgentKind) => Promise<AgentOptions | undefined>; restore?: CatalogEntry[]; now?: () => number;
  } = {}) {
    const persisted: CatalogEntry[] = [];
    let changes = 0;
    const probed: AgentKind[] = [];
    const made = new ModelCatalog({
      agents,
      probe: async (agent) => {
        probed.push(agent);
        return init.probe?.(agent);
      },
      restore: () => init.restore ?? [],
      persist: (entry) => persisted.push(entry),
      changed: () => { changes += 1; },
      ...(init.now !== undefined ? { now: init.now } : {}),
    });
    return { catalog: made, persisted, probed, changes: () => changes };
  }

  test("떠 있는 세션이 알린 모델을 쥔다 — 바뀌었을 때만 알리고 남긴다", () => {
    const { catalog: models, persisted, changes } = catalog();
    expect(models.known()).toEqual([]);
    models.observe("agy", [modelOption(["gemini"])], {});
    models.observe("agy", [modelOption(["gemini"])], {});
    expect(models.models("agy").map((choice) => choice.value)).toEqual(["gemini"]);
    expect(models.known()).toEqual(["agy"]);
    expect(changes()).toBe(1);
    expect(persisted.length).toBe(1);
    models.observe("claude", [], {});
    expect(models.known()).toEqual(["agy"]);
  });

  test("한 세션이 같은 목록을 다시 알리면 받지 않는다 — 다른 목록을 내는 두 세션 사이를 오가지 않는다", () => {
    const { catalog: models, persisted, changes } = catalog();
    const values = () => models.models("claude").map((choice) => choice.value);
    const first = {};
    const second = {};
    models.observe("claude", [modelOption(["opus"])], first);
    models.observe("claude", [modelOption(["opus", "pinned"])], second);
    expect(changes()).toBe(2);
    models.observe("claude", [modelOption(["opus"])], first);
    models.observe("claude", [modelOption(["opus", "pinned"])], second);
    models.observe("claude", [modelOption(["opus"])], first);
    expect(values()).toEqual(["opus", "pinned"]);
    expect(changes()).toBe(2);
    expect(persisted.length).toBe(2);
    models.observe("claude", [modelOption(["opus", "sonnet"])], first);
    expect(values()).toEqual(["opus", "sonnet"]);
    expect(changes()).toBe(3);
  });

  test("바뀜을 들은 세션들이 제 목록을 다시 알려도 서로를 끝없이 부르지 않는다", () => {
    const sessions = [{ models: ["opus"] }, { models: ["opus", "pinned"] }];
    let rounds = 0;
    const models: ModelCatalog = new ModelCatalog({
      agents,
      probe: async () => undefined,
      changed: () => {
        rounds += 1;
        for (const session of sessions) models.observe("claude", [modelOption(session.models)], session);
      },
    });
    for (const session of sessions) models.observe("claude", [modelOption(session.models)], session);
    expect(rounds).toBe(2);
    expect(models.models("claude").map((choice) => choice.value)).toEqual(["opus", "pinned"]);
  });

  test("모르는 에이전트만 묻는다 — 겹친 요청은 한 번 돌고, 물은 지금 값이 기본 모델이다", async () => {
    const { catalog: models, probed } = catalog({
      restore: [{ agent: "claude", models: [{ value: "opus", name: "Opus" }], updatedAt: Date.now() }],
      probe: async () => ({ modes: [], configOptions: [modelOption(["gemini", "flash"], "flash")] }),
    });
    await Promise.all([models.refresh(), models.refresh()]);
    expect(probed).toEqual(["agy"]);
    expect(models.known()).toEqual(["claude", "agy"]);
    expect(models.defaultModel("agy")).toBe("flash");
    models.observe("agy", [modelOption(["gemini", "flash"], "gemini")], {});
    expect(models.defaultModel("agy")).toBe("flash");
  });

  test("묵은 값은 다시 묻고, 못 물은 에이전트의 지난 값은 남긴다", async () => {
    let now = 1_000;
    const { catalog: models, probed } = catalog({
      now: () => now,
      restore: [{ agent: "claude", models: [{ value: "opus", name: "Opus" }], updatedAt: 1_000 }],
      probe: async (agent) => {
        if (agent === "claude") throw new Error("로그인 전");
        return undefined;
      },
    });
    await models.refresh();
    expect(probed).toEqual(["agy"]);
    now += 25 * 3600 * 1000;
    await models.refresh();
    expect(probed).toEqual(["agy", "claude", "agy"]);
    expect(models.models("claude").map((choice) => choice.value)).toEqual(["opus"]);
    expect(models.known()).toEqual(["claude"]);
  });

  test("모델 값의 주인 — 둘이 같은 값을 내면 prefer 가, 없으면 정의한 차례의 앞이 이긴다", () => {
    const { catalog: models } = catalog();
    models.observe("claude", [modelOption(["opus", "shared"])], {});
    models.observe("agy", [modelOption(["gemini", "shared"])], {});
    expect(models.agentOf("gemini")).toBe("agy");
    expect(models.agentOf("shared")).toBe("claude");
    expect(models.agentOf("shared", "agy")).toBe("agy");
    expect(models.agentOf("gemini", "claude")).toBe("agy");
    expect(models.agentOf("없는-모델")).toBeUndefined();
  });
});
