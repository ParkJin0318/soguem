import { describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { TESTED_VERSIONS, compareVersions, versionSection, versionStatus } from "../agents/versions.ts";
import { agySessionStore } from "../agy/store.ts";
import { claudeAgent } from "../claude/agent.ts";
import { projectDirectoryName } from "../claude/history.ts";
import { claudeSessionStore } from "../claude/store.ts";
import { readClaudeSubagents } from "../claude/transcript.ts";
import { AgentSession } from "../session/agent-session.ts";
import { askBare } from "../session/bare.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { agentErrorCode } from "../connection/errors.ts";
import { GateHooks } from "../gate/gate-hooks.ts";
import { mcpServerOf, toolPolicyDecision, wireSession } from "../session/wiring.ts";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";
import { createToolServer, tool, toolText } from "../tools/tool-server.ts";
import { Agents } from "../agents/agents.ts";
import type { AgentDefinition } from "../agents/agent.ts";
import type { AgentConnection } from "../connection/connection.ts";
import { probeAgentOptions } from "../models/probe.ts";
import { probePlanUsage } from "../models/usage.ts";
import { HeadlessRunner } from "../run/headless-runner.ts";
import { LiveSessionController } from "../session/live-session-controller.ts";
import { FakeAgent, until } from "./fake-agent.ts";
import { mcpRequest } from "./mcp-call.ts";

describe("세션의 배선", () => {
  test("앱 도구와 관문을 한 열쇠로 걸고 한 번에 거둔다", async () => {
    const endpoints = new McpHttpEndpoints(() => "http://soguem-test.invalid");
    const gates = new GateHooks();
    const asked: string[] = [];
    const wiring = wireSession({
      key: "s1", env: { SOGUEM_CLI_BIN: "/opt/soguem" }, endpoints, gates,
      servers: [createToolServer({ name: "turn", tools: [tool("ping", "ping", {}, async () => toolText("pong"))] })],
      gate: { judge: (call) => (call.toolName === "Bash" ? { kind: "ask", reason: "발신입니다" } : undefined), asked: (_call, reason) => asked.push(reason) },
    });
    expect(wiring.spec.mcpServers.map((server) => server.name)).toEqual(["turn"]);
    expect(wiring.spec.gateCommand).toBe("'/opt/soguem'");
    expect(wiring.spec.gate?.({ toolName: "Bash", input: { command: "gh pr comment" } })).toEqual({ kind: "ask", reason: "발신입니다" });
    expect(gates.answer("s1", "claude", { tool_name: "Bash", tool_input: { command: "gh pr comment" } })).toMatchObject({ hookSpecificOutput: { permissionDecision: "ask" } });
    expect(asked).toEqual(["발신입니다", "발신입니다"]);
    expect((await mcpRequest(wiring.spec.mcpServers[0]!, { jsonrpc: "2.0", id: 1, method: "ping" }, { endpoints })).status).toBe(200);
    wiring.release();
    wiring.release();
    expect((await mcpRequest(wiring.spec.mcpServers[0]!, { jsonrpc: "2.0", id: 2, method: "ping" }, { endpoints })).status).toBe(404);
    expect(JSON.stringify(gates.answer("s1", "claude", { tool_name: "Bash" }))).toContain("찾지 못해");
  });

  test("명세의 도구 정책은 관문의 판정보다 먼저 막는다 — 실행 인자로 도구를 빼지 못하는 에이전트도 같은 답을 받는다", () => {
    const gates = new GateHooks();
    const wiring = wireSession({
      key: "s2", env: {}, endpoints: new McpHttpEndpoints(() => undefined), gates, resolveExecutable: () => undefined,
      gate: { judge: () => undefined }, tools: { deniedTools: ["mcp__linear__create_issue"], noBuiltinTools: true },
    });
    expect(wiring.spec.gate?.({ toolName: "Bash", input: {} })).toMatchObject({ kind: "deny" });
    expect(wiring.spec.gate?.({ toolName: "mcp__linear__create_issue", input: {} })).toMatchObject({ kind: "deny" });
    expect(wiring.spec.gate?.({ toolName: "mcp__result__submit_result", input: {} })).toBeUndefined();
    expect(wiring.spec.gateCommand).toBe("'soguem'");
    expect(toolPolicyDecision({}, "Bash")).toBeUndefined();
    wiring.release();
  });

  test("세션에 실은 앱 서버의 스위치 — 꺼 둔 서버의 호출은 관문이 먼저 거절하고, 켜면 다시 지나간다", async () => {
    const gates = new GateHooks();
    const judged: string[] = [];
    const endpoints = new McpHttpEndpoints(() => "http://soguem-test.invalid");
    const wiring = wireSession({
      key: "s4", env: {}, endpoints, gates, resolveExecutable: () => undefined,
      servers: [createToolServer({ name: "turn", tools: [tool("ping", "ping", {}, async () => toolText("pong"))] })],
      gate: { judge: (call) => { judged.push(call.toolName); return undefined; } },
    });
    expect(wiring.servers.names).toEqual(["turn"]);
    expect(wiring.servers.enabled("turn")).toBe(true);
    expect(wiring.servers.reached("turn")).toBe(false);
    await mcpRequest(wiring.spec.mcpServers[0]!, { jsonrpc: "2.0", id: 1, method: "initialize", params: {} }, { endpoints });
    expect(wiring.servers.reached("turn")).toBe(true);
    expect(wiring.spec.gate?.({ toolName: "mcp__turn__ping", input: {} })).toBeUndefined();
    expect(wiring.servers.set("turn", false)).toBe(true);
    expect(wiring.servers.enabled("turn")).toBe(false);
    expect(wiring.spec.gate?.({ toolName: "mcp__turn__ping", input: {} })).toMatchObject({ kind: "deny", reason: expect.stringContaining("꺼져 있습니다") });
    expect(JSON.stringify(gates.answer("s4", "agy", { toolCall: { name: "mcp_turn_ping", args: {} } }))).toContain("꺼져 있습니다");
    expect(judged).toEqual(["mcp__turn__ping"]);
    expect(wiring.spec.gate?.({ toolName: "mcp__linear__create_issue", input: {} })).toBeUndefined();
    expect(wiring.spec.gate?.({ toolName: "Bash", input: {} })).toBeUndefined();
    expect(wiring.servers.set("turn", true)).toBe(true);
    expect(wiring.spec.gate?.({ toolName: "mcp__turn__ping", input: {} })).toBeUndefined();
    expect(wiring.servers.set("linear", false)).toBe(false);
    expect(mcpServerOf("mcp__my_server__do_it")).toBe("my_server");
    expect(mcpServerOf("Bash")).toBeUndefined();
    wiring.release();
  });

  test("훅 입력에 모드를 싣지 않는 에이전트의 호출에는 세션의 지금 모드를 채운다 — 권한 건너뛰기에서는 브라우저 도구도 묻지 않는다", () => {
    const gates = new GateHooks();
    let mode: string | undefined = "default";
    const seen: (string | undefined)[] = [];
    gates.register("s3", { judge: (call) => { seen.push(call.mode); return undefined; }, mode: () => mode });
    gates.judge("s3", { toolName: "Bash", input: {} });
    gates.judge("s3", { toolName: "Bash", input: {}, mode: "plan" });
    expect(seen).toEqual(["default", "plan"]);
    expect(gates.judge("s3", { toolName: "AgyBrowser", input: {} })).toMatchObject({ kind: "ask" });
    mode = "bypassPermissions";
    expect(gates.judge("s3", { toolName: "AgyBrowser", input: {} })).toBeUndefined();
  });

  test("판정해 끼어들지 않은 호출만 통과로 알린다 — 묻기·거절·던진 판정·읽지 못한 입력은 알리지 않는다", () => {
    const gates = new GateHooks();
    const passed: string[] = [];
    gates.register("s4", {
      judge: (call) => {
        if (call.toolName === "throws") throw new Error("고장");
        return call.toolName === "ask" || call.toolName === "deny" ? { kind: call.toolName, reason: "까닭" } : undefined;
      },
      passed: (call) => passed.push(call.toolName),
    });
    for (const toolName of ["Bash", "ask", "deny", "throws"]) gates.judge("s4", { toolName, input: {} });
    gates.answer("s4", "agy", { hookEventName: "PreToolUse" });
    gates.answer("s4", "agy", { hookEventName: "PreToolUse", toolCall: { name: "write_file", args: {} } });
    expect(passed).toEqual(["Bash", "write_file"]);
  });
});

describe("맨몸 기동", () => {
  const spec = { cwd: "/tmp", env: {}, executable: "/bin/claude" };

  test("훅·팩·도구 없이 띄워 묻고 내린다", async () => {
    const fake = new FakeAgent();
    const specs: unknown[] = [];
    const answer = await askBare({ definition: claudeAgent(), spec, connection: (bare) => { specs.push(bare); return fake; } }, (connection) => connection.options(), { ms: 1_000, message: "늦다" });
    expect(answer.modes.length).toBeGreaterThan(0);
    expect(specs[0]).toMatchObject({ bare: true, packs: [], mcpServers: [], agent: "claude" });
    expect(fake.isRunning).toBe(false);
  });

  test("시한을 넘기면 그 갈래의 오류로 던지고 프로세스를 내린다", async () => {
    const fake = new FakeAgent();
    const failure = await askBare({ definition: claudeAgent(), spec, connection: () => fake, timeoutMs: 20 }, () => new Promise<never>(() => undefined), { ms: 1_000, message: "늦다" })
      .then(() => undefined, (error: unknown) => error);
    expect(agentErrorCode(failure)).toBe("timeout");
    expect(fake.isRunning).toBe(false);
  });

  test("띄우는 자리는 세션의 코어다 — 세션을 열지 않고 묻고, 한 번 띄운 세션에는 다시 묻지 못한다", async () => {
    const fake = new FakeAgent();
    const definition = claudeAgent();
    const session = new AgentSession({
      id: "ask-1", agent: definition, connection: fake, claims: new SessionClaims(() => false),
      spec: { ...spec, agent: "claude", packs: [], mcpServers: [], additionalDirectories: [], bare: true },
    });
    const events: string[] = [];
    session.listen((event) => events.push(event.kind));
    const options = await session.ask((connection) => connection.options(), { ms: 1_000, message: "늦다" });
    expect(options.modes.length).toBeGreaterThan(0);
    expect(events).not.toContain("opened");
    expect(session.sessionID).toBeUndefined();
    expect(fake.opens).toEqual([]);
    expect(fake.isRunning).toBe(false);
    expect(agentErrorCode(await session.ask(async () => 1, { ms: 100, message: "늦다" }).then(() => undefined, (error: unknown) => error))).toBe("busy");
  });
});

describe("지난 세션 저장소", () => {
  function claudeHome(): { home: string; cwd: string; path: string } {
    const home = realpathSync(mkdtempSync(join(tmpdir(), "soguem-store-home-")));
    const cwd = realpathSync(mkdtempSync(join(tmpdir(), "soguem-store-cwd-")));
    const directory = join(home, ".claude", "projects", projectDirectoryName(cwd));
    mkdirSync(join(directory, "sess-1", "subagents"), { recursive: true });
    const line = (entry: Record<string, unknown>): string => JSON.stringify({ sessionId: "sess-1", ...entry });
    writeFileSync(join(directory, "sess-1.jsonl"), [
      line({ type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: "지난 질문" } }),
      line({ type: "assistant", uuid: "a1", parentUuid: "u1", message: { id: "msg_1", role: "assistant", content: [{ type: "text", text: "찾아볼게요" }] } }),
      line({ type: "assistant", uuid: "a2", parentUuid: "a1", message: { id: "msg_1", role: "assistant", content: [{ type: "tool_use", id: "toolu_agent", name: "Agent", input: { description: "코드 찾기", subagent_type: "Explore", prompt: "찾아라" } }] } }),
      line({ type: "user", uuid: "r1", parentUuid: "a2", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_agent", content: "찾았습니다" }] } }),
      line({ type: "assistant", uuid: "a3", parentUuid: "r1", message: { id: "msg_2", role: "assistant", content: [{ type: "text", text: "지난 답" }] } }),
      line({ type: "ai-title", aiTitle: "코드 찾기" }),
    ].join("\n") + "\n");
    const side = (entry: Record<string, unknown>): string => line({ isSidechain: true, agentId: "abc", ...entry });
    writeFileSync(join(directory, "sess-1", "subagents", "agent-abc.jsonl"), [
      side({ type: "user", uuid: "su1", parentUuid: null, message: { role: "user", content: "찾아라" } }),
      side({ type: "assistant", uuid: "sa1", parentUuid: "su1", message: { id: "msg_s1", role: "assistant", content: [{ type: "tool_use", id: "toolu_grep", name: "Grep", input: { pattern: "byStart" } }] } }),
      side({ type: "user", uuid: "sr1", parentUuid: "sa1", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_grep", content: "session-list.ts" }] } }),
      side({ type: "assistant", uuid: "sa2", parentUuid: "sr1", message: { id: "msg_s2", role: "assistant", content: [{ type: "text", text: "하위 에이전트의 보고" }] } }),
    ].join("\n") + "\n");
    writeFileSync(join(directory, "sess-1", "subagents", "agent-abc.meta.json"), JSON.stringify({ toolUseId: "toolu_agent", agentType: "Explore" }));
    return { home, cwd, path: join(directory, "sess-1.jsonl") };
  }

  test("Claude — 프로세스 없이 목록·정보·대화를 읽는다. 하위 에이전트의 대화는 띄운 호출 아래에 선다", () => {
    const { home, cwd, path } = claudeHome();
    const store = claudeSessionStore({ home });
    expect(store.list(cwd).map((entry) => [entry.sessionID, entry.title])).toEqual([["sess-1", "코드 찾기"]]);
    expect(store.info("sess-1", cwd)).toMatchObject({ sessionID: "sess-1", title: "코드 찾기", cwd });
    expect(store.info("없는-세션", cwd)).toBeUndefined();
    expect(store.read("없는-세션", cwd)).toBeUndefined();

    const subagents = readClaudeSubagents(path);
    expect(subagents.map((subagent) => [subagent.toolUseID, subagent.entries.length])).toEqual([["toolu_agent", 4]]);
    expect(subagents[0]!.entries.every((entry) => entry.parent_tool_use_id === "toolu_agent")).toBe(true);

    const updates = store.read("sess-1", cwd)!;
    const shape = updates.map((update) => {
      if (update.kind === "userText" || update.kind === "agentText") return `${update.kind}:${update.text}${"parentToolUseID" in update && update.parentToolUseID !== undefined ? `<${update.parentToolUseID}` : ""}`;
      if (update.kind === "toolCall") return `tool:${update.update.name ?? ""}:${update.update.status ?? ""}${update.update.parentToolUseID !== undefined ? `<${update.update.parentToolUseID}` : ""}`;
      return update.kind;
    });
    expect(shape).toEqual([
      "userText:지난 질문", "agentText:찾아볼게요", "tool:Agent:in_progress", "tool::completed", "agentText:지난 답",
      "tool:Grep:in_progress<toolu_agent", "tool::completed<toolu_agent", "agentText:하위 에이전트의 보고<toolu_agent",
      "sessionInfo",
    ]);
    const launch = updates.find((update) => update.kind === "toolCall" && update.update.name === "Agent");
    expect(launch?.kind === "toolCall" && launch.update.subagent).toEqual({ type: "Explore", task: "코드 찾기", prompt: "찾아라" });
  });

  test("Claude — 첫 말이 블록 배열로 적힌 대화도 제목을 얻고 그 폴더의 지난 대화로 잡힌다", () => {
    const home = realpathSync(mkdtempSync(join(tmpdir(), "soguem-store-home-")));
    const cwd = realpathSync(mkdtempSync(join(tmpdir(), "soguem-store-cwd-")));
    const directory = join(home, ".claude", "projects", projectDirectoryName(cwd));
    mkdirSync(directory, { recursive: true });
    const line = (entry: Record<string, unknown>): string => JSON.stringify({ sessionId: "sess-2", ...entry });
    writeFileSync(join(directory, "sess-2.jsonl"), [
      line({ type: "queue-operation", operation: "enqueue" }),
      line({ type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: [
        { type: "text", text: "<system-reminder>곁들인 글</system-reminder>" },
        { type: "text", text: "  배우기를 시작하자.\n둘째 줄" },
      ] } }),
      line({ type: "assistant", uuid: "a1", parentUuid: "u1", message: { id: "msg_1", role: "assistant", content: [{ type: "text", text: "네" }] } }),
      line({ type: "user", uuid: "r1", parentUuid: "a1", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_1", content: "결과" }] } }),
    ].join("\n") + "\n");
    writeFileSync(join(directory, "sess-3.jsonl"), [
      line({ type: "user", uuid: "r1", parentUuid: null, message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_1", content: "결과" }] } }),
    ].join("\n") + "\n");

    expect(claudeSessionStore({ home }).info("sess-2", cwd)?.title).toBe("배우기를 시작하자.");
    expect(claudeSessionStore({ home }).info("sess-3", cwd)?.title).toBeUndefined();
    const history = claudeAgent().history!;
    expect(history.latestIn(cwd, { home, excluding: new Set() })).toMatchObject({ sessionID: "sess-2", title: "배우기를 시작하자.", cwd });
    expect(history.latestIn(cwd, { home, excluding: new Set(["sess-2"]) })).toBeUndefined();
  });

  test("Claude — 제목은 CLI 가 적는 줄 그대로 파일 끝에 더한다", () => {
    const { home, cwd, path } = claudeHome();
    const store = claudeSessionStore({ home });
    expect(store.rename("sess-1", cwd, "  결제 리팩터링 ")).toBe(true);
    const last = JSON.parse(readFileSync(path, "utf8").trim().split("\n").at(-1)!) as Record<string, unknown>;
    expect(last).toMatchObject({ type: "custom-title", sessionId: "sess-1", customTitle: "결제 리팩터링" });
    expect(typeof last.uuid).toBe("string");
    expect(store.info("sess-1", cwd)?.title).toBe("결제 리팩터링");
    expect(store.rename("sess-1", cwd, "  ")).toBe(false);
    expect(store.rename("없는-세션", cwd, "제목")).toBe(false);
  });

  test("agy — 대화와 제목 걸기는 프로세스 없이 하지 못한다고 답한다(부르는 쪽이 이어 열어 읽는다)", () => {
    const store = agySessionStore({ home: mkdtempSync(join(tmpdir(), "soguem-store-agy-")) });
    expect(store.list("/tmp/repo")).toEqual([]);
    expect(store.info("c1", "/tmp/repo")).toBeUndefined();
    expect(store.read("c1", "/tmp/repo")).toBeUndefined();
    expect(store.rename("c1", "/tmp/repo", "제목")).toBe(false);
  });
});

describe("에이전트의 판", () => {
  test("검증한 판은 조사표의 것이고, 도는 판과 견줘 같은지·새것인지·옛것인지 가른다", () => {
    expect(compareVersions("2.1.332", "2.1.332")).toBe(0);
    expect(compareVersions("2.2.0", "2.1.999")).toBe(1);
    expect(compareVersions("1.5.9", "1.5.17")).toBe(-1);
    expect(compareVersions("알 수 없음", "1.0.0")).toBeUndefined();
    expect(/^\d+\.\d+\.\d+$/.test(TESTED_VERSIONS.claude)).toBe(true);
    expect(/^\d+\.\d+\.\d+$/.test(TESTED_VERSIONS.agy)).toBe(true);
    expect(versionStatus("claude", TESTED_VERSIONS.claude).drift).toBe("same");
    expect(versionStatus("claude", "99.0.0")).toEqual({ running: "99.0.0", tested: TESTED_VERSIONS.claude, drift: "newer" });
    expect(versionStatus("agy", "0.0.1").drift).toBe("older");
    expect(versionStatus("agy", undefined)).toEqual({ tested: TESTED_VERSIONS.agy, drift: "unknown" });
  });

  test("판이 다르면 그 뜻을 한 줄 더 단다", () => {
    expect(versionSection(versionStatus("claude", TESTED_VERSIONS.claude)).rows.map((row) => row.title)).toEqual(["도는 판", "검증한 판"]);
    expect(versionSection(versionStatus("claude", "99.0.0")).rows.at(-1)?.title).toBe("검증한 판보다 새 판입니다");
    expect(versionSection(versionStatus("agy", "0.0.1")).rows.at(-1)?.title).toBe("검증한 판보다 옛 판입니다");
  });
});

describe("에이전트를 띄우는 자리", () => {
  test("세션·사람 없는 런·세션 없이 묻는 두 길이 모두 세션의 코어 한 자리에서 연결을 짓고 띄운다", async () => {
    const built: string[] = [];
    const started: string[] = [];
    const caller = (): string => (new Error().stack ?? "").split("\n")[3]?.trim() ?? "";
    const spy: AgentDefinition = {
      ...claudeAgent(),
      connect(spec) {
        built.push(caller());
        const agent = new FakeAgent({ spec });
        agent.script = (fake, { sessionID }) => { fake.say(sessionID, "답"); };
        const start = agent.start.bind(agent);
        agent.start = (events) => {
          started.push(caller());
          return start(events);
        };
        (agent as AgentConnection).planUsage = async () => ({ limits: [], fetchedAt: 0 });
        return agent;
      },
    };
    const spec = { cwd: "/tmp/repo", env: {}, executable: "/bin/claude" };
    const controller = new LiveSessionController({
      id: "one-place", claims: new SessionClaims(() => false),
      start: { agent: spy, spec: { ...spec, agent: "claude", packs: [], mcpServers: [], additionalDirectories: [] } },
    });
    controller.start();
    await until(() => controller.snapshot.status.sessionID !== undefined && controller.snapshot.status.isStarting !== true);
    await controller.close();
    const runner = new HeadlessRunner({
      agents: new Agents([spy]), endpoints: new McpHttpEndpoints(() => "http://soguem-test.invalid"), resolveExecutable: () => "/bin/claude", environment: async () => ({}),
    });
    const ran = await runner.run({ runID: "one-place-run", executable: "claude", plan: { prompt: "요약", model: "haiku", pluginDirs: [], addDirs: [] }, timeout: 5 });
    expect(ran.text).toBe("답");
    await probeAgentOptions({ definition: spy, spec });
    await probePlanUsage({ definition: spy, spec });

    expect(built).toHaveLength(4);
    expect(started).toHaveLength(4);
    for (const frame of [...built, ...started]) expect(frame).toMatch(/\blaunch\b.*session\/agent-session\.ts/);
    expect(new Set(built.map((frame) => frame.replace(/:\d+\)?$/, ""))).size).toBe(1);
  });
});

