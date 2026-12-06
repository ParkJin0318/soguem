import { describe, expect, test } from "bun:test";
import { tmpdir } from "node:os";
import { HeadlessRunner } from "../run/headless-runner.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import { GateHooks } from "../gate/gate-hooks.ts";
import { AgentRunError, type AgentRunPlan, type AgentRunRequest } from "../run/agent-runner.ts";
import { createAgents } from "../agents/agents.ts";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import { FakeAgent, type PromptScript } from "./fake-agent.ts";
import { callHttpTool, mcpRequest } from "./mcp-call.ts";

const GATE_ENV = "TEST_SESSION_GATE";
const agents = createAgents({ agy: { workspace: "/tmp/soguem-drivers-test-agy" } });

const SCHEMA = { type: "object", properties: { title: { type: "string" }, points: { type: "array" } }, required: ["title"] };

function plan(patch: Partial<AgentRunPlan> = {}): AgentRunPlan {
  return { prompt: "요약해 주십시오", model: "haiku", pluginDirs: [], addDirs: [], ...patch };
}

let runs = 0;

function harness(script: PromptScript) {
  const endpoints = new McpHttpEndpoints(() => "http://soguem-test.invalid");
  const launched: { spec: AgentSessionSpec; agent: FakeAgent }[] = [];
  const runner = new HeadlessRunner({
    agents,
    hostEnvironment: (runID) => ({ [GATE_ENV]: runID }),
    environment: async () => ({ PATH: "/login/bin" }),
    resolveExecutable: (name) => `/login/bin/${name}`,
    endpoints,
    connection: (spec) => {
      const agent = new FakeAgent({ spec });
      agent.script = script;
      launched.push({ spec, agent });
      return agent;
    },
  });
  runs += 1;
  const request = (patch: Partial<AgentRunRequest> = {}): AgentRunRequest => ({
    runID: `run-test-${runs}`, executable: "claude", plan: plan(), cwd: "/tmp", timeout: 10, ...patch,
  });
  const submit = (args: unknown) => callHttpTool(launched.at(-1)!.spec.mcpServers[0], "submit_result", args, endpoints);
  return { runner, launched, endpoints, request, submit };
}

describe("HeadlessRunner", () => {
  test("제출 도구의 입력이 구조화 결과다 — 틀린 입력은 고칠 말로 돌려주고 첫 제출만 받는다", async () => {
    const replies: { text: string; isError: boolean }[] = [];
    const permissions: JSONValue[] = [];
    let gate: unknown[] = [];
    let runID = "";
    const options = [{ optionId: "ok", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Reject", kind: "reject_once" }];
    const { runner, launched, endpoints, request, submit } = harness(async (fake, { sessionID }) => {
      permissions.push(await fake.request("session/request_permission", { sessionId: sessionID, options, toolCall: { toolCallId: "a", name: "mcp__result__submit_result" } }));
      permissions.push(await fake.request("session/request_permission", { sessionId: sessionID, options, toolCall: { toolCallId: "b", name: "Bash" } }));
      gate = [
        GateHooks.shared.answer(runID, "claude", { tool_name: "Bash", tool_input: { command: "ls" } }),
        GateHooks.shared.answer(runID, "claude", { tool_name: "mcp__result__submit_result", tool_input: {} }),
        launched.at(-1)!.spec.gate?.({ toolName: "Bash", input: { command: "ls" } }),
        launched.at(-1)!.spec.gate?.({ toolName: "mcp__result__submit_result", input: {} }),
      ];
      replies.push(await submit({ points: [] }));
      replies.push(await submit({ title: 3 }));
      replies.push(await submit({ title: "결제 회의", points: ["환불"] }));
      replies.push(await submit({ title: "늦은 제출" }));
      fake.say(sessionID, "제출했습니다.");
    });
    const req = request({ plan: plan({ outputSchema: SCHEMA, builtinTools: [], appendSystemPrompt: "앱과의 계약" }) });
    runID = req.runID;
    const result = await runner.run(req);

    expect(result).toEqual({ text: "제출했습니다.", structured: { title: "결제 회의", points: ["환불"] }, exitCode: 0, stderr: "" });
    expect(replies.map((reply) => reply.isError)).toEqual([true, true, false, false]);
    expect(replies[0]!.text).toBe("필수 칸이 없습니다: title 고쳐서 다시 제출하십시오.");
    expect(replies[1]!.text).toBe("title 는 글이어야 합니다. 고쳐서 다시 제출하십시오.");
    expect(permissions).toEqual([{ outcome: { outcome: "selected", optionId: "ok" } }, { outcome: { outcome: "selected", optionId: "no" } }]);
    expect(gate[0]).toMatchObject({ hookSpecificOutput: { permissionDecision: "deny" } });
    expect(gate[1]).toEqual({});

    const { spec, agent } = launched[0]!;
    expect(spec).toMatchObject({ agent: "claude", cwd: "/tmp", executable: "/login/bin/claude", noBuiltinTools: true });
    expect(spec.env).toMatchObject({ PATH: "/login/bin", [GATE_ENV]: req.runID });
    expect(spec.systemPromptAppend).toStartWith("앱과의 계약\n\n");
    expect(spec.systemPromptAppend).toContain("call the submit_result tool exactly once");
    expect(spec.mcpServers.map((server) => server.name)).toEqual(["result"]);
    expect(gate[2]).toMatchObject({ kind: "deny" });
    expect(gate[3]).toBeUndefined();
    expect(agent.configChanges).toEqual([{ configId: "model", value: "haiku" }]);
    expect(agent.prompts.map((prompt) => prompt.text)).toEqual(["요약해 주십시오"]);
    expect(agent.calls).toContain("close");

    expect((await mcpRequest(spec.mcpServers[0]!, { jsonrpc: "2.0", id: 1, method: "ping" }, { endpoints })).status).toBe(404);
    expect(JSON.stringify(GateHooks.shared.answer(req.runID, "claude", { tool_name: "Bash" }))).toContain("찾지 못해");
  });

  test("스키마가 없으면 마지막 답의 글이 결과다 — 도구도 관문의 제한도 없다", async () => {
    let gate: unknown;
    let runID = "";
    const { runner, launched, request } = harness((fake, { sessionID }) => {
      gate = GateHooks.shared.answer(runID, "claude", { tool_name: "Bash", tool_input: { command: "ls" } });
      fake.say(sessionID, "글로 ");
      fake.say(sessionID, "답합니다");
    });
    const req = request({ plan: plan({ model: "sonnet" }) });
    runID = req.runID;
    const result = await runner.run(req);
    expect(result).toEqual({ text: "글로 답합니다", exitCode: 0, stderr: "" });
    expect(launched[0]!.spec.mcpServers).toEqual([]);
    expect(launched[0]!.spec.systemPromptAppend).toBeUndefined();
    expect(gate).toEqual({});
    expect(launched[0]!.agent.configChanges).toEqual([]);
  });

  test("턴이 오류로 끝나면 실패의 까닭과 0 아닌 종료 코드다", async () => {
    const { runner, request } = harness(() => {
      throw new Error("API 오류");
    });
    const result = await runner.run(request({ plan: plan({ outputSchema: SCHEMA }) }));
    expect(result.exitCode).not.toBe(0);
    expect(result.failure).toBe("API 오류");
    expect(result.structured).toBeUndefined();
  });

  test("제출하지 않고 end_turn 밖으로 끝나면 실패다", async () => {
    const { runner, request } = harness(() => "max_tokens");
    const result = await runner.run(request({ plan: plan({ outputSchema: SCHEMA }) }));
    expect(result.failure).toBe("런이 max_tokens 로 끝났습니다.");
  });

  test("한도를 넘기면 프로세스를 내리고 timedOut 으로 던진다", async () => {
    const { runner, launched, request } = harness(() => new Promise<string>(() => {}));
    const failure = await runner.run(request({ timeout: 0.05 })).then(() => undefined, (error: unknown) => error);
    expect(failure).toBeInstanceOf(AgentRunError);
    expect((failure as AgentRunError).kind).toBe("timedOut");
    expect(launched[0]!.agent.isRunning).toBe(false);
  });

  test("띄우지 못하면 launchFailed 로 던진다", async () => {
    const endpoints = new McpHttpEndpoints(() => "http://soguem-test.invalid");
    const broken = new FakeAgent();
    broken.start = () => { throw new Error("no such file"); };
    const runner = new HeadlessRunner({ agents, endpoints, connection: () => broken, resolveExecutable: () => "/bin/claude" });
    const failure = await runner.run({ runID: "run-broken", executable: "claude", plan: plan(), timeout: 5 }).then(() => undefined, (error: unknown) => error);
    expect(failure).toBeInstanceOf(AgentRunError);
    expect((failure as AgentRunError).kind).toBe("launchFailed");
    expect((failure as AgentRunError).detail).toBe("no such file");
  });

  test("폴더를 주지 않은 런은 호스트의 기본 폴더에서 돈다 — 그 폴더가 없으면 임시 폴더다(없는 폴더에서는 프로세스가 뜨지 못한다)", async () => {
    const endpoints = new McpHttpEndpoints(() => "http://soguem-test.invalid");
    const specs: AgentSessionSpec[] = [];
    const runnerAt = (defaultCwd?: string) => new HeadlessRunner({
      agents, endpoints, resolveExecutable: () => "/bin/claude", ...(defaultCwd !== undefined ? { defaultCwd } : {}),
      connection: (spec) => {
        specs.push(spec);
        const agent = new FakeAgent({ spec });
        agent.script = async (fake, { sessionID }) => { fake.say(sessionID, "네"); return "end_turn"; };
        return agent;
      },
    });
    const run = (runner: HeadlessRunner, id: string, cwd?: string) => runner.run({ runID: id, executable: "claude", plan: plan(), timeout: 5, ...(cwd !== undefined ? { cwd } : {}) });
    await run(runnerAt(tmpdir()), "cwd-1");
    await run(runnerAt("/nonexistent/soguem-data"), "cwd-2");
    await run(runnerAt(), "cwd-3");
    await run(runnerAt(tmpdir()), "cwd-4", "/nonexistent/asked");
    expect(specs.map((spec) => spec.cwd)).toEqual([tmpdir(), tmpdir(), tmpdir(), "/nonexistent/asked"]);
  });
});
