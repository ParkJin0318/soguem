import { afterEach, describe, expect, test } from "bun:test";
import { DaemonServer } from "../../../server/app/server.ts";
import { DaemonClient } from "./daemon-client.ts";

const servers: DaemonServer[] = [];
const clients: DaemonClient[] = [];
afterEach(() => {
  for (const c of clients.splice(0)) c.close();
  for (const s of servers.splice(0)) s.stop();
});

function pair(intents: ConstructorParameters<typeof DaemonServer>[0]["intents"] = {}) {
  const server = new DaemonServer({ token: "t", intents });
  servers.push(server);
  const client = new DaemonClient();
  clients.push(client);
  client.connect({ port: server.port, token: "t" });
  return { server, client };
}

async function until(predicate: () => boolean, label = "condition") {
  const deadline = Date.now() + 2000;
  while (!predicate()) {
    if (Date.now() > deadline) throw new Error(`timeout: ${label}`);
    await Bun.sleep(10);
  }
}

describe("상태", () => {
  test("주제의 최신 값을 들고 있다가 구독자에게 알린다", async () => {
    const { server, client } = pair();
    let calls = 0;
    client.subscribe("tasks", () => calls++);
    server.publish("tasks", [1]);
    await until(() => client.state<unknown>("tasks") !== undefined);
    expect(client.state<unknown>("tasks")).toEqual([1]);
    expect(calls).toBeGreaterThan(0);
  });

  test("늦게 도착한 옛 rev 는 버린다", async () => {
    const { client } = pair();
    client.receive({ type: "state", topic: "x", rev: 5, value: "새 값" });
    client.receive({ type: "state", topic: "x", rev: 4, value: "옛 값" });
    expect(client.state<unknown>("x")).toBe("새 값");
  });

  test("다시 붙으면 rev 가 처음부터라도 서버 값을 받는다", async () => {
    const { client } = pair();
    client.receive({ type: "state", topic: "x", rev: 9, value: "옛 데몬" });
    client.resetRevisions();
    client.receive({ type: "state", topic: "x", rev: 1, value: "새 데몬" });
    expect(client.state<unknown>("x")).toBe("새 데몬");
  });

  test("구독을 풀면 더 알리지 않는다", async () => {
    const { client } = pair();
    let calls = 0;
    const off = client.subscribe("x", () => calls++);
    client.receive({ type: "state", topic: "x", rev: 1, value: 1 });
    off();
    client.receive({ type: "state", topic: "x", rev: 2, value: 2 });
    expect(calls).toBe(1);
  });

  test("사건은 보관하지 않고 듣는 쪽에만 넘긴다", async () => {
    const { server, client } = pair();
    const seen: unknown[] = [];
    client.onEvent("delta", (value) => seen.push(value));
    await until(() => client.status === "open");
    server.emit("delta", { text: "a" });
    await until(() => seen.length === 1);
    expect(client.state<unknown>("delta")).toBeUndefined();
  });
});

describe("접속", () => {
  test("같은 자리에 두 번 붙어도 소켓은 하나다 — 사건을 한 번만 넘긴다", async () => {
    const { server, client } = pair();
    client.connect({ port: server.port, token: "t" });
    const seen: unknown[] = [];
    client.onEvent("notification", (value) => seen.push(value));
    await until(() => client.status === "open");
    server.emit("notification", { title: "응답 완료" });
    await until(() => seen.length >= 1);
    await Bun.sleep(50);
    expect(seen).toHaveLength(1);
  });

  test("자리가 바뀌면 앞의 소켓을 닫고 새 자리의 사건만 받는다", async () => {
    const { server: first, client } = pair();
    await until(() => client.status === "open");
    const second = new DaemonServer({ token: "t", intents: {} });
    servers.push(second);
    client.connect({ port: second.port, token: "t" });
    const seen: unknown[] = [];
    client.onEvent("delta", (value) => seen.push(value));
    await until(() => client.status === "open");
    await Bun.sleep(50);
    first.emit("delta", "옛 데몬");
    second.emit("delta", "새 데몬");
    await until(() => seen.length >= 1);
    await Bun.sleep(50);
    expect(seen).toEqual(["새 데몬"]);
  });
});

describe("의도", () => {
  test("답이 오면 값으로 풀린다", async () => {
    const { client } = pair({ ping: async (args) => ({ echo: args }) });
    expect(await client.intent<unknown>("ping", { n: 1 })).toEqual({ echo: { n: 1 } });
  });

  test("실패한 의도는 데몬의 메시지로 던진다", async () => {
    const { client } = pair({ boom: async () => { throw new Error("실패했습니다"); } });
    await expect(client.intent<unknown>("boom", {})).rejects.toThrow("실패했습니다");
  });

  test("같은 키의 의도가 진행 중이면 둘째는 보내지 않고 같은 약속을 돌려준다", async () => {
    let runs = 0;
    const { client } = pair({ "card.approve": async () => { runs++; await Bun.sleep(50); return "ok"; } });
    const first = client.intent<unknown>("card.approve", { id: "c1" }, { key: "card:c1" });
    const second = client.intent<unknown>("card.approve", { id: "c1" }, { key: "card:c1" });
    expect(client.isPending("card:c1")).toBe(true);
    expect(await Promise.all([first, second])).toEqual(["ok", "ok"]);
    expect(runs).toBe(1);
    expect(client.isPending("card:c1")).toBe(false);
  });

  test("접속 전에 보낸 의도는 붙은 뒤에 나간다", async () => {
    const server = new DaemonServer({ token: "t", intents: { ping: async () => "pong" } });
    servers.push(server);
    const client = new DaemonClient();
    clients.push(client);
    const reply = client.intent<unknown>("ping", {});
    client.connect({ port: server.port, token: "t" });
    expect(await reply).toBe("pong");
  });

  test("끊겼다 붙으면 답을 못 받은 의도를 같은 id 로 다시 보낸다 — 실행은 한 번이다", async () => {
    let runs = 0;
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const { client } = pair({ slow: async () => { runs++; await gate; return runs; } });
    const reply = client.intent<unknown>("slow", {});
    await until(() => runs === 1, "첫 실행");
    client.dropConnection();
    await until(() => client.status === "open", "재접속");
    release();
    expect(await reply).toBe(1);
    expect(runs).toBe(1);
  });
});
