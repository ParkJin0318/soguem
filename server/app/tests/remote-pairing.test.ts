import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DaemonServer } from "../server.ts";
import { AppHost } from "../../core/host/host.ts";
import type { AppModule } from "../../core/host/host.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import { install } from "../../feature/remote/module.ts";
import type { Tailscale } from "../../feature/remote/tailscale.ts";
import { REMOTE_INTENTS, type RemotePairCode, type RemoteStatus } from "../../../shared/protocol/remote.ts";

const cleanups: (() => void)[] = [];
afterEach(() => {
  for (const cleanup of cleanups.splice(0).reverse()) cleanup();
});

const tailscale = {
  status: async () => ({ installed: false, loggedIn: false, httpsEnabled: false, phones: [] }),
  serveStatus: async () => ({ configured: false, funnel: false }),
  registerServe: async () => ({ ok: false, output: "", serve: { configured: false, funnel: false } }),
} as unknown as Tailscale;

function start() {
  const root = mkdtempSync(join(tmpdir(), "soguem-pwa-"));
  writeFileSync(join(root, "index.html"), "<!doctype html><title>pwa</title>");
  const store = LocalStore.temporary();
  const server = new DaemonServer({ token: "secret", intents: {} });
  const host = new AppHost({ server, store, assemble: () => { throw new Error("쓰지 않는다"); } });
  const module: AppModule = install(host, { tailscale, pwaRoot: root, port: 0 });
  void module.bootstrapped?.();
  cleanups.push(() => rmSync(root, { recursive: true, force: true }), () => store.close(), () => server.stop(), () => void module.shutdown?.());
  return { server };
}

async function intent<T>(server: DaemonServer, name: string): Promise<T> {
  const ws = new WebSocket(`ws://127.0.0.1:${server.port}/?token=secret`);
  await new Promise<void>((resolve, reject) => {
    ws.onopen = () => resolve();
    ws.onerror = () => reject(new Error("화면 소켓을 열지 못했습니다"));
  });
  const id = crypto.randomUUID();
  const reply = new Promise<T>((resolve, reject) => {
    ws.onmessage = (event) => {
      const message = JSON.parse(String(event.data)) as { type: string; id?: string; ok?: boolean; value?: T; error?: string };
      if (message.type !== "reply" || message.id !== id) return;
      if (message.ok === true) resolve(message.value as T);
      else reject(new Error(message.error ?? "의도가 실패했습니다"));
    };
  });
  ws.send(JSON.stringify({ type: "intent", id, name, args: {} }));
  try {
    return await reply;
  } finally {
    ws.close();
  }
}

async function remotePort(server: DaemonServer): Promise<number> {
  return (await intent<RemoteStatus>(server, REMOTE_INTENTS.refresh)).port;
}

function opens(url: string, headers: Record<string, string> = {}): Promise<WebSocket | undefined> {
  return new Promise((resolve) => {
    const ws = new WebSocket(url, { headers } as unknown as string[]);
    ws.onopen = () => resolve(ws);
    ws.onerror = () => resolve(undefined);
  });
}

function post(base: string, code: string): Promise<Response> {
  return fetch(`${base}/api/pair`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ code }) });
}

describe("폰 리스너의 연결", () => {
  test("연결하지 않은 기기는 PWA 파일만 받고 소켓과 /api 는 막힌다", async () => {
    const { server } = start();
    const port = await remotePort(server);
    const base = `http://127.0.0.1:${port}`;
    expect((await fetch(`${base}/`)).status).toBe(200);
    expect((await fetch(`${base}/api/push/key`)).status).toBe(401);
    expect(await (await fetch(`${base}/api/pair`)).json()).toEqual({ paired: false });
    expect(await opens(`ws://127.0.0.1:${port}/api/stream`)).toBeUndefined();
    expect(await opens(`ws://127.0.0.1:${port}/api/stream`, { "Tailscale-User-Login": "me@example.com" })).toBeUndefined();
  });

  test("Mac 이 만든 코드로 연결하면 쿠키로 소켓이 열리고, 모두 끊으면 다시 막힌다", async () => {
    const { server } = start();
    const port = await remotePort(server);
    const base = `http://127.0.0.1:${port}`;
    const { code } = await intent<RemotePairCode>(server, REMOTE_INTENTS.pairStart);

    const wrong = await post(base, code === "000000" ? "000001" : "000000");
    expect([wrong.status, await wrong.json()]).toEqual([403, { result: "wrong" }]);

    const paired = await post(base, code);
    expect([paired.status, await paired.json()]).toEqual([200, { result: "paired" }]);
    const cookie = paired.headers.get("set-cookie")!.split(";")[0]!;
    expect(await (await fetch(`${base}/api/pair`, { headers: { Cookie: cookie } })).json()).toEqual({ paired: true });

    const phone = await opens(`ws://127.0.0.1:${port}/api/stream`, { Cookie: cookie });
    expect(phone).toBeDefined();
    const closed = new Promise<void>((resolve) => { phone!.onclose = () => resolve(); });

    const after = await intent<RemoteStatus>(server, REMOTE_INTENTS.pairReset);
    await closed;
    expect(await opens(`ws://127.0.0.1:${after.port}/api/stream`, { Cookie: cookie })).toBeUndefined();
    expect(await (await fetch(`http://127.0.0.1:${after.port}/api/pair`, { headers: { Cookie: cookie } })).json()).toEqual({ paired: false });
  });

  test("다른 출처에서 보낸 연결 요청은 코드를 보기 전에 막힌다", async () => {
    const { server } = start();
    const port = await remotePort(server);
    const { code } = await intent<RemotePairCode>(server, REMOTE_INTENTS.pairStart);
    const response = await fetch(`http://127.0.0.1:${port}/api/pair`, {
      method: "POST", headers: { "Content-Type": "application/json", Origin: "https://evil.example" }, body: JSON.stringify({ code }),
    });
    expect(response.status).toBe(403);
    expect(response.headers.get("set-cookie")).toBeNull();
  });
});
