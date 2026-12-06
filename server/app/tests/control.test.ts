import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, statSync } from "node:fs";
import { connect, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseControlLine, type ControlMessage, type ControlRequest } from "../../../shared/protocol/server.ts";
import { ClientRegistry, NoClientError } from "../../core/host/clients.ts";
import { ControlServer } from "../control.ts";
import { HelperRecorder, clientHelper } from "../../feature/meetings/native/audio-helper.ts";

const cleanups: (() => void)[] = [];
afterEach(() => { for (const run of cleanups.splice(0)) run(); });

async function serve(options: { refuse?: string; quitting?: () => Promise<void>; restart?: () => string | undefined } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "inv-control-"));
  const clients = new ClientRegistry();
  const server = new ControlServer({
    path: join(dir, "server.sock"),
    verifier: { verify: async () => options.refuse },
    clients,
    endpoint: () => ({ port: 4321, token: "secret" }),
    build: "abc",
    quitting: options.quitting ?? (async () => {}),
    restart: options.restart ?? (() => undefined),
    pidOf: () => 777,
  });
  await server.listen();
  cleanups.push(() => { server.close(); rmSync(dir, { recursive: true, force: true }); });
  return { path: join(dir, "server.sock"), clients };
}

async function app(path: string) {
  const socket: Socket = connect(path);
  const received: ControlMessage[] = [];
  let buffer = "";
  socket.setEncoding("utf8");
  socket.on("data", (chunk: string) => {
    buffer += chunk;
    let newline: number;
    while ((newline = buffer.indexOf("\n")) >= 0) {
      const message = parseControlLine<ControlMessage>(buffer.slice(0, newline));
      buffer = buffer.slice(newline + 1);
      if (message !== undefined) received.push(message);
    }
  });
  await new Promise<void>((resolve) => socket.once("connect", () => resolve()));
  cleanups.push(() => socket.destroy());
  const next = async (event: ControlMessage["event"]) => {
    for (let i = 0; i < 100; i++) {
      const found = received.find((message) => message.event === event);
      if (found !== undefined) {
        received.splice(received.indexOf(found), 1);
        return found;
      }
      await Bun.sleep(10);
    }
    throw new Error(`${event} 가 오지 않았습니다`);
  };
  return { socket, next, send: (request: ControlRequest) => socket.write(`${JSON.stringify(request)}\n`) };
}

describe("제어 소켓", () => {
  test("확인된 앱만 붙고 화면 접속 정보를 받는다 — 붙은 동안 앱이 있다고 친다", async () => {
    const { path, clients } = await serve();
    expect(statSync(path).mode & 0o777).toBe(0o600);
    const shell = await app(path);
    shell.send({ op: "hello" });
    expect(await shell.next("welcome")).toEqual({ event: "welcome", port: 4321, token: "secret", pid: process.pid, build: "abc" });
    expect(clients.attended).toBe(1);
    expect(clients.current()?.pid).toBe(777);
    shell.socket.destroy();
    for (let i = 0; i < 50 && clients.attended > 0; i++) await Bun.sleep(10);
    expect(clients.attended).toBe(0);
  });

  test("확인에 실패하면 까닭만 주고 끊는다", async () => {
    const { path, clients } = await serve({ refuse: "soguem 앱이 아닌 프로세스입니다" });
    const shell = await app(path);
    shell.send({ op: "hello" });
    expect(await shell.next("refused")).toEqual({ event: "refused", reason: "soguem 앱이 아닌 프로세스입니다" });
    expect(clients.attended).toBe(0);
  });

  test("녹음 헬퍼는 붙은 앱이 띄우고 stdout·종료를 돌려준다", async () => {
    const { path, clients } = await serve();
    const shell = await app(path);
    shell.send({ op: "hello" });
    await shell.next("welcome");
    const recorder = new HelperRecorder({ spawn: clientHelper(clients), recordingsDirectory: "/rec" });
    const starting = recorder.start("m1");
    const spawned = await shell.next("helper.spawn");
    if (spawned.event !== "helper.spawn") throw new Error();
    expect(spawned.args).toEqual(["record", "/rec", "m1"]);
    shell.send({ op: "helper.stdout", id: spawned.id, data: '{"event":"star' });
    shell.send({ op: "helper.stdout", id: spawned.id, data: 'ted"}\n' });
    await starting;
    const stopping = recorder.stop();
    expect(await shell.next("helper.stdin")).toEqual({ event: "helper.stdin", id: spawned.id, data: "stop\n" });
    shell.send({ op: "helper.stdout", id: spawned.id, data: '{"event":"stopped","system":"/rec/s.m4a","micStartOffset":0.5}\n' });
    shell.send({ op: "helper.exit", id: spawned.id, code: 0 });
    expect(await stopping).toMatchObject({ systemAudioPath: "/rec/s.m4a", micStartOffset: 0.5 });
  });

  test("앱이 없으면 녹음을 시작하지 못한다 — 까닭은 앱을 열라는 말이다", async () => {
    const recorder = new HelperRecorder({ spawn: clientHelper(new ClientRegistry()), recordingsDirectory: "/rec" });
    await expect(recorder.start("m1")).rejects.toBeInstanceOf(NoClientError);
  });

  test("앱이 끝난다고 알리면 서버가 매듭지은 뒤 답한다", async () => {
    let quit = false;
    const { path } = await serve({ quitting: async () => { await Bun.sleep(30); quit = true; } });
    const shell = await app(path);
    shell.send({ op: "quitting" });
    shell.send({ op: "hello" });
    await shell.next("welcome");
    shell.send({ op: "quitting" });
    await shell.next("quit-ready");
    expect(quit).toBe(true);
  });
});

describe("붙은 앱", () => {
  test("앱이 없을 때 미룬 일은 붙을 때 한 번 돈다", () => {
    const clients = new ClientRegistry();
    const ran: string[] = [];
    clients.whenAttended(() => ran.push("a"));
    expect(ran).toEqual([]);
    const client = { pid: 1, spawnHelper: () => { throw new Error(); } };
    clients.attach(client);
    expect(ran).toEqual(["a"]);
    clients.whenAttended(() => ran.push("b"));
    expect(ran).toEqual(["a", "b"]);
    clients.detach(client);
    clients.attach(client);
    expect(ran).toEqual(["a", "b"]);
  });
});
