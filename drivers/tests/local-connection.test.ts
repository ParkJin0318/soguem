import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { z } from "zod";
import { SESSION_MODE, type PermissionDecision, type PermissionRequest, type SessionUpdate, type ToolCallUpdate } from "../../shared/session/agent-protocol.ts";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import type { SessionOpen } from "../connection/connection.ts";
import { AgentError } from "../connection/errors.ts";
import { localAgent } from "../local/agent.ts";
import { ModelEndpoint } from "../local/endpoint.ts";
import { LocalModelServers } from "../local/server.ts";
import { probeAgentOptions } from "../models/probe.ts";
import { AgentSession } from "../session/agent-session.ts";
import { observeSession } from "../session/hooks.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";
import { createToolServer, tool, toolText } from "../tools/tool-server.ts";
import { until } from "./fake-agent.ts";
import { FakeOpenAI, type FakeTurn } from "./fake-openai.ts";

const folders: string[] = [];
afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

function scratch(): string {
  const folder = mkdtempSync(join(tmpdir(), "soguem-local-"));
  folders.push(folder);
  return folder;
}

type Decide = (request: PermissionRequest) => PermissionDecision;
const allow: Decide = () => ({ kind: "selected", optionId: "allow" });

let opened = 0;

function rig(init: { spec?: Partial<AgentSessionSpec>; turns?: FakeTurn[] } = {}) {
  const fake = new FakeOpenAI();
  fake.turns = init.turns ?? [];
  const data = scratch();
  const cwd = join(data, "repo");
  mkdirSync(cwd);
  const definition = localAgent({ dataDirectory: data, endpoint: () => fake.base, fetcher: fake.fetcher, servers: new LocalModelServers() });
  const spec: AgentSessionSpec = {
    agent: "local", cwd, env: { HOME: data, PATH: process.env.PATH ?? "" }, executable: "", packs: [], mcpServers: [], additionalDirectories: [],
    ...init.spec,
  };
  const start = (decide: Decide = allow, open?: SessionOpen) => {
    const session = new AgentSession({ id: `local-${++opened}`, agent: definition, spec, ...(open !== undefined ? { open } : {}), claims: new SessionClaims(() => false) });
    const updates: SessionUpdate[] = [];
    const asked: PermissionRequest[] = [];
    session.listen((event) => {
      if (event.kind === "update") updates.push(event.update);
      if (event.kind === "permission") {
        asked.push(event.request);
        session.respond(event.requestID, decide(event.request));
      }
    });
    session.start();
    return { session, updates, asked };
  };
  return { fake, data, cwd, definition, spec, start };
}

const say = (text: string) => ({ text, images: [], files: [] });

function toolUpdates(updates: readonly SessionUpdate[], id: string): ToolCallUpdate[] {
  return updates.flatMap((update) => (update.kind === "toolCall" && update.update.toolCallId === id ? [update.update] : []));
}

function lastTool(messages: readonly JSONValue[]): JSONObject | undefined {
  return messages.filter((message): message is JSONObject => typeof message === "object" && message !== null && !Array.isArray(message) && message.role === "tool").at(-1);
}

function texts(updates: readonly SessionUpdate[], kind: "agentText" | "thought"): string {
  return updates.flatMap((update) => (update.kind === kind ? [update.text] : [])).join("");
}

describe("로컬 모델 드라이버 — 턴", () => {
  test("글로만 답하는 턴 — 생각과 글이 흐르고, 기록에서 같은 대화를 되살린다", async () => {
    const { fake, cwd, data, definition, start } = rig({ turns: [{ reasoning: "인사에 답한다", text: "안녕하세요", usage: { prompt: 120, completion: 8 } }] });
    const { session, updates } = start();
    const result = await session.prompt(say("안녕"));
    expect(result.stopReason).toBe("end_turn");
    expect(result.usage).toEqual({ inputTokens: 120, outputTokens: 8, totalTokens: 128 });
    expect(texts(updates, "thought")).toBe("인사에 답한다");
    expect(texts(updates, "agentText")).toBe("안녕하세요");
    expect(updates).toContainEqual({ kind: "usage", used: 128, size: 32_768 });
    const request = fake.requests[0]!;
    expect(request.chat_template_kwargs).toEqual({ enable_thinking: true });
    expect(request.model).toBe(fake.models[0]!);
    const messages = request.messages as JSONObject[];
    expect(messages[0]!.role).toBe("system");
    expect(String(messages[0]!.content)).not.toContain(cwd);
    expect(messages[1]!.role).toBe("user");
    expect(String(messages[1]!.content)).toStartWith("<환경>");
    expect(String(messages[1]!.content)).toContain(`- 작업 폴더: ${cwd}`);
    expect(String(messages[1]!.content)).toEndWith("</환경>\n\n안녕");
    expect((request.tools as JSONObject[]).map((entry) => (entry.function as JSONObject).name)).toEqual(["Read", "Write", "Edit", "Bash", "Grep", "Glob"]);

    const store = definition.sessions({ home: data });
    const sessionID = session.sessionID!;
    expect(store.list(cwd)).toEqual([expect.objectContaining({ sessionID, title: "안녕", cwd })]);
    const replay = store.read(sessionID, cwd)!;
    expect(replay.map((update) => update.kind)).toEqual(["userText", "thought", "agentText"]);
    expect(store.rename(sessionID, cwd, "첫 인사")).toBe(true);
    expect(store.info(sessionID, cwd)?.title).toBe("첫 인사");
    session.terminateNow();
  });

  test("모델·생각·모드는 설정으로 바꾸고, 생각을 끄면 요청에 실린다", async () => {
    const { fake, start } = rig({ turns: [{ text: "네" }] });
    fake.models = ["a.gguf", "b.gguf"];
    const { session } = start();
    await session.opened();
    await until(() => session.isReady);
    expect(session.modes.map((mode) => mode.id)).toEqual([SESSION_MODE.default, SESSION_MODE.acceptEdits, SESSION_MODE.plan, SESSION_MODE.bypass]);
    await session.setConfig("model", "b.gguf");
    await session.setConfig("thinking", "off");
    await session.setConfig("mode", SESSION_MODE.plan);
    expect(session.mode).toBe(SESSION_MODE.plan);
    await session.prompt(say("계획만"));
    expect(fake.requests[0]!.model).toBe("b.gguf");
    expect(fake.requests[0]!.chat_template_kwargs).toEqual({ enable_thinking: false });
    expect(String((fake.lastMessages.at(-1) as JSONObject).content)).toContain("계획 모드");
    await expect(session.setConfig("model", "없는.gguf")).rejects.toBeInstanceOf(AgentError);
    session.terminateNow();
  });
});

describe("로컬 모델 드라이버 — 도구와 권한", () => {
  test("셸 명령은 권한을 묻고, 허용하면 실행해 그 출력을 모델에 돌려준다", async () => {
    const { fake, definition, start } = rig({ turns: [{ calls: [{ id: "c1", name: "Bash", args: { command: "echo 3 passed" } }] }, { text: "통과했습니다" }] });
    const { session, updates, asked } = start();
    const lines: string[] = [];
    observeSession(session, { toolEnded: (tool) => lines.push(`toolEnded:${tool.kind}:${tool.failed}:${tool.result ?? ""}`) });
    const result = await session.prompt(say("테스트 돌려"));
    expect(result.stopReason).toBe("end_turn");
    expect(asked).toHaveLength(1);
    expect(asked[0]!.kind).toBe("execute");
    expect(definition.gate.command(asked[0]!.input)).toBe("echo 3 passed");
    expect(asked[0]!.options.map((option) => option.kind)).toEqual(["allow_once", "allow_always", "reject_once"]);
    expect(toolUpdates(updates, "c1").map((update) => update.status)).toEqual(["pending", "pending", "in_progress", "completed"]);
    expect(toolUpdates(updates, "c1")[0]).toEqual({ toolCallId: "c1", name: "Bash", title: "Bash", kind: "execute", status: "pending" });
    expect(lines).toEqual(["toolEnded:execute:false:3 passed"]);
    expect(lastTool(fake.lastMessages)).toEqual({ role: "tool", tool_call_id: "c1", content: "3 passed" });
    session.terminateNow();
  });

  test("이 세션에서 허용하면 같은 도구는 다시 묻지 않고, 거부하면 그 말이 모델에 간다", async () => {
    const { fake, start } = rig({
      turns: [
        { calls: [{ id: "c1", name: "Bash", args: { command: "echo one" } }] },
        { calls: [{ id: "c2", name: "Bash", args: { command: "echo two" } }] },
        { text: "끝" },
      ],
    });
    const { session, asked } = start(() => ({ kind: "selected", optionId: "allow-session" }));
    await session.prompt(say("두 번"));
    expect(asked).toHaveLength(1);
    expect(lastTool(fake.lastMessages)?.content).toBe("two");
    session.terminateNow();

    const second = rig({ turns: [{ calls: [{ id: "c3", name: "Bash", args: { command: "echo no" } }] }, { text: "알겠습니다" }] });
    const denied = second.start(() => ({ kind: "selected", optionId: "reject", feedback: "다른 방법으로 해" }));
    await denied.session.prompt(say("해봐"));
    expect(String(lastTool(second.fake.lastMessages)?.content)).toContain("다른 방법으로 해");
    denied.session.terminateNow();
  });

  test("계획 모드는 편집을 묻지 않고 막고, 편집 허용 모드는 묻지 않고 고친다", async () => {
    const { fake, cwd, start } = rig({
      turns: [
        { calls: [{ id: "w1", name: "Write", args: { file_path: "plan.txt", content: "x" } }] },
        { text: "계획입니다" },
        { calls: [{ id: "e1", name: "Edit", args: { file_path: "note.txt", old_string: "old", new_string: "new" } }] },
        { text: "고쳤습니다" },
      ],
    });
    writeFileSync(join(cwd, "note.txt"), "an old line\n");
    const { session, asked, updates } = start();
    await session.opened();
    await until(() => session.isReady);
    await session.setConfig("mode", SESSION_MODE.plan);
    await session.prompt(say("계획 세워"));
    expect(asked).toHaveLength(0);
    expect(existsSync(join(cwd, "plan.txt"))).toBe(false);
    expect(String(lastTool(fake.lastMessages)?.content)).toContain("계획 모드");
    expect(toolUpdates(updates, "w1").at(-1)?.status).toBe("failed");

    await session.setConfig("mode", SESSION_MODE.acceptEdits);
    await session.prompt(say("고쳐"));
    expect(asked).toHaveLength(0);
    expect(readFileSync(join(cwd, "note.txt"), "utf8")).toBe("an new line\n");
    const edit = toolUpdates(updates, "e1")[1]!;
    expect(edit).toMatchObject({ kind: "edit", title: "Edit note.txt", diffs: [{ path: join(cwd, "note.txt"), oldText: "old", newText: "new" }] });
    session.terminateNow();
  });

  test("관문이 막으면 실행하지 않고, 물으라 하면 권한 건너뛰기 모드에서도 까닭을 달아 묻는다", async () => {
    const gate = (call: { toolName: string; input: Record<string, unknown> }) => {
      const command = String(call.input.command ?? "");
      if (command.startsWith("rm ")) return { kind: "deny" as const, reason: "지우기는 막습니다" };
      if (command.startsWith("echo send")) return { kind: "ask" as const, reason: "발신입니다" };
      return undefined;
    };
    const { fake, start } = rig({
      spec: { gate, skipPermissions: true },
      turns: [
        { calls: [{ id: "g1", name: "Bash", args: { command: "rm -rf build" } }, { id: "g2", name: "Bash", args: { command: "echo send" } }] },
        { text: "끝" },
      ],
    });
    const { session, asked } = start(() => ({ kind: "selected", optionId: "reject" }));
    await session.opened();
    expect(session.mode).toBe(SESSION_MODE.bypass);
    await session.prompt(say("보내"));
    expect(asked).toHaveLength(1);
    expect(asked[0]!.guardReason).toBe("발신입니다");
    expect(asked[0]!.options.map((option) => option.kind)).toEqual(["allow_once", "reject_once"]);
    const tools = (fake.lastMessages as JSONObject[]).filter((message) => message.role === "tool");
    expect(tools.map((message) => message.tool_call_id)).toEqual(["g1", "g2"]);
    expect(tools[0]!.content).toBe("지우기는 막습니다");
    session.terminateNow();
  });

  test("깨진 인자와 없는 도구는 실행하지 않고 그 까닭을 모델에 돌려준다", async () => {
    const { fake, start } = rig({
      turns: [{ calls: [{ id: "b1", name: "Read", args: "{not json" }, { id: "b2", name: "Teleport", args: {} }] }, { text: "다시 할게요" }],
    });
    const { session, asked } = start();
    await session.prompt(say("읽어"));
    expect(asked).toHaveLength(0);
    const tools = (fake.lastMessages as JSONObject[]).filter((message) => message.role === "tool").map((message) => String(message.content));
    expect(tools[0]).toContain("JSON");
    expect(tools[1]).toContain("없는 도구입니다: Teleport");
    session.terminateNow();
  });

  test("앱이 실은 MCP 도구를 모델에 내놓고, 허용하면 부른다", async () => {
    const endpoints = new McpHttpEndpoints(() => "http://mcp.invalid");
    const server = createToolServer({ name: "demo", tools: [tool("echo", "되돌려 말한다", { text: z.string() }, async ({ text }) => toolText(`echo: ${text}`))] });
    const mcpServers = endpoints.register("local-mcp", [server]);
    const { fake, start } = rig({ spec: { mcpServers }, turns: [{ calls: [{ id: "m1", name: "mcp__demo__echo", args: { text: "hi" } }] }, { text: "됐습니다" }] });
    fake.routes.push({ prefix: "http://mcp.invalid", handle: (request) => endpoints.handle(request) });
    const { session, asked } = start();
    await session.prompt(say("불러"));
    const names = (fake.requests[0]!.tools as JSONObject[]).map((entry) => (entry.function as JSONObject).name);
    expect(names).toContain("mcp__demo__echo");
    expect(asked.map((request) => request.toolName)).toEqual(["mcp__demo__echo"]);
    expect(lastTool(fake.lastMessages)?.content).toBe("echo: hi");
    session.terminateNow();
    endpoints.unregister("local-mcp");
  });

  test("MCP 도구가 컨텍스트의 1할을 넘으면 이름만 내놓고, ToolSearch 로 정의를 읽고 CallTool 로 부른다 — 도구 목록은 바뀌지 않는다", async () => {
    const endpoints = new McpHttpEndpoints(() => "http://mcp.invalid");
    const server = createToolServer({
      name: "demo",
      tools: [
        tool("echo", `되돌려 말한다. ${"말".repeat(2_500)}`, { text: z.string() }, async ({ text }) => toolText(`echo: ${text}`)),
        tool("pin", "고정해 둔다", {}, async () => toolText("pinned"), { alwaysLoad: true }),
      ],
    });
    const mcpServers = endpoints.register("local-defer", [server]);
    const { fake, start } = rig({
      spec: { mcpServers },
      turns: [
        { calls: [{ id: "q1", name: "ToolSearch", args: { query: "select:mcp__demo__echo" } }] },
        { calls: [{ id: "m1", name: "CallTool", args: { name: "mcp__demo__echo", arguments: { text: "hi" } } }] },
        { calls: [{ id: "m2", name: "CallTool", args: { name: "mcp__demo__echo", arguments: "{\"text\":\"again\"}" } }] },
        { text: "됐습니다" },
      ],
    });
    fake.contextSize = 20_000;
    fake.routes.push({ prefix: "http://mcp.invalid", handle: (request) => endpoints.handle(request) });
    const names = (index: number) => (fake.requests[index]!.tools as JSONObject[]).map((entry) => (entry.function as JSONObject).name);
    const { session, asked, updates } = start();
    await session.prompt(say("불러"));
    expect(names(0)).toEqual(expect.arrayContaining(["ToolSearch", "CallTool", "mcp__demo__pin"]));
    expect(names(0)).not.toContain("mcp__demo__echo");
    for (const index of [1, 2, 3]) expect(names(index)).toEqual(names(0));
    const search = (fake.requests[0]!.tools as JSONObject[]).map((entry) => entry.function as JSONObject).find((entry) => entry.name === "ToolSearch");
    expect(String(search?.description)).toContain("mcp__demo__echo");
    expect(String(search?.description)).not.toContain("mcp__demo__pin");
    expect(toolUpdates(updates, "q1").at(-1)?.status).toBe("completed");
    const definition = (fake.requests[1]!.messages as JSONObject[]).find((message) => message.role === "tool");
    expect(String(definition?.content)).toContain("## mcp__demo__echo");
    expect(String(definition?.content)).toContain("인자 스키마:");
    expect(asked.map((request) => request.toolName)).toEqual(["mcp__demo__echo", "mcp__demo__echo"]);
    expect(toolUpdates(updates, "m1").find((update) => update.rawInput !== undefined)).toEqual(expect.objectContaining({ name: "mcp__demo__echo", rawInput: { text: "hi" } }));
    expect(lastTool(fake.lastMessages)?.content).toBe("echo: again");
    session.terminateNow();
    endpoints.unregister("local-defer");
  });

  test("스킬 팩은 Skill 도구로 싣고, 부르면 묻지 않고 본문을 읽어 준다", async () => {
    const pack = join(scratch(), "my-pack");
    mkdirSync(join(pack, "skills", "deploy"), { recursive: true });
    mkdirSync(join(pack, ".claude-plugin"));
    writeFileSync(join(pack, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "my-pack" }));
    writeFileSync(join(pack, "skills", "deploy", "SKILL.md"), "---\nname: deploy\ndescription: >-\n  배포 절차를 따른다 — 길게 설명하는 뒷부분\n---\n\n# 배포\n\n1. 빌드한다\n");
    const { fake, start } = rig({ spec: { packs: [pack] }, turns: [{ calls: [{ id: "s1", name: "Skill", args: { skill: "my-pack:deploy" } }] }, { text: "읽었습니다" }] });
    const { session, asked } = start();
    await session.prompt(say("배포해"));
    const skill = (fake.requests[0]!.tools as JSONObject[]).map((entry) => entry.function as JSONObject).find((entry) => entry.name === "Skill");
    expect(String(skill?.description)).toContain("my-pack:deploy: 배포 절차를 따른다");
    expect(asked).toHaveLength(0);
    expect(String(lastTool(fake.lastMessages)?.content)).toContain("1. 빌드한다");
    session.terminateNow();
  });
});

describe("로컬 모델 드라이버 — 멈춤·재개·컨텍스트", () => {
  test("턴을 멈추면 흐르던 글까지 남기고 cancelled 로 끝나며, 다음 턴은 그대로 이어진다", async () => {
    let release: () => void = () => undefined;
    const hold = new Promise<void>((resolve) => {
      release = resolve;
    });
    const { fake, data, cwd, definition, start } = rig({ turns: [{ text: "길게 말하는 중입니다", hold }, { text: "다음 답" }] });
    const { session, updates } = start();
    const running = session.prompt(say("길게"));
    await until(() => texts(updates, "agentText") !== "");
    session.cancel();
    const result = await running;
    release();
    expect(result.stopReason).toBe("cancelled");
    const replay = definition.sessions({ home: data }).read(session.sessionID!, cwd)!;
    expect(replay.map((update) => update.kind)).toEqual(["userText", "agentText", "interrupted"]);
    expect((await session.prompt(say("이어서"))).stopReason).toBe("end_turn");
    const roles = (fake.lastMessages as JSONObject[]).map((message) => message.role);
    expect(roles).toEqual(["system", "user", "assistant", "user"]);
    session.terminateNow();
  });

  test("이어 열면 지난 대화를 다시 보여주고, 다음 요청에 지난 메시지를 싣는다", async () => {
    const { fake, start } = rig({ turns: [{ text: "처음 답" }, { text: "둘째 답" }] });
    const first = start();
    await first.session.prompt(say("처음"));
    const sessionID = first.session.sessionID!;
    await first.session.shutdown();

    const second = start(allow, { kind: "resume", sessionID, replay: true });
    await second.session.opened();
    expect(second.updates.filter((update) => update.kind === "userText" || update.kind === "agentText").map((update) => (update as { text: string }).text)).toEqual(["처음", "처음 답"]);
    await second.session.prompt(say("둘째"));
    expect((fake.lastMessages as JSONObject[]).slice(1).map((message) => String(message.content).replace(/^<환경>[\s\S]*?<\/환경>\n\n/, ""))).toEqual(["처음", "처음 답", "둘째"]);
    second.session.terminateNow();
  });

  test("컨텍스트가 차면 앞선 출력을 줄이고, 서버가 넘쳤다고 하면 줄여서 다시 묻는다", async () => {
    const { fake, start } = rig({
      turns: [
        { calls: [{ id: "big", name: "Bash", args: { command: "printf 'abcdefghij%.0s' $(seq 1 1500)" } }] },
        { text: "많네요" },
        { error: { status: 400, body: { error: { code: 400, type: "exceed_context_size_error", message: "the request exceeds the available context size", n_ctx: 4_000 } } } },
        { text: "줄였습니다" },
      ],
    });
    fake.contextSize = 4_000;
    const { session, updates } = start();
    await session.prompt(say("길게 출력해"));
    expect(String(lastTool(fake.lastMessages)?.content).length).toBeGreaterThan(10_000);
    const result = await session.prompt(say("요약해"));
    expect(result.stopReason).toBe("end_turn");
    expect(fake.requests).toHaveLength(4);
    expect(updates.filter((update) => update.kind === "compaction").length).toBeGreaterThan(0);
    expect(String(lastTool(fake.lastMessages)?.content).length).toBeLessThan(1_000);
    session.terminateNow();
  });
});

describe("로컬 모델 서버", () => {
  test("모델 목록을 묻는 것만으로는 서버를 띄우지 않는다 — 꺼져 있으면 실행 명령의 이름을 모델로 낸다", async () => {
    const data = scratch();
    const definition = localAgent({ dataDirectory: data, endpoint: () => "http://127.0.0.1:9/v1", servers: new LocalModelServers() });
    const options = await probeAgentOptions({ definition, spec: { cwd: data, env: { PATH: "" }, executable: "/opt/models/qwen-launch" } });
    const model = options.configOptions.find((option) => option.category === "model");
    expect(model?.options.map((choice) => choice.value)).toEqual(["qwen-launch"]);
    expect(options.modes.map((mode) => mode.id)).toContain(SESSION_MODE.bypass);
  });

  test("서버가 꺼져 있으면 실행 명령으로 띄우고, 다 쓰면 쉬는 시간 뒤 내린다", async () => {
    const folder = scratch();
    const probe = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("") });
    const port = probe.port;
    await probe.stop(true);
    const script = join(folder, "launch-model");
    writeFileSync(script, `#!${process.execPath}\nBun.serve({ hostname: "127.0.0.1", port: Number(process.env.FAKE_PORT), fetch: () => Response.json({ data: [{ id: "m" }] }) });\n`);
    chmodSync(script, 0o755);
    const servers = new LocalModelServers({ idleMs: 100, pollMs: 50, readyMs: 20_000 });
    const endpoint = new ModelEndpoint(`http://127.0.0.1:${port}`);
    expect(await endpoint.reachable()).toBe(false);
    let launched = 0;
    const release = await servers.acquire(endpoint, { executable: script, cwd: folder, env: { ...process.env, FAKE_PORT: String(port) } as Record<string, string>, log: join(folder, "model.log") }, () => { launched += 1; });
    try {
      expect(launched).toBe(1);
      expect(await endpoint.models()).toEqual(["m"]);
      expect(servers.started(endpoint)).toBe(true);
      const again = await servers.acquire(endpoint, undefined);
      again();
    } finally {
      release();
    }
    await until(() => !servers.started(endpoint), 5_000);
    let down = false;
    for (let index = 0; index < 40 && !down; index += 1) {
      down = !(await endpoint.reachable(200));
      if (!down) await new Promise((resolve) => setTimeout(resolve, 50));
    }
    expect(down).toBe(true);
  });

  test("서버가 꺼져 있고 실행 명령이 없으면 그 까닭으로 실패한다", async () => {
    const servers = new LocalModelServers();
    const endpoint = new ModelEndpoint("http://127.0.0.1:9/v1");
    await expect(servers.acquire(endpoint, undefined)).rejects.toMatchObject({ code: "launch-failed" });
  });
});
