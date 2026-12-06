import { describe, expect, test } from "bun:test";
import { mkdtempSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DESKTOP_STATUS_TOPIC, desktopOpenTopic, desktopSessionTopic, type DesktopSessionValue } from "../../../../shared/protocol/desktop.ts";
import { SESSION_MODE } from "../../../../shared/session/agent-protocol.ts";
import { DesktopCenter, isUnderRoots } from "../center.ts";
import { DesktopUnavailable, desktopArgs, parseEnvelope, type DesktopEnvelope, type DesktopRunning } from "../cli.ts";
import { desktopGate } from "../gate.ts";
import { DesktopExtension } from "../module.ts";
import { desktopAutoAllowed, desktopMcpServer } from "../tools.ts";

interface FakeApp { name: string; pid: number; bundle_id?: string; presentation?: string }

const ok = (command: string, data: unknown): DesktopEnvelope => ({ ok: true, command, data });
const failed = (command: string, code: string, message: string, details?: unknown): DesktopEnvelope => ({
  ok: false, command, error: { code, message, ...(details !== undefined ? { details } : {}), disposition: { delivery: "not_delivered", retry: "safe" } },
});

class FakeDesktop implements DesktopRunning {
  readonly calls: string[][] = [];
  apps: FakeApp[] = [];
  missing = false;
  access = "granted";
  sessions = 0;
  leftover: string[] = [];
  readonly replies = new Map<string, (args: string[]) => DesktopEnvelope>();
  launchable: Record<string, FakeApp> = {};

  async run(args: readonly string[]): Promise<DesktopEnvelope> {
    if (this.missing) throw new DesktopUnavailable();
    this.calls.push([...args]);
    const rest = args[0] === "--session" ? args.slice(2) : [...args];
    const command = rest[0]!;
    const custom = this.replies.get(command);
    if (custom !== undefined) return custom(rest);
    const option = (name: string) => rest.find((arg) => arg.startsWith(`--${name}=`))?.slice(name.length + 3);
    const positional = rest.includes("--") ? rest.slice(rest.indexOf("--") + 1) : [];
    switch (command) {
      case "status": return ok("status", { version: "1.3.1", permissions: { accessibility: { state: this.access } } });
      case "list-apps": return ok("list-apps", { apps: this.apps });
      case "launch": {
        const app = this.launchable[positional[0]!];
        if (app === undefined) return failed("launch", "APP_NOT_FOUND", `Application '${positional[0]}' was not found`);
        this.apps.push(app);
        return ok("launch", { app: app.name, pid: app.pid });
      }
      case "session":
        if (rest[1] === "start") return ok("session", { session_id: `run-${this.sessions += 1}` });
        if (rest[1] === "list") return ok("session", { sessions: this.leftover.map((session_id) => ({ session_id, ended_at: null })) });
        return ok("session", {});
      case "list-windows": return ok("list-windows", [{ id: "w-1", title: `${option("app")} 창` }]);
      case "snapshot": return ok("snapshot", {
        app: option("app"), snapshot_id: "s1", ref_count: 2,
        tree: { role: "window", name: "문서", children: [
          { role: "textfield", name: "제목", ref_id: "@s1:e1" },
          { role: "button", name: "저장", ref_id: "@s1:e2", children: [] },
        ] },
      });
      default: return ok(command, { action: command, disposition: { delivery: "delivered_unverified", retry: "unsafe" } });
    }
  }

  of(command: string): string[][] {
    return this.calls.map((args) => (args[0] === "--session" ? args.slice(2) : args)).filter((args) => args[0] === command);
  }
}

const SESSION = "SESSION-AAAA-0001";

function make(options: { executables?: Record<number, string>; roots?: string[] } = {}) {
  const cli = new FakeDesktop();
  const published: { topic: string; value: unknown }[] = [];
  const emitted: string[] = [];
  const dead = new Set<number>();
  const executables = options.executables ?? {};
  const center = new DesktopCenter({
    cli,
    publish: (topic, value) => { published.push({ topic, value }); },
    emit: (topic) => { emitted.push(topic); },
    executableOf: async (pid) => executables[pid],
    alive: (pid) => !dead.has(pid),
    now: () => new Date("2026-11-26T03:00:00Z"),
  });
  center.track(SESSION, options.roots ?? []);
  const server = desktopMcpServer(SESSION, center);
  const call = async (name: string, args: Record<string, unknown> = {}) => {
    const result = await server.tools.find((tool) => tool.name === name)!.call(args);
    return { text: result.content.map((part) => (part.type === "text" ? part.text : "")).join(""), isError: result.isError === true };
  };
  const session = () => published.findLast((entry) => entry.topic === desktopSessionTopic(SESSION))?.value as DesktopSessionValue | undefined;
  return { cli, center, server, call, published, emitted, dead, executables, session };
}

const slack: FakeApp = { name: "Slack", pid: 100, bundle_id: "com.tinyspeck.slackmacgap", presentation: "foreground" };

describe("명령 줄", () => {
  test("옵션은 값에 붙이고 위치 인자는 -- 뒤에 둔다 — 값이 플래그로 읽히지 않는다", () => {
    expect(desktopArgs(["type"], { interval_ms: 20, timeout_ms: undefined }, ["@s1:e1", "--headed"])).toEqual(["type", "--interval-ms=20", "--", "@s1:e1", "--headed"]);
    expect(desktopArgs(["snapshot"], { app: "--force", interactive_only: true, compact: false, states: ["a=true", "b=false"] }))
      .toEqual(["snapshot", "--app=--force", "--interactive-only", "--states=a=true", "--states=b=false"]);
  });

  test("답의 모양이 아니면 읽지 않는다", () => {
    expect(parseEnvelope("{\"ok\":true,\"command\":\"status\",\"data\":{}}")).toEqual({ ok: true, command: "status", data: {} });
    expect(parseEnvelope("{\"ok\":false,\"command\":\"click\",\"error\":{\"code\":\"STALE_REF\",\"message\":\"gone\"}}")?.ok).toBe(false);
    expect(parseEnvelope("error: unexpected argument")).toBeUndefined();
    expect(parseEnvelope("{\"ok\":false}")).toBeUndefined();
  });
});

describe("붙이고 떼기", () => {
  test("떠 있는 앱은 띄우지 않고 붙인다 — 번들 ID 로도 찾고, 세션이 붙이면 패널을 열라고 알린다", async () => {
    const h = make();
    h.cli.apps = [slack];
    const reply = await h.call("desktop_attach", { app: "com.tinyspeck.slackmacgap" });
    expect(reply.isError).toBe(false);
    expect(reply.text).toContain("Attached Slack (actions ask the user each time)");
    expect(reply.text).toContain("w-1");
    expect(h.cli.of("launch")).toEqual([]);
    expect(h.cli.of("session")[0]).toEqual(["session", "start", `--name=soguem-${SESSION.slice(0, 8)}`, "--no-trace", "--cursor"]);
    expect(h.emitted).toEqual([desktopOpenTopic(SESSION)]);
    expect(h.session()!.apps).toEqual([{ key: "slack", name: "Slack", running: true, policy: "조작할 때마다 묻습니다." }]);
    expect(h.session()!.activity[0]).toMatchObject({ label: "앱 붙임", app: "Slack", tone: "neutral" });
  });

  test("떠 있지 않으면 뒤에서 띄운다 — 포커스를 가져오지 않는다. activate 일 때만 앞으로 가져온다", async () => {
    const h = make();
    h.cli.launchable = { Notes: { name: "메모", pid: 200, presentation: "foreground" } };
    expect((await h.call("desktop_attach", { app: "Notes" })).text).toContain("Launched and attached 메모");
    expect(h.cli.of("launch")).toEqual([["launch", "--timeout=30000", "--", "Notes"]]);
    await h.call("desktop_attach", { app: "메모", activate: true });
    expect(h.cli.of("launch")[1]).toEqual(["launch", "--activate", "--timeout=30000", "--", "메모"]);
    h.cli.apps.push(slack);
    await h.center.attach(SESSION, "Slack");
    expect(h.emitted).toEqual([desktopOpenTopic(SESSION)]);
  });

  test("없는 앱은 까닭과 함께 거절한다", async () => {
    const h = make();
    const reply = await h.call("desktop_attach", { app: "Nope" });
    expect(reply).toEqual({ text: "「Nope」 앱을 띄우지 못했습니다: Application 'Nope' was not found", isError: true });
  });

  test("붙이지 않은 앱은 읽지 못한다 — 무엇을 할지 적어 거절한다", async () => {
    const h = make();
    h.cli.apps = [slack, { name: "Finder", pid: 300, presentation: "foreground" }];
    expect(await h.call("desktop_snapshot", {})).toEqual({ text: "이 세션에 붙인 앱이 없습니다. 먼저 desktop_attach 로 앱을 붙이십시오.", isError: true });
    await h.call("desktop_attach", { app: "Slack" });
    const other = await h.call("desktop_snapshot", { app: "Finder" });
    expect(other.isError).toBe(true);
    expect(other.text).toContain("「Finder」 는 이 세션에 붙인 앱이 아닙니다(붙인 앱: Slack)");
    expect(h.cli.of("snapshot")).toEqual([]);
    expect((await h.call("desktop_snapshot", { interactive_only: true })).isError).toBe(false);
    expect(h.cli.calls.at(-1)).toEqual(["--session", "run-1", "snapshot", "--app=Slack", "--interactive-only"]);
    await h.call("desktop_attach", { app: "Finder" });
    expect((await h.call("desktop_list_windows", {})).text).toBe("붙인 앱이 여럿입니다(Slack, Finder). app 에 하나를 적으십시오.");
  });

  test("목록은 창을 가진 앱만 이름 순으로 내고 붙인 것을 표시한다", async () => {
    const h = make();
    h.cli.apps = [slack, { name: "Finder", pid: 300, presentation: "foreground" }, { name: "Dock", pid: 301, presentation: "background" }, { name: "helper", pid: 302 }];
    await h.center.attach(SESSION, "Slack");
    expect(await h.center.choices(SESSION)).toEqual([{ name: "Finder", attached: false }, { name: "Slack", attached: true }]);
    expect((await h.call("desktop_list_apps")).text).toBe("- Finder\n- Slack — attached");
  });
});

describe("ref 의 범위", () => {
  test("ref 는 붙인 앱에서 찍은 snapshot 의 것만 받는다 — 뗀 앱의 ref 로는 조작하지 못한다", async () => {
    const h = make();
    h.cli.apps = [slack];
    await h.call("desktop_attach", { app: "Slack" });
    const unknown = await h.call("desktop_click", { ref_id: "@zz9:e1" });
    expect(unknown.isError).toBe(true);
    expect(unknown.text).toContain("desktop_snapshot 을 다시 찍어");
    expect(h.cli.of("click")).toEqual([]);

    await h.call("desktop_snapshot", {});
    expect((await h.call("desktop_click", { ref_id: "@s1:e2" })).isError).toBe(false);
    expect(h.cli.calls.at(-1)).toEqual(["--session", "run-1", "click", "--", "@s1:e2"]);
    expect(h.session()!.activity[0]).toMatchObject({ label: "누름 · 버튼 「저장」", app: "Slack", tone: "neutral" });

    await h.call("desktop_detach", { app: "Slack" });
    expect((await h.call("desktop_click", { ref_id: "@s1:e2" })).isError).toBe(true);
    expect(h.cli.of("click")).toHaveLength(1);
  });

  test("입력한 글은 위치 인자로 가고 최근 조작에는 길이만 남는다", async () => {
    const h = make();
    h.cli.apps = [slack];
    await h.call("desktop_attach", { app: "Slack" });
    await h.call("desktop_snapshot", {});
    await h.call("desktop_type", { ref_id: "@s1:e1", text: "--headed 비밀" });
    expect(h.cli.calls.at(-1)).toEqual(["--session", "run-1", "type", "--", "@s1:e1", "--headed 비밀"]);
    expect(h.session()!.activity[0]!.label).toBe("입력 · 입력칸 「제목」 · 11자");
    await h.call("desktop_press", { combo: "cmd+s" });
    expect(h.cli.calls.at(-1)).toEqual(["--session", "run-1", "press", "--app=Slack", "--", "cmd+s"]);
    expect(h.session()!.activity[0]!.label).toBe("키 · cmd+s");
  });

  test("실패한 조작은 답을 그대로 돌려주고 까닭을 남긴다", async () => {
    const h = make();
    h.cli.apps = [slack];
    await h.call("desktop_attach", { app: "Slack" });
    await h.call("desktop_snapshot", {});
    h.cli.replies.set("click", () => failed("click", "STALE_REF", "The element is gone"));
    const reply = await h.call("desktop_click", { ref_id: "@s1:e2" });
    expect(reply.isError).toBe(true);
    expect(JSON.parse(reply.text)).toMatchObject({ ok: false, error: { code: "STALE_REF", disposition: { retry: "safe" } } });
    expect(h.session()!.activity[0]).toMatchObject({ tone: "error", detail: "STALE_REF: The element is gone" });
  });

  test("너무 큰 답은 싣지 않고 좁히는 법을 알린다", async () => {
    const h = make();
    h.cli.apps = [slack];
    await h.call("desktop_attach", { app: "Slack" });
    h.cli.replies.set("snapshot", () => ok("snapshot", { snapshot_id: "s2", tree: { role: "window", name: "x".repeat(70_000) } }));
    const reply = await h.call("desktop_snapshot", {});
    expect(reply.isError).toBe(true);
    expect(reply.text).toContain("skeleton: true");
  });

  test("안내 읽기와 그냥 기다리기는 agent-desktop 의 세션을 열지 않는다", async () => {
    const h = make();
    h.cli.replies.set("skills", () => ok("skills", { content: "# agent-desktop" }));
    expect(await h.call("desktop_skills_get", { name: "desktop" })).toEqual({ text: "# agent-desktop", isError: false });
    await h.call("desktop_wait", { ms: 50 });
    expect(h.cli.calls).toEqual([["skills", "get", "--", "desktop"], ["wait", "--", "50"]]);
    expect((await h.call("desktop_wait", { ms: 50, text: "저장됨" })).text).toContain("exactly one");
  });
});

describe("묻는 기준", () => {
  const bypass = SESSION_MODE.bypass;

  test("개발 빌드가 아닌 앱의 조작은 묻는다 — 권한 건너뛰기에서는 묻지 않는다", async () => {
    const h = make({ executables: { 100: "/Applications/Slack.app/Contents/MacOS/Slack" }, roots: ["/repo"] });
    h.cli.apps = [slack];
    await h.call("desktop_attach", { app: "Slack" });
    await h.call("desktop_snapshot", {});
    const gate = desktopGate(SESSION, h.center);
    const click = { toolName: "mcp__desktop__desktop_click", input: { ref_id: "@s1:e2" } };
    expect(gate.decide({ ...click, mode: "default" })).toEqual({ kind: "ask", reason: "「Slack」 조작 — 데스크톱 앱의 조작은 바깥에 글을 쓸 수 있어 묻습니다." });
    expect(gate.decide({ toolName: "mcp__desktop__desktop_press", input: { combo: "return" }, mode: "acceptEdits" })?.kind).toBe("ask");
    expect(gate.decide({ toolName: "mcp__desktop__desktop_close_app", input: {} })?.kind).toBe("ask");
    expect(gate.decide({ ...click, mode: bypass })).toBeUndefined();
    expect(gate.decide({ toolName: "mcp__desktop__desktop_snapshot", input: {} })).toBeUndefined();
    expect(gate.decide({ toolName: "Bash", input: { command: "ls" } })).toBeUndefined();
    expect(gate.decide({ toolName: "mcp__desktop__desktop_click", input: { ref_id: "@nope:e1" } })).toEqual({
      kind: "ask", reason: "데스크톱 앱을 조작하는 도구는 바깥에 글을 쓸 수 있어 묻습니다.",
    });
  });

  test("세션의 작업 폴더 아래에서 뜬 앱은 조작을 권한 모드에 맡긴다 — 프로세스가 바뀌면 다시 가린다", async () => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), "soguem-feature-desktop-")));
    mkdirSync(join(root, "build", "My.app", "Contents", "MacOS"), { recursive: true });
    const binary = join(root, "build", "My.app", "Contents", "MacOS", "My");
    writeFileSync(binary, "");
    const h = make({ executables: { 500: binary }, roots: [root] });
    h.cli.apps = [{ name: "My", pid: 500, presentation: "foreground" }];
    expect((await h.call("desktop_attach", { app: "My" })).text).toContain("a build from this session's folder");
    expect(h.session()!.apps[0]).toMatchObject({ detail: "개발 빌드", policy: "조작은 세션의 권한 모드를 따릅니다." });
    await h.call("desktop_snapshot", {});
    const gate = desktopGate(SESSION, h.center);
    const click = { toolName: "mcp__desktop__desktop_click", input: { ref_id: "@s1:e2" }, mode: "default" };
    expect(gate.decide(click)).toBeUndefined();

    h.dead.add(500);
    expect(gate.decide(click)?.kind).toBe("ask");
    h.cli.apps = [{ name: "My", pid: 501, presentation: "foreground" }];
    h.executables[501] = "/Applications/My.app/Contents/MacOS/My";
    await h.call("desktop_snapshot", {});
    expect(h.session()!.apps[0]).toMatchObject({ running: true, policy: "조작할 때마다 묻습니다." });
    expect(gate.decide(click)?.kind).toBe("ask");
    h.dead.add(501);
    h.cli.apps = [{ name: "My", pid: 502, presentation: "foreground" }];
    h.executables[502] = binary;
    await h.call("desktop_snapshot", {});
    expect(gate.decide(click)).toBeUndefined();
    h.dead.add(502);
    h.cli.apps = [];
    await h.center.choices(SESSION);
    expect(h.session()!.apps[0]).toMatchObject({ running: false, detail: "실행 중 아님" });
  });

  test("폴더 판정은 경로의 앞머리가 아니라 폴더 경계로 한다", () => {
    expect(isUnderRoots("/repo/build/App", ["/repo"])).toBe(true);
    expect(isUnderRoots("/repo-other/build/App", ["/repo"])).toBe(false);
    expect(isUnderRoots("/Applications/App", ["/"])).toBe(false);
    expect(isUnderRoots("/repo/build/App", [])).toBe(false);
  });

  test("읽기와 떼기, 이미 붙인 앱을 다시 붙이는 것만 묻지 않는다", async () => {
    const h = make();
    h.cli.apps = [slack];
    const allowed = (name: string, input?: unknown) => desktopAutoAllowed(SESSION, h.center, `mcp__desktop__${name}`, input);
    for (const name of ["desktop_snapshot", "desktop_find", "desktop_get", "desktop_is", "desktop_list_apps", "desktop_list_windows", "desktop_wait", "desktop_skills_get", "desktop_detach"]) {
      expect(`${name}:${allowed(name)}`).toBe(`${name}:true`);
    }
    for (const name of ["desktop_click", "desktop_type", "desktop_press", "desktop_close_app", "desktop_select"]) expect(`${name}:${allowed(name)}`).toBe(`${name}:false`);
    expect(allowed("desktop_attach", { app: "Slack" })).toBe(false);
    await h.center.attach(SESSION, "Slack");
    expect(allowed("desktop_attach", { app: "slack" })).toBe(true);
    expect(allowed("desktop_attach", { app: "Slack", activate: true })).toBe(false);
    expect(desktopAutoAllowed(SESSION, h.center, "mcp__device__device_tap", {})).toBe(false);
  });
});

describe("세션에 얹는 것", () => {
  test("실행 파일을 받은 뒤에 뜨는 세션에만 도구·관문·사용 규칙을 얹는다", () => {
    const h = make();
    let installed = false;
    const extension = new DesktopExtension(h.center, () => installed);
    expect(extension.contribute({ sessionID: "S1", cwd: "/repo" })).toEqual({});
    installed = true;
    const contribution = extension.contribute({ sessionID: "S1", cwd: "/repo", worktreeOf: "/origin" });
    expect(Object.keys(contribution.mcpServers ?? {})).toEqual(["desktop"]);
    expect(contribution.gates).toHaveLength(1);
    expect(contribution.systemPrompt).toContain("desktop_attach");
    const tools = contribution.mcpServers!.desktop!.tools;
    expect(tools.filter((tool) => tool.alwaysLoad === true).map((tool) => tool.name)).toEqual(["desktop_attach"]);
    expect(tools.map((tool) => tool.name)).toContain("desktop_click");
    for (const absent of ["desktop_screenshot", "desktop_mouse_click", "desktop_clipboard_get", "desktop_launch", "desktop_batch", "desktop_sandbox_exec"]) {
      expect(tools.map((tool) => tool.name)).not.toContain(absent);
    }
    expect(extension.contribute({})).toEqual({});
  });
});

describe("수명", () => {
  test("닫힌 세션의 agent-desktop 세션을 끝내고 지운다 — 띄우는 중인 세션은 거두지 않는다", async () => {
    const h = make();
    h.cli.apps = [slack];
    await h.center.attach(SESSION, "Slack");
    h.center.retain(new Set(["OTHER"]));
    expect(h.center.session(SESSION).apps).toHaveLength(1);
    h.center.retain(new Set([SESSION]));
    h.center.retain(new Set());
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(h.cli.of("session").slice(1)).toEqual([["session", "end", "--", "run-1"], ["session", "gc", "--ended"]]);
    expect(h.center.session(SESSION).apps).toEqual([]);
  });

  test("기동 때 앞선 실행이 남긴 세션을 끝낸다", async () => {
    const h = make();
    h.cli.leftover = ["run-old-1", "run-old-2"];
    await h.center.sweep();
    expect(h.cli.of("session")).toEqual([["session", "list"], ["session", "end", "--", "run-old-1"], ["session", "end", "--", "run-old-2"], ["session", "gc", "--ended"]]);
  });

  test("밖에서 끝난 세션이면 새로 열어 한 번 더 한다", async () => {
    const h = make();
    h.cli.apps = [slack];
    await h.call("desktop_attach", { app: "Slack" });
    let first = true;
    h.cli.replies.set("snapshot", (args) => {
      if (!first) return ok("snapshot", { app: "Slack", snapshot_id: "s9", tree: {} });
      first = false;
      return failed(args[0]!, "INVALID_ARGS", "Session 'run-1' has ended", { kind: "session_ended" });
    });
    expect((await h.call("desktop_snapshot", {})).isError).toBe(false);
    expect(h.cli.calls.at(-1)!.slice(0, 2)).toEqual(["--session", "run-2"]);
  });

  test("커서 표시는 세션이 열려 있으면 그 자리에서 바꾼다", async () => {
    const h = make();
    await h.center.setCursor(SESSION, false);
    expect(h.cli.calls).toEqual([]);
    h.cli.apps = [slack];
    await h.center.attach(SESSION, "Slack");
    expect(h.cli.of("session")[0]).toEqual(["session", "start", `--name=soguem-${SESSION.slice(0, 8)}`, "--no-trace"]);
    await h.center.setCursor(SESSION, true);
    expect(h.cli.calls.at(-1)).toEqual(["--session", "run-1", "cursor-overlay", "enable"]);
    expect(h.session()!.cursor).toBe(true);
  });

  test("준비 상태 — 도구가 없다·권한이 없다·준비됐다", async () => {
    const h = make();
    h.cli.missing = true;
    expect(await h.center.refreshStatus()).toEqual({ state: "missing", title: "agent-desktop 가 없습니다", detail: "설정의 준비 상태에서 설치해 주십시오." });
    h.cli.missing = false;
    h.cli.access = "denied";
    expect(await h.center.refreshStatus()).toMatchObject({ state: "denied", title: "손쉬운 사용 권한이 없습니다", version: "1.3.1" });
    h.cli.access = "granted";
    expect(await h.center.refreshStatus()).toEqual({ state: "ready", version: "1.3.1" });
    expect(h.published.filter((entry) => entry.topic === DESKTOP_STATUS_TOPIC)).toHaveLength(3);
  });
});
