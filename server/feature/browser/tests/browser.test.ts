import { describe, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  BROWSER_STATUS_TOPIC, browserAddress, browserOpenTopic, browserSessionTopic, decodeBrowserFrame, isTrustedURL,
  type BrowserSessionValue, type BrowserStatusValue,
} from "../../../../shared/protocol/browser.ts";
import type { StreamPeer } from "../../../../shared/protocol/daemon.ts";
import { SESSION_MODE } from "../../../../shared/session/agent-protocol.ts";
import { BrowserCenter, HOST_SESSION, sessionName, upstream, type BrowserStreamSocket } from "../center.ts";
import { BrowserUnavailable, browserArgs, parseEnvelope, type BrowserEnvelope, type BrowserRunning } from "../cli.ts";
import { browserGate } from "../gate.ts";
import { BrowserExtension } from "../module.ts";
import { browserAutoAllowed, browserMcpServer } from "../tools.ts";

const ok = (data: unknown): BrowserEnvelope => ({ success: true, data });
const failed = (error: string, code?: string): BrowserEnvelope => ({ success: false, error, ...(code !== undefined ? { code } : {}) });

interface Target { targetId: string; url: string; title: string }

class FakeBrowser implements BrowserRunning {
  readonly calls: string[][] = [];
  missing = false;
  hostAlive = false;
  hostLaunches = 0;
  cdp = "ws://127.0.0.1:9000/devtools/browser/one";
  targets: Target[] = [];
  readonly bound = new Map<string, string>();
  readonly keeps: [string, string][] = [];
  private readonly numbering = new Map<string, Map<string, string>>();
  private counter = 0;
  readonly replies = new Map<string, (rest: string[], session: string) => BrowserEnvelope>();

  async run(args: readonly string[]): Promise<BrowserEnvelope> {
    if (this.missing) throw new BrowserUnavailable();
    this.calls.push([...args]);
    const rest = [...args];
    let session = "default";
    for (;;) {
      if (rest[0] === "--session") { session = rest[1]!; rest.splice(0, 2); continue; }
      if (rest[0] === "--cdp" || rest[0] === "--profile" || rest[0] === "--idle-timeout" || rest[0] === "--hide-scrollbars") { rest.splice(0, 2); continue; }
      if (rest[0] === "--pin-tab") { rest.splice(0, 1); continue; }
      break;
    }
    const positional = rest.includes("--") ? rest.slice(rest.indexOf("--") + 1) : [];
    if (rest[0] === "close" && rest[1] === "--all") return ok({ closed: 0 });
    if (session === HOST_SESSION) {
      if (rest[0] === "open") {
        this.hostLaunches += 1;
        this.hostAlive = true;
        this.targets = [{ targetId: "HOST", url: "about:blank", title: "" }];
        return ok({ targetId: "HOST", url: "about:blank" });
      }
      if (rest[0] === "get" && rest[1] === "cdp-url") return ok({ cdpUrl: this.cdp });
    }
    if (rest[0] === "close") { this.bound.delete(session); return ok({ closed: true }); }
    if (!this.hostAlive) return failed("CDP connection failed: CDP WebSocket connect failed: IO error: Connection refused (os error 61)");
    const custom = this.replies.get(rest[0]!);
    if (custom !== undefined) return custom(rest, session);
    if (rest[0] === "tab") {
      if (rest[1] === "new") {
        this.counter += 1;
        const target = { targetId: `T${this.counter}`, url: positional[0] ?? "about:blank", title: "" };
        this.targets.push(target);
        this.bound.set(session, target.targetId);
        return ok({ targetId: target.targetId, tabId: this.tabId(session, target.targetId), url: target.url });
      }
      if (rest[1] === "keep") {
        this.keeps.push([rest[2]!, this.targetOf(session, rest[3]!) ?? "?"]);
        return ok({ keep: rest[2] });
      }
      if (rest[1] === "list") return ok({ tabs: this.targets.map((target) => ({ ...target, tabId: this.tabId(session, target.targetId), active: this.bound.get(session) === target.targetId, type: "page" })) });
      if (rest[1] === "close") {
        const id = this.targetOf(session, rest[2]!);
        this.targets = this.targets.filter((target) => target.targetId !== id);
        if (this.bound.get(session) === id) this.bound.delete(session);
        return ok({ closed: true });
      }
      const id = this.targetOf(session, rest[1]!);
      if (id === undefined) return failed(`Tab not found: ${rest[1]}`);
      this.bound.set(session, id);
      return ok({ tabId: rest[1], targetId: id });
    }
    const current = this.targets.find((target) => target.targetId === this.bound.get(session));
    if (current === undefined) return failed("tab_gone: bound tab is gone (target X, last url about:blank).", "tab_gone");
    switch (rest[0]) {
      case "open": current.url = positional[0]!; current.title = "Page"; return ok({ targetId: current.targetId, title: "Page", url: current.url });
      case "snapshot": return ok({ origin: current.url, snapshot: "- button \"Save\" [ref=e1]", refs: {} });
      case "stream": return ok({ enabled: true, port: 7001, connected: true });
      default: return ok({ action: rest[0] });
    }
  }

  private tabId(session: string, targetId: string): string {
    const map = this.numbering.get(session) ?? new Map<string, string>();
    this.numbering.set(session, map);
    if (!map.has(targetId)) map.set(targetId, `t${map.size + 1}`);
    return map.get(targetId)!;
  }

  private targetOf(session: string, tabId: string): string | undefined {
    for (const [targetId, id] of this.numbering.get(session) ?? []) if (id === tabId) return targetId;
    return undefined;
  }

  of(session: string): string[][] {
    return this.calls.filter((args) => args[1] === session).map((args) => {
      const rest = [...args];
      while (rest[0]?.startsWith("--")) rest.splice(0, rest[0] === "--pin-tab" ? 1 : 2);
      return rest;
    });
  }
}

class FakeSocket implements BrowserStreamSocket {
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: (() => void) | null = null;
  onopen: (() => void) | null = null;
  readonly sent: Record<string, unknown>[] = [];
  closed = false;
  constructor(readonly url: string) {}
  send(text: string): void { this.sent.push(JSON.parse(text) as Record<string, unknown>); }
  close(): void { this.closed = true; }
  push(message: unknown): void { this.onmessage?.({ data: JSON.stringify(message) }); }
}

class FakePeer implements StreamPeer {
  readonly frames: Uint8Array[] = [];
  readonly texts: string[] = [];
  backlog = 0;
  send(data: Uint8Array): void { this.frames.push(data); }
  sendText(text: string): void { this.texts.push(text); }
  buffered(): number { return this.backlog; }
  close(): void {}
}

const SESSION = "SESSION-AAAA-0001";
const OTHER = "SESSION-BBBB-0002";

function make(options: { ready?: { binary: boolean; chrome: boolean }; hosts?: string[] } = {}) {
  const cli = new FakeBrowser();
  const published: { topic: string; value: unknown }[] = [];
  const emitted: string[] = [];
  const sockets: FakeSocket[] = [];
  let saved: string[] = options.hosts ?? [];
  const folder = mkdtempSync(join(tmpdir(), "browser-center-"));
  const center = new BrowserCenter({
    cli,
    publish: (topic, value) => { published.push({ topic, value }); },
    emit: (topic) => { emitted.push(topic); },
    readiness: () => options.ready ?? { binary: true, chrome: true },
    profile: join(folder, "profile"),
    shots: join(folder, "shots"),
    socketDirectory: join(folder, "sockets"),
    domains: { load: () => saved, save: (hosts) => { saved = hosts; } },
    connect: (url) => {
      const socket = new FakeSocket(url);
      sockets.push(socket);
      return socket;
    },
    timeouts: { pollMs: 1, viewportMs: 1 },
  });
  const server = browserMcpServer(SESSION, center);
  const call = async (name: string, args: Record<string, unknown> = {}) => {
    const result = await server.tools.find((tool) => tool.name === name)!.call(args);
    return { text: result.content.map((part) => (part.type === "text" ? part.text : "")).join(""), isError: result.isError === true, content: result.content };
  };
  const session = (id = SESSION) => published.findLast((entry) => entry.topic === browserSessionTopic(id))?.value as BrowserSessionValue | undefined;
  return { cli, center, call, published, emitted, sockets, session, saved: () => saved };
}

const name = sessionName(SESSION);

describe("명령 줄과 답", () => {
  test("플래그는 앞에, 위치 인자는 -- 뒤에 둔다", () => {
    expect(browserArgs(["open"], [], ["--headed"])).toEqual(["open", "--", "--headed"]);
    expect(browserArgs(["snapshot"], ["-i"])).toEqual(["snapshot", "-i"]);
  });

  test("앞에 경고 줄이 섞여도 마지막 JSON 줄을 읽는다 — 모양이 아니면 읽지 않는다", () => {
    expect(parseEnvelope("⚠ cdp: relaunched\n{\"success\":true,\"data\":{\"url\":\"x\"},\"error\":null}")).toEqual({ success: true, data: { url: "x" } });
    expect(parseEnvelope("{\"success\":false,\"data\":null,\"error\":\"tab_gone: gone\",\"code\":\"tab_gone\"}")).toEqual({ success: false, error: "tab_gone: gone", code: "tab_gone" });
    expect(parseEnvelope("Unknown command")).toBeUndefined();
  });

  test("세션 이름은 소켓 경로에 들게 짧다", () => {
    expect(name).toMatch(/^s[0-9a-f]{10}$/);
    expect(sessionName(SESSION)).toBe(name);
  });
});

describe("주소", () => {
  test("스킴이 없으면 이 기기는 http, 바깥은 https 를 붙이고 http(s) 가 아니면 열지 않는다", () => {
    expect(browserAddress("localhost:5173/a")).toBe("http://localhost:5173/a");
    expect(browserAddress("example.com")).toBe("https://example.com/");
    expect(browserAddress("file:///etc/passwd")).toBeNull();
    expect(browserAddress("javascript:alert(1)")).toBeNull();
    expect(browserAddress("about:blank")).toBe("about:blank");
  });

  test("이 기기·빈 쪽·늘 허용한 사이트(하위 도메인 포함)만 믿는다", () => {
    expect(isTrustedURL("http://localhost:3000", [])).toBe(true);
    expect(isTrustedURL("http://app.localhost:3000", [])).toBe(true);
    expect(isTrustedURL("https://mail.example.com", ["example.com"])).toBe(true);
    expect(isTrustedURL("https://example.com.evil.io", ["example.com"])).toBe(false);
    expect(isTrustedURL("https://github.com", [])).toBe(false);
  });
});

describe("Chrome 과 탭", () => {
  test("Chrome 은 한 번만 띄우고, 세션은 그 Chrome 에 붙어 제 빈 탭을 먼저 연다", async () => {
    const h = make();
    const reply = await h.center.run(SESSION, ["snapshot", "-i"]);
    expect(reply.success).toBe(true);
    expect(h.cli.hostLaunches).toBe(1);
    expect(h.cli.calls[0]!.slice(0, 8)).toEqual(["--session", HOST_SESSION, "--profile", expect.stringContaining("profile"), "--idle-timeout", "0", "--hide-scrollbars", "false"]);
    const own = h.cli.calls.filter((args) => args[1] === name);
    expect(own[0]).toEqual(["--session", name, "--cdp", h.cli.cdp, "--pin-tab", "tab", "new", "--", "about:blank"]);
    expect(own[1]).toEqual(["--session", name, "--cdp", h.cli.cdp, "--pin-tab", "snapshot", "-i"]);
    await h.center.run(OTHER, ["snapshot"]);
    expect(h.cli.hostLaunches).toBe(1);
  });

  test("세션은 제가 연 탭만 본다 — Chrome 의 다른 탭(다른 세션·Chrome 을 띄운 탭)은 거르고, 고른 주인 없는 탭(팝업)은 받는다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    await h.center.open(OTHER, "https://example.com");
    expect(h.center.tabs(SESSION).map((tab) => tab.url)).toEqual(["http://localhost:5173"]);
    expect(h.center.tabs(OTHER).map((tab) => tab.url)).toEqual(["https://example.com"]);
    h.cli.targets.push({ targetId: "POPUP", url: "http://localhost:5173/login", title: "Login" });
    h.cli.bound.set(name, "POPUP");
    await h.center.run(SESSION, ["get", "title"]);
    expect(h.center.tabs(SESSION).map((tab) => tab.targetId)).toEqual(["T1", "POPUP"]);
    expect(h.center.activeTab(SESSION)?.targetId).toBe("POPUP");
    expect(h.center.tabs(OTHER).map((tab) => tab.targetId)).toEqual(["T2"]);
  });

  test("다른 세션의 탭은 고르거나 닫지 못한다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    await h.center.open(OTHER, "https://example.com");
    expect(h.center.select(SESSION, "T2")).rejects.toThrow("이 세션의 탭이 아닙니다");
    expect((await h.call("browser_tab_close", { tab: "t9" })).isError).toBe(true);
  });

  test("고른 탭을 닫으면 남은 탭으로 다시 묶는다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    await h.center.open(SESSION, "http://localhost:5173/b", { newTab: true });
    const active = h.center.activeTab(SESSION)!;
    expect(active.url).toBe("http://localhost:5173/b");
    await h.center.closeTab(SESSION, active.targetId);
    expect(h.center.tabs(SESSION).map((tab) => tab.url)).toEqual(["http://localhost:5173"]);
    expect(h.cli.bound.get(name)).toBe("T1");
  });

  test("고른 탭 하나만 살려 둔다 — 다른 탭을 고르면 앞의 탭은 기본으로 되돌린다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    expect(h.cli.keeps).toEqual([["live", "T1"]]);
    await h.center.run(SESSION, ["snapshot"]);
    expect(h.cli.keeps).toHaveLength(1);
    await h.center.open(SESSION, "http://localhost:5173/b", { newTab: true });
    expect(h.cli.keeps).toEqual([["live", "T1"], ["live", "T2"], ["throttled", "T1"]]);
    await h.center.select(SESSION, "T1");
    expect(h.cli.keeps.slice(-2)).toEqual([["live", "T1"], ["throttled", "T2"]]);
  });

  test("묶인 탭이 사라졌으면(tab_gone) 이 세션의 남은 탭에 다시 묶어 한 번 더 한다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    await h.center.open(SESSION, "http://localhost:5173/b", { newTab: true });
    h.cli.targets = h.cli.targets.filter((target) => target.targetId !== "T2");
    h.cli.bound.delete(name);
    const reply = await h.center.run(SESSION, ["snapshot"]);
    expect(reply.success).toBe(true);
    expect(h.cli.bound.get(name)).toBe("T1");
  });

  test("Chrome 이 내려갔으면 다시 띄우고 새 빈 탭에서 한 번 더 한다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    h.cli.hostAlive = false;
    h.cli.cdp = "ws://127.0.0.1:9001/devtools/browser/two";
    const reply = await h.center.run(SESSION, ["snapshot"]);
    expect(reply.success).toBe(true);
    expect(h.cli.hostLaunches).toBe(2);
    expect(h.cli.calls.findLast((args) => args.includes("new"))).toEqual(["--session", name, "--cdp", "ws://127.0.0.1:9001/devtools/browser/two", "--pin-tab", "tab", "new", "--", "about:blank"]);
  });

  test("도구나 Chrome 이 없으면 준비 상태가 그 까닭을 말하고, 확장은 도구 없이 설치를 알리라는 한 줄만 얹는다", () => {
    const missing = make({ ready: { binary: true, chrome: false } });
    expect(missing.center.refreshStatus()).toMatchObject({ state: "missing", title: "Chrome for Testing 이 없습니다" });
    expect(missing.published.find((entry) => entry.topic === BROWSER_STATUS_TOPIC)?.value).toMatchObject({ state: "missing" });
    const extension = new BrowserExtension(missing.center, { previews: { autoVerify: () => true } as never });
    const contribution = extension.contribute({ sessionID: SESSION, cwd: "/repo" });
    expect(Object.keys(contribution)).toEqual(["systemPrompt"]);
    expect(contribution.systemPrompt).toContain("not installed yet");
    const ready = make();
    expect((ready.center.refreshStatus() as BrowserStatusValue).state).toBe("ready");
  });

  test("세션이 닫히면 그 세션의 탭을 닫고 agent-browser 세션을 끝낸다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    await h.center.open(OTHER, "https://example.com");
    h.center.retain(new Set([OTHER]));
    await new Promise((done) => setTimeout(done, 10));
    expect(h.cli.of(name).slice(-2)).toEqual([["tab", "close", "t1"], ["close"]]);
    expect(h.cli.targets.map((target) => target.targetId)).toEqual(["HOST", "T2"]);
  });
});

describe("도구와 관문", () => {
  test("열기는 이 세션의 탭에서 하고 패널을 열라고 알린다 — http(s) 가 아니면 열지 않는다", async () => {
    const h = make();
    const opened = await h.call("browser_open", { url: "localhost:5173" });
    expect(opened.text).toContain("Opened http://localhost:5173/ in tab t1");
    expect(h.emitted).toEqual([browserOpenTopic(SESSION)]);
    expect((await h.call("browser_open", { url: "file:///etc/hosts" })).isError).toBe(true);
    expect((await h.call("browser_tabs")).text).toBe("t1 (active) (untitled) — http://localhost:5173/");
  });

  test("snapshot 은 주소와 ref 트리를, 조작은 다시 읽으라는 말을 돌려준다 — -로 시작하는 값은 플래그로 읽히지 않게 둔다", async () => {
    const h = make();
    await h.call("browser_open", { url: "http://localhost:3000" });
    expect((await h.call("browser_snapshot")).text).toBe("URL: http://localhost:3000/\n\n- button \"Save\" [ref=e1]");
    expect((await h.call("browser_fill", { target: "@e2", text: "--x" })).text).toContain("Filled @e2.");
    expect(h.cli.of(name).at(-2)).toEqual(["fill", "@e2", "--", "--x"]);
    h.cli.replies.set("eval", () => ok({ result: { a: 1 } }));
    expect((await h.call("browser_eval", { expression: "-1" })).text).toBe("{\n  \"a\": 1\n}");
    expect(h.cli.of(name).at(-2)).toEqual(["eval", " -1"]);
  });

  test("이 기기의 쪽은 묻지 않고, 바깥 사이트는 여는 것은 권한 모드에 맡기고 조작은 관문이 묻는다", async () => {
    const h = make();
    const gate = browserGate(SESSION, h.center);
    await h.call("browser_open", { url: "http://localhost:5173" });
    expect(browserAutoAllowed(SESSION, h.center, "mcp__browser__browser_click", { target: "@e1" })).toBe(true);
    expect(gate.decide({ toolName: "mcp__browser__browser_click", input: {} })).toBeUndefined();
    expect(browserAutoAllowed(SESSION, h.center, "mcp__browser__browser_open", { url: "https://mail.example.com" })).toBe(false);

    await h.center.open(SESSION, "https://mail.example.com");
    expect(browserAutoAllowed(SESSION, h.center, "mcp__browser__browser_snapshot", {})).toBe(true);
    expect(browserAutoAllowed(SESSION, h.center, "mcp__browser__browser_click", { target: "@e1" })).toBe(false);
    expect(gate.decide({ toolName: "mcp__browser__browser_fill", input: {} })).toMatchObject({ kind: "ask", reason: expect.stringContaining("「mail.example.com」") });
    expect(gate.decide({ toolName: "mcp__browser__browser_fill", input: {}, mode: SESSION_MODE.bypass })).toBeUndefined();
    expect(gate.decide({ toolName: "mcp__browser__browser_snapshot", input: {} })).toBeUndefined();

    h.center.allowDomain("example.com", true);
    expect(h.saved()).toEqual(["example.com"]);
    expect(h.session()!.trusted).toBe(true);
    expect(gate.decide({ toolName: "mcp__browser__browser_fill", input: {} })).toBeUndefined();
    expect(browserAutoAllowed(SESSION, h.center, "mcp__browser__browser_open", { url: "https://docs.example.com/a" })).toBe(true);
  });

  test("요소 고르기는 쪽에 듣는 것을 심고 짧게 되묻는다 — 오래 기다리는 eval 로 세션의 줄을 막지 않는다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    let polls = 0;
    h.cli.replies.set("eval", (rest) => {
      if (rest[1]!.includes("__soguemPickStop = () =>")) return ok({ result: true });
      polls += 1;
      return ok({ result: polls < 3 ? { state: "picking" } : { state: "done", value: { selector: "#save", html: "<button id=\"save\">", text: "Save" } } });
    });
    expect(await h.center.pick(SESSION)).toEqual({ url: "http://localhost:5173", selector: "#save", html: "<button id=\"save\">", text: "Save" });
    expect(polls).toBe(3);
  });

  test("브라우저를 쓰라는 말은 크롬이라고 불러도 이 도구로 가게 한다 — 읽고 누르는 한 바퀴의 도구는 처음부터 싣는다", () => {
    const h = make();
    const prompt = new BrowserExtension(h.center, { previews: { autoVerify: () => false } as never }).contribute({ sessionID: SESSION, cwd: "/repo" }).systemPrompt ?? "";
    expect(prompt).toContain("also when they say Chrome");
    expect(prompt).toContain("not a browser CLI through the shell (agent-browser");
    const loaded = browserMcpServer(SESSION, h.center).tools.filter((each) => each.alwaysLoad === true).map((each) => each.name);
    expect(loaded).toEqual(["browser_tabs", "browser_open", "browser_snapshot", "browser_screenshot", "browser_click", "browser_fill", "browser_type", "browser_press"]);
  });

  test("autoVerify 가 켜진 자리면 바꾼 뒤 브라우저로 확인하라는 규칙을 잇는다", () => {
    const h = make();
    const on = new BrowserExtension(h.center, { previews: { autoVerify: () => true } as never }).contribute({ sessionID: SESSION, cwd: "/repo" });
    expect(Object.keys(on.mcpServers ?? {})).toEqual(["browser"]);
    expect(on.systemPrompt).toContain("verify it in the built-in browser");
    const off = new BrowserExtension(h.center, { previews: { autoVerify: () => false } as never }).contribute({ sessionID: SESSION, cwd: "/repo" });
    expect(off.systemPrompt).not.toContain("verify it in the built-in browser");
  });
});

describe("화면 흐름", () => {
  test("daemon 의 흐름에 붙어 프레임을 바이너리로 풀어 옮기고, 못 따라오는 패널에는 버린다", async () => {
    const h = make();
    await h.center.open(SESSION, "http://localhost:5173");
    const peer = new FakePeer();
    const stream = await h.center.openScreen({ session: SESSION }, peer);
    await new Promise((done) => setTimeout(done, 5));
    const socket = h.sockets[0]!;
    expect(socket.url).toBe("ws://127.0.0.1:7001/?maxFps=30");
    socket.push({ type: "frame", seq: 1, data: Buffer.from([0xff, 0xd8, 0xff]).toString("base64"), metadata: { deviceWidth: 820, deviceHeight: 600 } });
    expect(decodeBrowserFrame(peer.frames[0]!)).toEqual({ width: 820, height: 600, jpeg: new Uint8Array([0xff, 0xd8, 0xff]) });
    peer.backlog = 10_000_000;
    socket.push({ type: "frame", seq: 2, data: "AAAA", metadata: { deviceWidth: 820, deviceHeight: 600 } });
    expect(peer.frames).toHaveLength(1);

    stream.message?.(JSON.stringify({ type: "mouse", event: "mousePressed", x: 10, y: 20, button: "left", clickCount: 1 }));
    stream.message?.(JSON.stringify({ type: "text", text: "한글" }));
    stream.message?.(JSON.stringify({ type: "mouse", event: "dragStart", x: 1, y: 1 }));
    expect(socket.sent).toEqual([
      { type: "input_mouse", eventType: "mousePressed", x: 10, y: 20, button: "left", clickCount: 1, modifiers: 0 },
      { type: "input_insert_text", text: "한글" },
    ]);

    stream.message?.(JSON.stringify({ type: "viewport", width: 500, height: 700, scale: 2 }));
    stream.message?.(JSON.stringify({ type: "viewport", width: 520, height: 700, scale: 2 }));
    await new Promise((done) => setTimeout(done, 20));
    expect(h.cli.of(name).filter((args) => args[0] === "set")).toEqual([["set", "viewport", "520", "700", "2"]]);

    socket.push({ type: "tabs", tabs: [{ tabId: "t1", targetId: "HOST", url: "about:blank", title: "", active: false }, { tabId: "t2", targetId: "T1", url: "http://localhost:5173/next", title: "Next", active: true }] });
    expect(h.session()!.tabs).toEqual([{ id: "T1", title: "Next", url: "http://localhost:5173/next", active: true }]);

    stream.close?.();
    expect(socket.closed).toBe(true);
  });

  test("키·복사의 꼴을 agent-browser 의 글로 옮긴다", () => {
    expect(upstream({ type: "key", event: "keyDown", key: "a", code: "KeyA", text: "a", keyCode: 65, modifiers: 8 }))
      .toEqual({ type: "input_keyboard", eventType: "keyDown", key: "a", code: "KeyA", text: "a", windowsVirtualKeyCode: 65, modifiers: 8 });
    expect(upstream({ type: "key", event: "rawKeyDown", key: "a", code: "KeyA", keyCode: 65, modifiers: 4, commands: ["selectAll"] }))
      .toEqual({ type: "input_keyboard", eventType: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 4, commands: ["selectAll"] });
    expect(upstream({ type: "copy", cut: true })).toEqual({ type: "input_read_clipboard", cut: true });
  });
});
