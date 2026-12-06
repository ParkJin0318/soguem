import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { z } from "zod";
import type { CoreServices } from "../../../app/assembly.ts";
import { AppHost, type AppModule, type HostServer } from "../host.ts";
import type { AppStateValue } from "../../../../shared/protocol/app.ts";
import { DaemonServer } from "../../../app/server.ts";
import type { IntentHandler, ServerMessage } from "../../../../shared/protocol/daemon.ts";
import { INTEGRATION_SETTINGS_ID, integrationSettingsSchema, newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { LocalStore } from "../../data/local-store.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  emitted: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();

  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value: structuredClone(value) });
  }

  emit(topic: string, value: unknown): void {
    this.emitted.push({ topic, value });
  }

  registerIntent(name: string, handler: IntentHandler): void {
    if (this.intents.has(name)) throw new Error(`dup ${name}`);
    this.intents.set(name, handler);
  }

  last<T>(topic: string): T | undefined {
    return this.published.findLast((entry) => entry.topic === topic)?.value as T | undefined;
  }

  count(topic: string): number {
    return this.published.filter((entry) => entry.topic === topic).length;
  }
}

let assembleCalls = 0;
function fakeServices(overrides: Partial<CoreServices> = {}): CoreServices {
  return {
    packsRoot: "/packs", sources: [], meetingNotices: [],
    router: { handle: async () => true },
    ...overrides,
  } as unknown as CoreServices;
}

function make(options: { services?: () => CoreServices; store?: LocalStore } = {}) {
  const server = new FakeServer();
  const store = options.store ?? LocalStore.temporary();
  const host = new AppHost({
    server, store,
    assemble: () => { assembleCalls += 1; return (options.services ?? fakeServices)(); },
    defaultSettings: () => newIntegrationSettings({ soguemRepoPath: "/default" }),
  });
  return { server, store, host };
}

const hosts: AppHost[] = [];
afterEach(async () => {
  assembleCalls = 0;
  for (const host of hosts.splice(0)) await host.shutdown();
});

describe("publish — 값이 같으면 발행하지 않는다", () => {
  test("직전 값과 직렬화가 같으면 보내지 않고, 달라지면 보낸다", () => {
    const { host, server } = make();
    host.publish("x", { a: 1, list: [1, 2] });
    host.publish("x", { a: 1, list: [1, 2] });
    expect(server.count("x")).toBe(1);
    host.publish("x", { a: 2, list: [1, 2] });
    expect(server.count("x")).toBe(2);
    host.publish("x", { a: 1, list: [1, 2] });
    expect(server.count("x")).toBe(3);
  });

  test("주제마다 따로 비교한다", () => {
    const { host, server } = make();
    host.publish("x", 1);
    host.publish("y", 1);
    expect(server.published.map((entry) => entry.topic)).toEqual(["x", "y"]);
  });

  test("emit 은 비교 없이 매번 보낸다", () => {
    const { host, server } = make();
    host.emit("tick", 1);
    host.emit("tick", 1);
    expect(server.emitted.length).toBe(2);
  });
});

describe("intent — 인자 검증", () => {
  test("스키마를 통과한 인자만 핸들러에 닿는다", async () => {
    const { host, server } = make();
    const seen: number[] = [];
    host.intent("t.add", z.object({ n: z.number() }), ({ n }) => { seen.push(n); return n + 1; });
    expect(await server.intents.get("t.add")!({ n: 2 })).toBe(3);
    expect(seen).toEqual([2]);
  });

  test("검증 실패는 핸들러를 부르지 않고 던진다 — 서버가 오류 답으로 바꾼다", async () => {
    const { host, server } = make();
    let called = false;
    host.intent("t.add", z.object({ n: z.number() }), () => { called = true; });
    await expect(server.intents.get("t.add")!({ n: "둘" })).rejects.toThrow("잘못된 인자입니다 (t.add): n");
    await expect(server.intents.get("t.add")!(undefined)).rejects.toThrow("잘못된 인자입니다 (t.add)");
    expect(called).toBe(false);
  });

  test("같은 이름을 두 번 등록하면 던진다", () => {
    const { host } = make();
    host.intent("t.dup", z.unknown(), () => {});
    expect(() => host.intent("t.dup", z.unknown(), () => {})).toThrow("t.dup");
  });

  test("실제 서버에서는 검증 실패가 reply 오류로 돌아간다", async () => {
    const server = new DaemonServer({ token: "secret", intents: {} });
    try {
      const host = new AppHost({ server, store: LocalStore.temporary(), assemble: () => fakeServices() });
      host.intent("t.add", z.object({ n: z.number() }), ({ n }) => n + 1);
      const ws = new WebSocket(`ws://127.0.0.1:${server.port}/?token=secret`);
      const replies: ServerMessage[] = [];
      await new Promise<void>((resolve, reject) => { ws.onopen = () => resolve(); ws.onerror = () => reject(new Error("ws")); });
      const done = new Promise<void>((resolve) => {
        ws.onmessage = (event) => {
          const message = JSON.parse(String(event.data)) as ServerMessage;
          if (message.type !== "reply") return;
          replies.push(message);
          if (replies.length === 2) resolve();
        };
      });
      ws.send(JSON.stringify({ type: "intent", id: "1", name: "t.add", args: { n: "x" } }));
      ws.send(JSON.stringify({ type: "intent", id: "2", name: "t.add", args: { n: 1 } }));
      await done;
      ws.close();
      const byID = Object.fromEntries(replies.map((reply) => [reply.type === "reply" ? reply.id : "", reply]));
      expect(byID["1"]).toMatchObject({ ok: false });
      expect(String((byID["1"] as { error: string }).error)).toContain("잘못된 인자입니다 (t.add)");
      expect(byID["2"]).toEqual({ type: "reply", id: "2", ok: true, value: 2 });
    } finally {
      server.stop();
    }
  });
});

describe("모듈", () => {
  test("이름으로 찾고 같은 이름은 두 번 꽂지 못한다", () => {
    const { host } = make();
    const module: AppModule = { name: "work" };
    host.use(module);
    expect(host.module("work")).toBe(module);
    expect(host.module("없음")).toBeUndefined();
    expect(() => host.use({ name: "work" })).toThrow("work");
  });
});

describe("bootstrap — 순서", () => {
  test("조립 → 전 모듈 assembled → 전 모듈 bootstrapped → reload 순이다", async () => {
    const { host, server } = make();
    hosts.push(host);
    const log: string[] = [];
    const module = (name: string): AppModule => ({
      name,
      assembled: (services) => { log.push(`${name}.assembled:${services.packsRoot === "/packs" ? "ok" : "x"}`); },
      bootstrapped: () => { log.push(`${name}.bootstrapped:${host.services === undefined ? "no-services" : "services"}`); },
      reload: () => { log.push(`${name}.reload`); },
    });
    host.use(module("a"));
    host.use(module("b"));
    expect(host.services).toBeUndefined();

    await host.bootstrap();

    expect(log).toEqual([
      "a.assembled:ok", "b.assembled:ok",
      "a.bootstrapped:services", "b.bootstrapped:services",
      "a.reload", "b.reload",
    ]);
    expect(assembleCalls).toBe(1);
    expect(server.last<AppStateValue>("app")).toMatchObject({ bootstrapped: true, meetingNotices: [] });
  });

  test("저장된 설정이 없으면 기본값으로 조립하되 저장하지는 않는다", async () => {
    const { host, server, store } = make();
    hosts.push(host);
    await host.bootstrap();
    expect(host.settings.soguemRepoPath).toBe("/default");
    expect(server.last<{ soguemRepoPath: string }>("settings")?.soguemRepoPath).toBe("/default");
    expect(store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)).toBeNull();
  });

  test("저장된 설정이 있으면 그것으로 조립한다", async () => {
    const store = LocalStore.temporary();
    store.upsert("setting", newIntegrationSettings({ soguemRepoPath: "/saved" }));
    const { host } = make({ store });
    hosts.push(host);
    await host.bootstrap();
    expect(host.settings.soguemRepoPath).toBe("/saved");
  });

  test("두 번 불러도 한 번만 조립한다", async () => {
    const { host } = make();
    hosts.push(host);
    await Promise.all([host.bootstrap(), host.bootstrap()]);
    await host.bootstrap();
    expect(assembleCalls).toBe(1);
  });

  test("조립이 던지면 error 를 발행하고 다시 시도할 수 있다", async () => {
    let fail = true;
    const { host, server } = make({ services: () => { if (fail) throw new Error("깨졌습니다"); return fakeServices(); } });
    hosts.push(host);
    await host.bootstrap();
    expect(server.last<AppStateValue>("app")).toMatchObject({ bootstrapped: false, meetingNotices: [], error: "초기화 실패: 깨졌습니다" });
    fail = false;
    await host.bootstrap();
    expect(server.last<AppStateValue>("app")).toMatchObject({ bootstrapped: true, meetingNotices: [] });
  });

  test("안내 문구는 조립 결과에서 그대로 올린다", async () => {
    const { host, server } = make({ services: () => fakeServices({ vaultNotice: "vault 안내", meetingNotices: ["전사 미설치"] }) });
    hosts.push(host);
    await host.bootstrap();
    expect(server.last<AppStateValue>("app")).toMatchObject({
      bootstrapped: true, vaultNotice: "vault 안내", meetingNotices: ["전사 미설치"],
    });
  });

  test("재조립은 조립을 다시 부르고 모듈의 assembled 를 다시 돈다", async () => {
    const { host } = make();
    hosts.push(host);
    let assembledCalls = 0;
    host.use({ name: "a", assembled: () => { assembledCalls += 1; } });
    await host.bootstrap();
    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/next" }));
    expect(assembleCalls).toBe(2);
    expect(assembledCalls).toBe(2);
  });
});

describe("reload — 합치기", () => {
  test("순서대로 돌고, 도는 중에 겹친 호출들은 끝난 뒤 한 번으로 합쳐지며 그 완료까지 기다린다", async () => {
    const { host } = make();
    hosts.push(host);
    const log: string[] = [];
    let release: (() => void) | undefined;
    let blocking = false;
    host.use({
      name: "a",
      reload: async () => {
        log.push("a:start");
        if (blocking) await new Promise<void>((resolve) => { release = resolve; });
        log.push("a:end");
      },
    });
    host.use({ name: "b", reload: () => { log.push("b"); } });
    await host.bootstrap();
    expect(log).toEqual(["a:start", "a:end", "b"]);
    log.length = 0;

    blocking = true;
    const first = host.reload();
    await Bun.sleep(0);
    let secondDone = false;
    let thirdDone = false;
    const second = host.reload().then(() => { secondDone = true; });
    const third = host.reload().then(() => { thirdDone = true; });
    expect(log).toEqual(["a:start"]);

    release!();
    await first;
    expect(secondDone).toBe(false);
    await Bun.sleep(0);
    expect(log).toEqual(["a:start", "a:end", "b", "a:start"]);
    blocking = false;
    release!();
    await Promise.all([second, third]);
    expect(thirdDone).toBe(true);
    expect(log).toEqual(["a:start", "a:end", "b", "a:start", "a:end", "b"]);

    await host.reload();
    expect(log.filter((entry) => entry === "b").length).toBe(3);
  });

  test("한 모듈이 던져도 나머지 모듈은 돈다", async () => {
    const { host } = make();
    hosts.push(host);
    const log: string[] = [];
    host.use({ name: "a", reload: () => { throw new Error("a 실패"); } });
    host.use({ name: "b", reload: () => { log.push("b"); } });
    await host.bootstrap();
    expect(log).toEqual(["b"]);
  });

  test("조립 전에는 모듈을 돌리지 않는다", async () => {
    const { host, server } = make();
    let runs = 0;
    host.use({ name: "a", reload: () => { runs += 1; } });
    await host.reload();
    expect(runs).toBe(0);
    expect(server.last<AppStateValue>("app")).toMatchObject({ bootstrapped: false, meetingNotices: [] });
  });
});

describe("saveSettings", () => {
  test("저장 → 재조립 → 전 모듈 assembled → reload", async () => {
    const { host, server, store } = make();
    hosts.push(host);
    const log: string[] = [];
    host.use({ name: "a", assembled: () => { log.push("assembled"); }, reload: () => { log.push("reload"); } });
    await host.bootstrap();
    log.length = 0;

    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/next" }));

    expect(store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)?.soguemRepoPath).toBe("/next");
    expect(host.settings.soguemRepoPath).toBe("/next");
    expect(log).toEqual(["assembled", "reload"]);
    expect(assembleCalls).toBe(2);
    expect(server.last<{ soguemRepoPath: string }>("settings")?.soguemRepoPath).toBe("/next");
  });

  test("재조립을 막는 조건이 참이면 저장과 reload 만 한다 — 녹음 중", async () => {
    const { host, store } = make();
    hosts.push(host);
    const log: string[] = [];
    let recording = true;
    host.use({ name: "a", assembled: () => { log.push("assembled"); }, reload: () => { log.push("reload"); } });
    host.blockReassembly(() => false);
    host.blockReassembly(() => recording);
    await host.bootstrap();
    log.length = 0;

    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/while-recording" }));
    expect(assembleCalls).toBe(1);
    expect(log).toEqual(["reload"]);
    expect(store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)?.soguemRepoPath).toBe("/while-recording");
    expect(host.settings.soguemRepoPath).toBe("/while-recording");

    recording = false;
    await host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/after" }));
    expect(assembleCalls).toBe(2);
    expect(log).toEqual(["reload", "assembled", "reload"]);
  });

  test("settings.save 의도는 검증된 설정을 저장하고 스냅샷을 다시 뜬다", async () => {
    const { host, server, store } = make();
    hosts.push(host);
    let reloads = 0;
    host.use({ name: "a", reload: () => { reloads += 1; } });
    await host.bootstrap();
    expect(reloads).toBe(1);

    await server.intents.get("settings.save")!({ settings: { ...newIntegrationSettings(), soguemRepoPath: "/via-intent" } });
    expect(store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)?.soguemRepoPath).toBe("/via-intent");
    expect(reloads).toBe(2);

    await expect(server.intents.get("settings.save")!({ settings: { soguemRepoPath: 1 } })).rejects.toThrow("잘못된 인자입니다 (settings.save)");
    await expect(server.intents.get("settings.save")!({})).rejects.toThrow("잘못된 인자입니다 (settings.save)");
  });
});

describe("수명", () => {
  let dir: string;
  beforeAll(() => { dir = mkdtempSync(join(tmpdir(), "inv-host-")); });
  afterAll(() => { rmSync(dir, { recursive: true, force: true }); });

  test("앱 수명 소유물은 재조립에도 같은 인스턴스다", async () => {
    const { host } = make({ store: LocalStore.temporary() });
    const { clients, notifier } = host;
    await host.bootstrap();
    await host.saveSettings(newIntegrationSettings());
    expect(host.clients).toBe(clients);
    expect(host.notifier).toBe(notifier);
    await host.shutdown();
  });

  test("shutdown 은 모듈을 역순으로 내리고 한 번만 돈다", async () => {
    const { host } = make();
    const log: string[] = [];
    host.use({ name: "a", shutdown: () => { log.push("a"); } });
    host.use({ name: "b", shutdown: () => { log.push("b"); } });
    await host.bootstrap();
    await host.shutdown();
    await host.shutdown();
    expect(log).toEqual(["b", "a"]);
  });

  test("알림은 notification 사건으로 나가고 스냅샷을 다시 뜬다", async () => {
    const { host, server } = make();
    hosts.push(host);
    let reloads = 0;
    host.use({ name: "a", reload: () => { reloads += 1; } });
    await host.bootstrap();
    await host.notifier.notice("알림입니다.");
    await host.reload();
    expect(server.emitted).toEqual([{ topic: "notification", value: { kind: "notice", title: "실행 알림", body: "알림입니다." } }]);
    expect(reloads).toBeGreaterThanOrEqual(2);
  });
});
