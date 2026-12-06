import { describe, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ShellProcessRunner } from "../../../core/data/process-runner.ts";
import { decodeBrowserFrame } from "../../../../shared/protocol/browser.ts";
import type { StreamPeer } from "../../../../shared/protocol/daemon.ts";
import { BrowserCenter } from "../center.ts";
import { BrowserCli } from "../cli.ts";
import { browserMcpServer } from "../tools.ts";

const BINARY = process.env.AGENT_BROWSER_BIN;
const CHROME = process.env.AGENT_BROWSER_CHROME;
const ONE = "LIVE0001-SESSION";
const TWO = "LIVE0002-SESSION";

const PAGE = `<!doctype html><title>Live</title><style>body{margin:0}#name{position:absolute;left:20px;top:20px;width:200px;height:30px}#go{position:absolute;left:20px;top:80px;width:120px;height:40px}</style>
<input id="name"><button id="go" onclick="document.title='clicked'">Go</button>`;

class Peer implements StreamPeer {
  readonly frames: Uint8Array[] = [];
  send(data: Uint8Array): void { this.frames.push(data); }
  sendText(): void {}
  buffered(): number { return 0; }
  close(): void {}
}

async function until<T>(read: () => T | Promise<T>, done: (value: T) => boolean, ms = 10_000): Promise<T> {
  const deadline = Date.now() + ms;
  for (;;) {
    const value = await read();
    if (done(value) || Date.now() > deadline) return value;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
}

describe.skipIf(BINARY === undefined || CHROME === undefined)("진짜 agent-browser", () => {
  test("두 세션이 한 Chrome 에서 제 탭을 쥐고, 패널의 입력과 프레임이 오간다", async () => {
    const http = Bun.serve({ port: 0, fetch: () => new Response(PAGE, { headers: { "content-type": "text/html; charset=utf-8" } }) });
    const url = `http://localhost:${http.port}/`;
    const root = mkdtempSync(join(tmpdir(), "soguem-browser-live-"));
    const sockets = join("/tmp", `soguem-ab-live-${process.pid}`);
    const center = new BrowserCenter({
      cli: new BrowserCli({ binary: () => BINARY, chrome: () => CHROME, home: join(root, "home"), cwd: root, socketDirectory: sockets, runner: new ShellProcessRunner() }),
      publish: () => undefined, emit: () => undefined,
      readiness: () => ({ binary: true, chrome: true }),
      profile: join(root, "profile"), shots: join(root, "shots"), socketDirectory: sockets,
      domains: { load: () => [], save: () => undefined },
    });
    try {
      const server = browserMcpServer(ONE, center);
      const call = async (name: string, args: Record<string, unknown> = {}) => {
        const result = await server.tools.find((tool) => tool.name === name)!.call(args);
        return { text: result.content.map((part) => (part.type === "text" ? part.text : "")).join(""), isError: result.isError === true };
      };
      expect((await call("browser_open", { url })).isError).toBe(false);
      await center.open(TWO, "about:blank");
      expect(center.tabs(ONE).map((tab) => tab.url)).toEqual([url]);
      expect(center.tabs(TWO).map((tab) => tab.url)).toEqual(["about:blank"]);

      const snapshot = await call("browser_snapshot");
      expect(snapshot.text).toContain("button \"Go\"");
      expect((await call("browser_fill", { target: "#name", text: "--dash" })).isError).toBe(false);
      expect((await call("browser_get", { what: "value", target: "#name" })).text).toBe("--dash");

      const peer = new Peer();
      const stream = await center.openScreen({ session: ONE }, peer);
      await until(() => peer.frames.length, (count) => count > 0);
      stream.message?.(JSON.stringify({ type: "viewport", width: 600, height: 400, scale: 1 }));
      const sized = await until(() => decodeBrowserFrame(peer.frames.at(-1)!), (frame) => frame?.width === 600 && frame.height === 400);
      expect(sized).toMatchObject({ width: 600, height: 400 });
      await call("browser_fill", { target: "#name", text: "" });
      stream.message?.(JSON.stringify({ type: "mouse", event: "mousePressed", x: 60, y: 35, button: "left", buttons: 1, clickCount: 1 }));
      stream.message?.(JSON.stringify({ type: "mouse", event: "mouseReleased", x: 60, y: 35, button: "left", buttons: 0, clickCount: 1 }));
      await new Promise((resolve) => setTimeout(resolve, 200));
      stream.message?.(JSON.stringify({ type: "text", text: "한글" }));
      stream.message?.(JSON.stringify({ type: "key", event: "keyDown", key: "a", code: "KeyA", text: "a", keyCode: 65 }));
      stream.message?.(JSON.stringify({ type: "key", event: "keyUp", key: "a", code: "KeyA", keyCode: 65 }));
      const typed = await until(async () => (await call("browser_get", { what: "value", target: "#name" })).text, (value) => value === "한글a");
      expect(typed).toBe("한글a");

      const picked = center.pick(ONE);
      await new Promise((resolve) => setTimeout(resolve, 500));
      stream.message?.(JSON.stringify({ type: "mouse", event: "mouseMoved", x: 70, y: 100 }));
      stream.message?.(JSON.stringify({ type: "mouse", event: "mousePressed", x: 70, y: 100, button: "left", buttons: 1, clickCount: 1 }));
      stream.message?.(JSON.stringify({ type: "mouse", event: "mouseReleased", x: 70, y: 100, button: "left", buttons: 0, clickCount: 1 }));
      expect(await picked).toMatchObject({ selector: "#go", text: "Go" });
      expect((await call("browser_get", { what: "title" })).text).toBe("Live");
      stream.close?.();

      const shot = await center.screenshot(ONE);
      expect(shot.image?.length ?? 0).toBeGreaterThan(100);
      center.retain(new Set([TWO]));
      await until(() => center.tabs(ONE).length, (count) => count === 0);
    } finally {
      await center.close();
      http.stop(true);
    }
  }, 120_000);
});
