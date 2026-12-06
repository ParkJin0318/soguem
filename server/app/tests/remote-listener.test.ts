import { afterEach, describe, expect, test } from "bun:test";
import { DaemonServer } from "../server.ts";
import type { RemoteListener, RemoteListenerOptions, ServerMessage } from "../../../shared/protocol/daemon.ts";

const servers: DaemonServer[] = [];
const listeners: RemoteListener[] = [];
afterEach(() => {
  for (const listener of listeners.splice(0)) listener.stop();
  for (const server of servers.splice(0)) server.stop();
});

function start(intents: ConstructorParameters<typeof DaemonServer>[0]["intents"] = {}, options: Partial<RemoteListenerOptions> = {}) {
  const server = new DaemonServer({ token: "secret", intents });
  servers.push(server);
  const listener = server.openRemote({
    port: 0,
    socketPath: "/api/stream",
    admit: () => undefined,
    allowsTopic: (topic) => topic.startsWith("session"),
    allowsIntent: (name) => name.startsWith("session."),
    serve: () => new Response("pwa"),
    ...options,
  });
  listeners.push(listener);
  return { server, listener };
}

async function connect(url: string) {
  const ws = new WebSocket(url);
  const received: ServerMessage[] = [];
  const waiters: (() => void)[] = [];
  ws.onmessage = (event) => {
    received.push(JSON.parse(String(event.data)));
    for (const wake of waiters.splice(0)) wake();
  };
  await new Promise<void>((resolve, reject) => {
    ws.onopen = () => resolve();
    ws.onerror = () => reject(new Error("connect failed"));
  });
  const waitFor = async (predicate: (all: ServerMessage[]) => boolean) => {
    const deadline = Date.now() + 2000;
    while (!predicate(received)) {
      if (Date.now() > deadline) throw new Error(`timeout: ${JSON.stringify(received)}`);
      await new Promise<void>((wake) => { waiters.push(wake); setTimeout(wake, 50); });
    }
  };
  return { ws, received, waitFor, send: (message: unknown) => ws.send(JSON.stringify(message)) };
}

const topics = (messages: ServerMessage[]) => messages.flatMap((message) => ("topic" in message ? [message.topic] : []));

describe("폰 리스너", () => {
  test("토큰 없이 붙고 고른 주제만 받는다 — 붙을 때의 최신 값도, 그 뒤의 발행도", async () => {
    const { server, listener } = start();
    server.publish("session:a", { title: "a" });
    server.publish("settings", { secret: "ics" });
    const phone = await connect(`ws://127.0.0.1:${listener.port}/api/stream`);
    server.publish("sessions.list", [1]);
    server.emit("session.items:a", { seq: 1 });
    server.emit("notification", { title: "x" });
    await phone.waitFor((all) => topics(all).includes("session.items:a"));
    expect(topics(phone.received)).toEqual(["session:a", "sessions.list", "session.items:a"]);
    phone.ws.close();
  });

  test("고르지 않은 의도는 실행하지 않고 오류로 답한다", async () => {
    let saved = 0;
    const { listener } = start({ "settings.save": async () => { saved += 1; return null; } });
    const phone = await connect(`ws://127.0.0.1:${listener.port}/api/stream`);
    phone.send({ type: "intent", id: "1", name: "settings.save", args: {} });
    await phone.waitFor((all) => all.some((message) => message.type === "reply"));
    expect(phone.received.find((message) => message.type === "reply")).toMatchObject({ id: "1", ok: false });
    expect(saved).toBe(0);
    phone.ws.close();
  });

  test("고른 의도는 화면과 같은 핸들러로 돌고, 같은 id 라도 화면의 답과 섞이지 않는다", async () => {
    let calls = 0;
    const { server, listener } = start({ "session.ping": async () => { calls += 1; return calls; } });
    const screen = await connect(`ws://127.0.0.1:${server.port}/?token=secret`);
    const phone = await connect(`ws://127.0.0.1:${listener.port}/api/stream`);
    screen.send({ type: "intent", id: "same", name: "session.ping", args: {} });
    await screen.waitFor((all) => all.some((message) => message.type === "reply"));
    phone.send({ type: "intent", id: "same", name: "session.ping", args: {} });
    await phone.waitFor((all) => all.some((message) => message.type === "reply"));
    expect(screen.received.find((message) => message.type === "reply")).toMatchObject({ id: "same", ok: true, value: 1 });
    expect(phone.received.find((message) => message.type === "reply")).toMatchObject({ id: "same", ok: true, value: 2 });
    screen.ws.close();
    phone.ws.close();
  });

  test("admit 이 막으면 그 답을 돌려주고 업그레이드하지 않는다", async () => {
    const { listener } = start({}, { admit: () => new Response("no", { status: 403 }) });
    const response = await fetch(`http://127.0.0.1:${listener.port}/api/stream`);
    expect(response.status).toBe(403);
  });

  test("소켓 밖의 길은 serve 가 답한다", async () => {
    const { listener } = start();
    const response = await fetch(`http://127.0.0.1:${listener.port}/index.html`);
    expect(await response.text()).toBe("pwa");
  });

  test("닫으면 포트를 놓아 같은 포트로 다시 열 수 있다", async () => {
    const { server, listener } = start();
    const port = listener.port;
    listener.stop();
    const again = server.openRemote({
      port, socketPath: "/api/stream", admit: () => undefined, allowsTopic: () => true, allowsIntent: () => true, serve: () => new Response("again"),
    });
    listeners.push(again);
    expect(await (await fetch(`http://127.0.0.1:${port}/`)).text()).toBe("again");
  });

  test("포트를 다른 리스너가 쥐고 있으면 던진다", () => {
    const { server, listener } = start();
    expect(() => server.openRemote({
      port: listener.port, socketPath: "/api/stream", admit: () => undefined, allowsTopic: () => true, allowsIntent: () => true, serve: () => new Response(""),
    })).toThrow();
  });
});
