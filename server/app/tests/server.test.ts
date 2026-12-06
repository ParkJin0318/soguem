import { afterEach, describe, expect, test } from "bun:test";
import { connect as connectTCP } from "node:net";
import { DaemonServer } from "../server.ts";
import { CLI_CALL_HEADERS, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE, type CliCall, type ServerMessage } from "../../../shared/protocol/daemon.ts";
import { AuthError, DryRunAbort } from "../../../shared/protocol/cli-errors.ts";

const servers: DaemonServer[] = [];
const start = (handlers: ConstructorParameters<typeof DaemonServer>[0]["intents"] = {}) => {
  const server = new DaemonServer({ token: "secret", intents: handlers });
  servers.push(server);
  return server;
};
afterEach(() => { for (const s of servers.splice(0)) s.stop(); });

async function connect(server: DaemonServer, token = "secret") {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/?token=${token}`);
  const received: ServerMessage[] = [];
  const waiters: (() => void)[] = [];
  ws.onmessage = (e) => { received.push(JSON.parse(String(e.data))); for (const w of waiters.splice(0)) w(); };
  await new Promise<void>((resolve, reject) => {
    ws.onopen = () => resolve();
    ws.onerror = () => reject(new Error("connect failed"));
  });
  const waitFor = async (predicate: (all: ServerMessage[]) => boolean) => {
    const deadline = Date.now() + 2000;
    while (!predicate(received)) {
      if (Date.now() > deadline) throw new Error(`timeout: ${JSON.stringify(received)}`);
      await new Promise<void>((r) => { waiters.push(r); setTimeout(r, 50); });
    }
  };
  return { ws, received, waitFor, send: (m: unknown) => ws.send(JSON.stringify(m)) };
}

describe("접속 인증", () => {
  test("토큰이 틀리면 401 이고 업그레이드하지 않는다", async () => {
    const server = start();
    const res = await fetch(`http://127.0.0.1:${server.port}/?token=wrong`);
    expect(res.status).toBe(401);
  });

  test("토큰이 없으면 401", async () => {
    const server = start();
    const res = await fetch(`http://127.0.0.1:${server.port}/`);
    expect(res.status).toBe(401);
  });

  test("토큰이 맞으면 붙는다", async () => {
    const server = start();
    const client = await connect(server);
    expect(client.ws.readyState).toBe(WebSocket.OPEN);
    client.ws.close();
  });
});

describe("상태 발행", () => {
  test("접속하면 지금까지 발행된 주제의 최신 값을 받는다", async () => {
    const server = start();
    server.publish("tasks", [1]);
    server.publish("tasks", [1, 2]);
    server.publish("cards", []);
    const client = await connect(server);
    await client.waitFor((all) => all.filter((m) => m.type === "state").length === 2);
    const tasks = client.received.find((m) => m.type === "state" && m.topic === "tasks");
    expect(tasks).toMatchObject({ type: "state", topic: "tasks", value: [1, 2] });
    client.ws.close();
  });

  test("접속 뒤의 발행은 붙어 있는 클라이언트 전부에 간다", async () => {
    const server = start();
    const a = await connect(server);
    const b = await connect(server);
    server.publish("tasks", ["x"]);
    await a.waitFor((all) => all.some((m) => m.type === "state"));
    await b.waitFor((all) => all.some((m) => m.type === "state"));
    a.ws.close(); b.ws.close();
  });

  test("rev 는 주제마다 발행할 때 오른다", async () => {
    const server = start();
    const client = await connect(server);
    server.publish("tasks", 1);
    server.publish("tasks", 2);
    await client.waitFor((all) => all.length === 2);
    const revs = client.received.map((m) => (m.type === "state" ? m.rev : -1));
    expect(revs[1]).toBeGreaterThan(revs[0]!);
    client.ws.close();
  });

  test("emit 은 흘려보내기만 하고 새 접속에 다시 주지 않는다", async () => {
    const server = start();
    const early = await connect(server);
    server.emit("session.delta", { text: "a" });
    await early.waitFor((all) => all.some((m) => m.type === "event"));
    const late = await connect(server);
    server.publish("tasks", []);
    await late.waitFor((all) => all.some((m) => m.type === "state"));
    expect(late.received.some((m) => m.type === "event")).toBe(false);
    early.ws.close(); late.ws.close();
  });
});

async function slowClient(server: DaemonServer) {
  const socket = connectTCP(server.port, "127.0.0.1");
  let buffer = Buffer.alloc(0);
  let upgraded = false;
  const received: ServerMessage[] = [];
  socket.on("data", (chunk: Buffer) => {
    buffer = Buffer.concat([buffer, chunk]);
    if (!upgraded) {
      const end = buffer.indexOf("\r\n\r\n");
      if (end < 0) return;
      upgraded = true;
      buffer = buffer.subarray(end + 4);
    }
    for (;;) {
      if (buffer.length < 2) return;
      let length = buffer[1]! & 0x7f;
      let offset = 2;
      if (length === 126) { if (buffer.length < 4) return; length = buffer.readUInt16BE(2); offset = 4; }
      else if (length === 127) { if (buffer.length < 10) return; length = Number(buffer.readBigUInt64BE(2)); offset = 10; }
      if (buffer.length < offset + length) return;
      if ((buffer[0]! & 0x0f) === 1) received.push(JSON.parse(buffer.subarray(offset, offset + length).toString("utf8")));
      buffer = buffer.subarray(offset + length);
    }
  });
  socket.write(`GET /?token=secret HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n`
    + "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n");
  const deadline = Date.now() + 2000;
  while (!upgraded) {
    if (Date.now() > deadline) throw new Error("upgrade timeout");
    await Bun.sleep(10);
  }
  const send = (message: unknown): void => {
    const body = Buffer.from(JSON.stringify(message));
    if (body.length >= 126) throw new Error("짧은 메시지만 보낸다");
    socket.write(Buffer.concat([Buffer.from([0x81, 0x80 | body.length, 0, 0, 0, 0]), body]));
  };
  const waitFor = async (predicate: (all: ServerMessage[]) => boolean): Promise<void> => {
    const until = Date.now() + 3000;
    while (!predicate(received)) {
      if (Date.now() > until) throw new Error(`timeout: 받은 것 ${received.length}건`);
      await Bun.sleep(20);
    }
  };
  return { received, send, waitFor, pause: () => socket.pause(), resume: () => socket.resume(), close: () => socket.destroy() };
}

describe("밀린 접속", () => {
  const flood = (server: DaemonServer): void => {
    const filler = "x".repeat(30_000);
    for (let index = 0; index < 400; index += 1) server.publish(`filler.${index % 8}`, `${index}${filler}`);
  };
  const lastState = (all: ServerMessage[], topic: string): unknown =>
    all.filter((m): m is Extract<ServerMessage, { type: "state" }> => m.type === "state" && m.topic === topic).at(-1)?.value;

  test("한도를 넘겨 버린 주제는 밀린 것이 다 나가면 최신 값으로 다시 온다", async () => {
    const server = new DaemonServer({ token: "secret", intents: {}, backpressureLimit: 64 * 1024 });
    servers.push(server);
    const client = await slowClient(server);
    server.publish("session:a", { phase: "working" });
    await client.waitFor((all) => lastState(all, "session:a") !== undefined);
    client.pause();
    flood(server);
    server.publish("session:a", { phase: "ready" });
    client.resume();
    await client.waitFor((all) => (lastState(all, "session:a") as { phase?: string } | undefined)?.phase === "ready");
    expect(lastState(client.received, "filler.7")).toStartWith("399");
    client.close();
  });

  test("밀리는 사이 버린 의도의 답도 다시 보낸다", async () => {
    const server = new DaemonServer({ token: "secret", intents: { "task.ping": async () => "pong" }, backpressureLimit: 64 * 1024 });
    servers.push(server);
    const client = await slowClient(server);
    client.pause();
    flood(server);
    client.send({ type: "intent", id: "i-lag", name: "task.ping", args: null });
    await Bun.sleep(100);
    client.resume();
    await client.waitFor((all) => all.some((m) => m.type === "reply" && m.id === "i-lag"));
    expect(client.received.find((m) => m.type === "reply" && m.id === "i-lag")).toMatchObject({ ok: true, value: "pong" });
    client.close();
  });
});

describe("의도", () => {
  test("핸들러의 반환값을 reply 로 돌려준다", async () => {
    const server = start({ "task.rename": async (args) => ({ renamed: (args as { title: string }).title }) });
    const client = await connect(server);
    client.send({ type: "intent", id: "i1", name: "task.rename", args: { title: "새 제목" } });
    await client.waitFor((all) => all.some((m) => m.type === "reply"));
    expect(client.received.find((m) => m.type === "reply")).toEqual({ type: "reply", id: "i1", ok: true, value: { renamed: "새 제목" } });
    client.ws.close();
  });

  test("같은 id 의 의도는 한 번만 실행하고 같은 답을 돌려준다", async () => {
    let runs = 0;
    const server = start({ "card.approve": async () => { runs++; await Bun.sleep(30); return runs; } });
    const client = await connect(server);
    client.send({ type: "intent", id: "dup", name: "card.approve", args: {} });
    client.send({ type: "intent", id: "dup", name: "card.approve", args: {} });
    await client.waitFor((all) => all.filter((m) => m.type === "reply").length === 2);
    expect(runs).toBe(1);
    expect(client.received.filter((m) => m.type === "reply").map((m) => (m.type === "reply" && m.ok ? m.value : null))).toEqual([1, 1]);
    client.ws.close();
  });

  test("다른 접속이 같은 id 를 다시 보내도 실행은 한 번이다", async () => {
    let runs = 0;
    const server = start({ "card.approve": async () => ++runs });
    const a = await connect(server);
    a.send({ type: "intent", id: "same", name: "card.approve", args: {} });
    await a.waitFor((all) => all.some((m) => m.type === "reply"));
    const b = await connect(server);
    b.send({ type: "intent", id: "same", name: "card.approve", args: {} });
    await b.waitFor((all) => all.some((m) => m.type === "reply"));
    expect(runs).toBe(1);
    a.ws.close(); b.ws.close();
  });

  test("보관한 답의 글자 수가 상한을 넘으면 오래된 답부터 버린다 — 방금 답은 남긴다", async () => {
    let runs = 0;
    const server = new DaemonServer({
      token: "secret", replyCacheCharacters: 1000,
      intents: { "wiki.image": async () => { runs++; return "가".repeat(600); } },
    });
    servers.push(server);
    const client = await connect(server);
    const replies = () => client.received.filter((m) => m.type === "reply").length;
    const ask = async (id: string) => {
      const before = replies();
      client.send({ type: "intent", id, name: "wiki.image", args: {} });
      await client.waitFor(() => replies() === before + 1);
    };
    await ask("a");
    await ask("b");
    expect(runs).toBe(2);
    await ask("b");
    expect(runs).toBe(2);
    await ask("a");
    expect(runs).toBe(3);
    client.ws.close();
  });

  test("상한보다 큰 답 하나도 방금 것이면 보관한다 — 답을 못 받고 다시 보낸 의도를 두 번 실행하지 않는다", async () => {
    let runs = 0;
    const server = new DaemonServer({
      token: "secret", replyCacheCharacters: 100,
      intents: { "card.approve": async () => { runs++; return "가".repeat(600); } },
    });
    servers.push(server);
    const client = await connect(server);
    client.send({ type: "intent", id: "big", name: "card.approve", args: {} });
    await client.waitFor((all) => all.filter((m) => m.type === "reply").length === 1);
    client.send({ type: "intent", id: "big", name: "card.approve", args: {} });
    await client.waitFor((all) => all.filter((m) => m.type === "reply").length === 2);
    expect(runs).toBe(1);
    client.ws.close();
  });

  test("핸들러가 던지면 ok: false 와 메시지를 돌려준다", async () => {
    const server = start({ boom: async () => { throw new Error("실패했습니다"); } });
    const client = await connect(server);
    client.send({ type: "intent", id: "e1", name: "boom", args: {} });
    await client.waitFor((all) => all.some((m) => m.type === "reply"));
    expect(client.received.find((m) => m.type === "reply")).toEqual({ type: "reply", id: "e1", ok: false, error: "실패했습니다" });
    client.ws.close();
  });

  test("모르는 의도는 ok: false", async () => {
    const server = start();
    const client = await connect(server);
    client.send({ type: "intent", id: "u1", name: "nope", args: {} });
    await client.waitFor((all) => all.some((m) => m.type === "reply"));
    expect(client.received.find((m) => m.type === "reply")).toMatchObject({ ok: false });
    client.ws.close();
  });

  test("형식이 깨진 메시지는 무시하고 접속을 유지한다", async () => {
    const server = start({ ping: async () => "pong" });
    const client = await connect(server);
    client.ws.send("not json");
    client.send({ type: "intent", id: "p1", name: "ping", args: {} });
    await client.waitFor((all) => all.some((m) => m.type === "reply"));
    expect(client.ws.readyState).toBe(WebSocket.OPEN);
    client.ws.close();
  });
});

describe("CLI 입구", () => {
  const startWithCli = (handlers: ConstructorParameters<typeof DaemonServer>[0]["intents"] = {}, cliToken: string | undefined = "cli-secret") => {
    const server = new DaemonServer({ token: "secret", ...(cliToken !== undefined ? { cliToken } : {}), intents: handlers });
    servers.push(server);
    return server;
  };
  const post = (server: DaemonServer, operation: string, body: unknown = {}, token = "cli-secret") =>
    fetch(`http://127.0.0.1:${server.port}/cli/${operation}`, {
      method: "POST", headers: { authorization: `Bearer ${token}` }, body: JSON.stringify(body),
    });

  test("cli: 의도를 부르고 답을 { ok, value } 로 돌려준다", async () => {
    let seen: unknown;
    const server = startWithCli({ "cli:board.create": async (args) => { seen = args; return { id: "A" }; } });
    const res = await post(server, "board.create", { title: "할 일" });
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ ok: true, value: { id: "A" } });
    expect(seen).toEqual({ title: "할 일" });
  });

  test("연산의 실패는 200 에 ok: false 로 싣는다", async () => {
    const server = startWithCli({ "cli:board.show": async () => { throw new Error("없는 카드 id 입니다: X"); } });
    const res = await post(server, "board.show", { project: "X" });
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ ok: false, error: "없는 카드 id 입니다: X" });
  });

  test("토큰이 틀리거나 없으면 401 — 화면의 토큰으로도 열리지 않는다", async () => {
    let calls = 0;
    const server = startWithCli({ "cli:board.list": async () => { calls += 1; return []; } });
    expect((await post(server, "board.list", {}, "wrong")).status).toBe(401);
    expect((await post(server, "board.list", {}, "secret")).status).toBe(401);
    expect((await fetch(`http://127.0.0.1:${server.port}/cli/board.list`, { method: "POST" })).status).toBe(401);
    expect(calls).toBe(0);
  });

  test("CLI 토큰을 주지 않은 서버는 CLI 입구가 닫혀 있다", async () => {
    const server = startWithCli({ "cli:board.list": async () => [] }, undefined);
    expect((await post(server, "board.list", {}, "")).status).toBe(401);
    expect((await post(server, "board.list", {}, "undefined")).status).toBe(401);
  });

  test("화면의 의도는 CLI 로 부를 수 없다 — 외부 발신·착수가 그쪽에 있다", async () => {
    let executed = false;
    const server = startWithCli({ "work.execute": async () => { executed = true; } });
    const res = await post(server, "work.execute", { eventID: "gh-1" });
    expect(res.status).toBe(404);
    expect(await res.json()).toEqual({ ok: false, error: "알 수 없는 연산입니다: work.execute" });
    expect(executed).toBe(false);
  });

  test("토큰을 통과한 답에는 계약 판을 싣는다 — 값·흐르는 답·없는 연산 모두. 토큰이 틀린 답에는 싣지 않는다", async () => {
    const server = startWithCli({ "cli:board.list": async () => [] });
    const protocol = (res: Response): string | null => res.headers.get(CLI_PROTOCOL_HEADER);
    expect(protocol(await post(server, "board.list"))).toBe(String(CLI_PROTOCOL));
    expect(protocol(await post(server, "meeting.list"))).toBe(String(CLI_PROTOCOL));
    const streamed = await fetch(`http://127.0.0.1:${server.port}/cli/board.list`, {
      method: "POST", headers: { authorization: "Bearer cli-secret", accept: CLI_STREAM_TYPE }, body: "{}",
    });
    expect(protocol(streamed)).toBe(String(CLI_PROTOCOL));
    await streamed.text();
    expect(protocol(await post(server, "board.list", {}, "wrong"))).toBeNull();
  });

  test("깨진 % 인코딩의 연산 이름은 없는 연산이다", async () => {
    const server = startWithCli({ "cli:board.list": async () => [] });
    expect((await post(server, "%E0%A4%A")).status).toBe(404);
  });

  test("CLI 토큰으로는 WS 에 붙지 못한다", async () => {
    const server = startWithCli();
    expect((await fetch(`http://127.0.0.1:${server.port}/?token=cli-secret`)).status).toBe(401);
  });

  test("POST 만 받고 본문이 JSON 이 아니면 400", async () => {
    const server = startWithCli({ "cli:board.list": async () => [] });
    const get = await fetch(`http://127.0.0.1:${server.port}/cli/board.list`, { headers: { authorization: "Bearer cli-secret" } });
    expect(get.status).toBe(405);
    const broken = await fetch(`http://127.0.0.1:${server.port}/cli/board.list`, {
      method: "POST", headers: { authorization: "Bearer cli-secret" }, body: "{",
    });
    expect(broken.status).toBe(400);
  });

  test("우리 오류는 종료 코드·안내를 싣고, --confirm 없는 멈춤은 dryRun 으로 싣는다", async () => {
    const server = startWithCli({
      "cli:docs.get": async () => { throw new AuthError("문서 서비스 자격증명이 없습니다", "`soguem doctor`"); },
      "cli:docs.comment": async () => { throw new DryRunAbort("dry-run: 코멘트를 단다"); },
    });
    expect(await (await post(server, "docs.get", { page: "1" })).json()).toEqual({
      ok: false, error: "문서 서비스 자격증명이 없습니다", hint: "`soguem doctor`", exitCode: 3,
    });
    expect(await (await post(server, "docs.comment", {})).json()).toEqual({ ok: false, error: "dry-run: 코멘트를 단다", exitCode: 0, dryRun: true });
  });

  test("흐르는 답을 받겠다고 하면 진행 줄을 그때그때 흘리고 끝에 답을 붙인다. 요청 머리가 호출의 곁이 된다", async () => {
    let seen: CliCall | undefined;
    const server = startWithCli({
      "cli:wiki.extract": async (_args, call) => {
        seen = call;
        call?.log("▸ 쪽 1/2");
        call?.log("▸ 쪽 2/2");
        return { pages: 2 };
      },
    });
    const res = await fetch(`http://127.0.0.1:${server.port}/cli/wiki.extract`, {
      method: "POST",
      headers: {
        authorization: "Bearer cli-secret", accept: CLI_STREAM_TYPE,
        [CLI_CALL_HEADERS.cwd]: encodeURIComponent("/Users/a/문서"),
      },
      body: "{}",
    });
    expect(res.headers.get("content-type")).toBe(CLI_STREAM_TYPE);
    const lines = (await res.text()).trim().split("\n").map((line) => JSON.parse(line) as unknown);
    expect(lines).toEqual([{ log: "▸ 쪽 1/2" }, { log: "▸ 쪽 2/2" }, { ok: true, value: { pages: 2 } }]);
    expect(seen?.cwd).toBe("/Users/a/문서");
  });

  test("화면의 WS 는 cli: 의도를 부르지 못한다", async () => {
    let calls = 0;
    const server = startWithCli({ "cli:board.list": async () => { calls += 1; return []; } });
    const client = await connect(server);
    client.send({ type: "intent", id: "c1", name: "cli:board.list", args: {} });
    await client.waitFor((all) => all.some((m) => m.type === "reply"));
    expect(client.received.find((m) => m.type === "reply")).toEqual({ type: "reply", id: "c1", ok: false, error: "알 수 없는 의도입니다: cli:board.list" });
    expect(calls).toBe(0);
    client.ws.close();
  });
});

describe("바이너리 흐름", () => {
  async function openStream(server: DaemonServer, name: string, query: string) {
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/stream/${name}?${query}`);
    ws.binaryType = "arraybuffer";
    const binary: Uint8Array[] = [];
    const text: string[] = [];
    ws.onmessage = (e) => {
      if (typeof e.data === "string") text.push(e.data);
      else binary.push(new Uint8Array(e.data as ArrayBuffer));
    };
    const closed = new Promise<void>((resolve) => { ws.onclose = () => resolve(); });
    await new Promise<void>((resolve, reject) => {
      ws.onopen = () => resolve();
      ws.onerror = () => reject(new Error("connect failed"));
    });
    return { ws, binary, text, closed };
  }

  const until = async (predicate: () => boolean) => {
    const deadline = Date.now() + 2000;
    while (!predicate()) {
      if (Date.now() > deadline) throw new Error("timeout");
      await Bun.sleep(10);
    }
  };

  test("토큰이 틀리면 401 이다", async () => {
    const server = start();
    server.registerStream("screen", () => ({}));
    const res = await fetch(`http://127.0.0.1:${server.port}/stream/screen?token=wrong`);
    expect(res.status).toBe(401);
  });

  test("꽂히지 않은 이름은 404 다", async () => {
    const server = start();
    const res = await fetch(`http://127.0.0.1:${server.port}/stream/nothing?token=secret`);
    expect(res.status).toBe(404);
  });

  test("핸들러가 인자를 받고 바이너리를 내리고 글을 받는다 — 토큰은 인자에 싣지 않는다", async () => {
    const server = start();
    let params: Readonly<Record<string, string>> = {};
    const received: string[] = [];
    let closedOnServer = false;
    server.registerStream("screen", (query, peer) => {
      params = query;
      peer.send(new Uint8Array([1, 2, 3]));
      peer.sendText("{\"type\":\"meta\"}");
      return { message: (text) => received.push(text), close: () => { closedOnServer = true; } };
    });
    const client = await openStream(server, "screen", "token=secret&device=A&width=400");
    await until(() => client.binary.length === 1 && client.text.length === 1);
    expect(params).toEqual({ device: "A", width: "400" });
    expect([...client.binary[0]!]).toEqual([1, 2, 3]);
    client.ws.send("{\"type\":\"touch\"}");
    await until(() => received.length === 1);
    expect(received).toEqual(["{\"type\":\"touch\"}"]);
    client.ws.close();
    await until(() => closedOnServer);
  });

  test("흐름 소켓은 주제 발행을 받지 않는다", async () => {
    const server = start();
    server.registerStream("screen", () => ({}));
    const client = await openStream(server, "screen", "token=secret");
    server.publish("tasks", [1]);
    server.emit("session.delta", {});
    await Bun.sleep(50);
    expect(client.text).toEqual([]);
    client.ws.close();
  });

  test("핸들러가 던지면 그 까닭으로 닫는다", async () => {
    const server = start();
    server.registerStream("screen", () => { throw new Error("기기를 찾지 못했습니다"); });
    const ws = new WebSocket(`ws://127.0.0.1:${server.port}/stream/screen?token=secret`);
    const reason = await new Promise<string>((resolve) => { ws.onclose = (event) => resolve(event.reason); });
    expect(reason).toBe("기기를 찾지 못했습니다");
  });

  test("같은 이름을 두 번 꽂으면 던진다", () => {
    const server = start();
    server.registerStream("screen", () => ({}));
    expect(() => server.registerStream("screen", () => ({}))).toThrow();
  });
});
