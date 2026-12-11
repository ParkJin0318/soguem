import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { PermissionDecision, PermissionRequest, SessionUpdate } from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { ContextUsage } from "../../shared/session/context-usage.ts";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import { decodePermissionRequest, decodeSessionUpdate } from "../agy/stdio-decode.ts";
import { AgyBlanks } from "../agy/blanks.ts";
import { AgyConnection, stdioPromptBlocks, revertPreview, type AgyServer } from "../agy/connection.ts";
import { AgyFlow, FlowReader, contextUsageFromFlow } from "../agy/flow.ts";
import { AgyLanguageServer, EnvelopeReader } from "../agy/language-server.ts";
import { agyPlanUsage } from "../agy/quota.ts";
import { agyAgent } from "../agy/agent.ts";
import { agyResultText, agyStepResult, type AgyToolResult } from "../agy/tool-result.ts";
import { AgentAuthRequired, NO_SESSION_ABILITIES, agentErrorCode, type SessionOpen } from "../connection/connection.ts";
import { LiveSessionController } from "../session/live-session-controller.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { FakeAgy, type FakeAgyInit } from "./fake-agy.ts";
import { until } from "./fake-agent.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function baseSpec(patch: Partial<AgentSessionSpec> = {}): AgentSessionSpec {
  return { agent: "agy", cwd: "/tmp/repo", env: { HOME: "/tmp/no-home" }, executable: "/bin/agy", packs: [], mcpServers: [], additionalDirectories: [], ...patch };
}

function fakeServer(replies: Record<string, JSONValue | ((body: JSONObject) => JSONValue)> = {}): AgyServer & { calls: { method: string; body: JSONObject }[] } {
  const calls: { method: string; body: JSONObject }[] = [];
  return {
    calls,
    available: async () => true,
    call: async (method, body = {}) => {
      calls.push({ method, body });
      const reply = replies[method];
      if (reply === undefined) return {};
      return typeof reply === "function" ? reply(body) : reply;
    },
  };
}

function fakeFlow() {
  const queues = new Map<string, { frames: JSONValue[]; wake?: () => void }>();
  const queue = (conversationID: string) => {
    let entry = queues.get(conversationID);
    if (entry === undefined) queues.set(conversationID, entry = { frames: [] });
    return entry;
  };
  const opened: string[] = [];
  const closed: string[] = [];
  return {
    opened, closed,
    push(conversationID: string, update: JSONObject): void {
      const entry = queue(conversationID);
      entry.frames.push({ update });
      entry.wake?.();
    },
    stream: async function* (_method: string, body: JSONObject, signal: AbortSignal): AsyncGenerator<JSONValue> {
      const conversationID = String(body.conversationId);
      opened.push(conversationID);
      const entry = queue(conversationID);
      try {
        for (;;) {
          while (entry.frames.length > 0) yield entry.frames.shift()!;
          if (signal.aborted) return;
          await new Promise<void>((resolve) => {
            entry.wake = resolve;
            signal.addEventListener("abort", () => resolve(), { once: true });
          });
        }
      } finally {
        closed.push(conversationID);
      }
    },
  };
}

function harness(options: {
  spec?: AgentSessionSpec; open?: SessionOpen; stdio?: FakeAgyInit; server?: AgyServer; children?: string[]; sessionParams?: JSONObject;
  decide?: (request: PermissionRequest) => PermissionDecision;
  blanks?: AgyBlanks;
  toolResults?: (sessionID: string) => Map<string, AgyToolResult>;
} = {}) {
  const fake = new FakeAgy(options.stdio);
  const spec = options.spec ?? baseSpec();
  const updates: SessionUpdate[] = [];
  const permissions: PermissionRequest[] = [];
  const tasks: BackgroundTaskUpdate[] = [];
  const connection = new AgyConnection({
    spec, open: options.open ?? { kind: "new" }, command: { argv: ["/bin/agy", "acp"], cwd: spec.cwd, env: {} },
    sessionParams: options.sessionParams ?? {}, subagentSessions: () => options.children ?? [], transport: fake,
    ...(options.server !== undefined ? { languageServer: options.server } : {}),
    ...(options.blanks !== undefined ? { blanks: options.blanks } : {}),
    ...(options.toolResults !== undefined ? { toolResults: options.toolResults } : {}),
  });
  connection.start({
    update: (update) => updates.push(update),
    permission: async (request) => {
      permissions.push(request);
      return options.decide?.(request) ?? { kind: "selected", optionId: request.options[0]!.optionId };
    },
    elicitation: async () => ({ action: "accept", content: { color: "blue" } }),
    backgroundTask: (update) => tasks.push(update),
    exited: () => undefined,
  });
  return { fake, connection, updates, permissions, tasks };
}

describe("기동과 재생", () => {
  test("새 세션은 앱 도구를 http MCP 로 싣고 그 에이전트의 값을 얹는다 — 서버에 붙지 못하면 그 능력만 꺼진다", async () => {
    const { fake, connection } = harness({
      spec: baseSpec({ mcpServers: [{ name: "turn", url: "http://127.0.0.1:1/mcp/k/turn", headers: [{ name: "Authorization", value: "Bearer t" }] }] }),
      sessionParams: { _meta: { antigravity: { systemPrompt: { append: "앱의 계약" } } } },
    });
    const opened = await connection.open();
    expect(fake.sessionParams[0]).toEqual({
      method: "session/new",
      params: {
        cwd: "/tmp/repo", _meta: { antigravity: { systemPrompt: { append: "앱의 계약" } } },
        mcpServers: [{ type: "http", name: "turn", url: "http://127.0.0.1:1/mcp/k/turn", headers: [{ name: "Authorization", value: "Bearer t" }] }],
      },
    });
    expect(opened.sessionID).toBe("fake-session-1");
    expect(opened.configOptions?.map((option) => option.category)).toEqual(["model", "thought_level", "mode"]);
    expect(opened.abilities).toEqual(NO_SESSION_ABILITIES);
    expect(connection.mcp).toBeUndefined();
  });

  test("이어 열기는 기록을 다시 흘려 받는다 — 파일·폴더 블록은 칩으로 옮긴다", async () => {
    const { fake, connection, updates } = harness({ open: { kind: "resume", sessionID: "past", replay: true } });
    fake.replay = [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "이 파일 봐 줘" } },
      { sessionUpdate: "user_message_chunk", content: { type: "resource_link", uri: "file:///w/a%20b.txt", name: "a b.txt" } },
      { sessionUpdate: "user_message_chunk", content: { type: "resource_link", uri: "file:///w/src", name: "src/" } },
      { sessionUpdate: "tool_call", toolCallId: "t1", name: "mcp_turn_update_plan", kind: "other", status: "completed", rawInput: {} },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "봤습니다" } },
    ];
    const opened = await connection.open();
    expect(opened.sessionID).toBe("past");
    expect(fake.sessionParams[0]).toMatchObject({ method: "session/load", params: { sessionId: "past", cwd: "/tmp/repo" } });
    expect(updates).toEqual([
      { kind: "userText", text: "이 파일 봐 줘" },
      { kind: "userFile", path: "/w/a b.txt", directory: false },
      { kind: "userFile", path: "/w/src", directory: true },
      { kind: "toolCall", created: true, update: { toolCallId: "t1", name: "mcp__turn__update_plan", kind: "other", status: "completed", rawInput: {} } },
      { kind: "agentText", text: "봤습니다" },
    ]);
    expect(decodeSessionUpdate({ sessionUpdate: "user_message_chunk", content: { type: "resource_link", uri: "https://example.com/x", name: "x" } }))
      .toEqual({ kind: "userText", text: "@x" });
  });

  test("포장 도구(call_mcp_tool)로 부른 MCP 도구는 포장을 풀어 제 이름과 제 인자로 싣는다 — 세션이 제 도구 호출로 알아본다", () => {
    expect(decodeSessionUpdate({
      sessionUpdate: "tool_call", toolCallId: "w1", name: "call_mcp_tool", kind: "execute", status: "in_progress", title: "MCP Tool mastery_status",
      rawInput: { ServerName: "learning", ToolName: "mastery_status", Arguments: {} },
    })).toEqual({
      kind: "toolCall", created: true,
      update: { toolCallId: "w1", name: "mcp__learning__mastery_status", title: "MCP Tool mastery_status", kind: "other", status: "in_progress", rawInput: {} },
    });
    const called = decodeSessionUpdate({
      sessionUpdate: "tool_call_update", toolCallId: "w2", name: "call_mcp_tool", kind: "execute",
      rawInput: { ServerName: "learning", ToolName: "mastery_quiz", Arguments: { questions: [{ kind: "short", prompt: "벡터란?" }] } },
    });
    expect(called).toMatchObject({ kind: "toolCall", update: { name: "mcp__learning__mastery_quiz", rawInput: { questions: [{ kind: "short", prompt: "벡터란?" }] } } });
    const early = decodeSessionUpdate({ sessionUpdate: "tool_call", toolCallId: "w3", name: "call_mcp_tool", kind: "execute", status: "pending", title: "MCP Tool" });
    expect(early.kind === "toolCall" && early.update.name).toBeUndefined();
    const asked = decodePermissionRequest({
      toolCall: { toolCallId: "w4", name: "call_mcp_tool", rawInput: { ServerName: "learning", ToolName: "mastery_status", Arguments: {} } },
      options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }],
    });
    expect(asked).toMatchObject({ toolUseID: "w4", toolName: "mcp__learning__mastery_status", input: {} });
  });

  test("도구 결과의 그림 블록은 갱신의 그림으로 옮긴다", () => {
    expect(decodeSessionUpdate({
      sessionUpdate: "tool_call_update", toolCallId: "t1", status: "completed",
      content: [
        { type: "content", content: { type: "text", text: "찍었습니다" } },
        { type: "content", content: { type: "image", mimeType: "image/png", data: "iVBORw0KGgo=" } },
      ],
    })).toEqual({
      kind: "toolCall", created: false,
      update: { toolCallId: "t1", status: "completed", text: "찍었습니다", images: [{ mediaType: "image/png", data: "iVBORw0KGgo=" }] },
    });
  });

  test("로그인 전이면 AgentAuthRequired 를 던진다", async () => {
    const { connection } = harness({ stdio: { newSessionError: { code: -32000, message: "Authentication required" } } });
    await expect(connection.open()).rejects.toBeInstanceOf(AgentAuthRequired);
  });

  test("세션 없이 묻기는 세션을 만들어 답을 읽고 그 세션을 지운 뒤 닫는다 — 닫기만 하면 빈 대화가 agy 에 남는다", async () => {
    let wire: FakeAgy | undefined;
    const closedAtDelete: string[][] = [];
    const server = fakeServer({ DeleteCascadeTrajectory: () => {
      closedAtDelete.push([...wire!.closed]);
      return {};
    } });
    const { fake, connection } = harness({ server, stdio: { sessionID: "probe-1" }, spec: baseSpec({ bare: true }) });
    wire = fake;
    const options = await connection.options();
    expect(options.modes.map((mode) => mode.id)).toContain("plan");
    expect(fake.sessionParams.map((entry) => entry.method)).toEqual(["session/new"]);
    expect(server.calls).toEqual([{ method: "DeleteCascadeTrajectory", body: { cascadeId: "probe-1" } }]);
    expect(closedAtDelete).toEqual([[]]);
    expect(fake.closed).toEqual(["probe-1"]);
    expect(fake.prompts).toEqual([]);
  });

  test("세션 없이 물은 답은 그 세션을 지우지 못해도 간다 — 서버에 붙지 못하면 닫기만 한다", async () => {
    const unreachable = { ...fakeServer(), available: async () => false };
    const apart = harness({ server: unreachable, stdio: { sessionID: "probe-1" } });
    expect((await apart.connection.options()).configOptions.map((option) => option.id)).toContain("model");
    expect(unreachable.calls).toEqual([]);
    expect(apart.fake.closed).toEqual(["probe-1"]);
    const failing = fakeServer({ DeleteCascadeTrajectory: () => { throw new Error("대화가 없습니다"); } });
    const refused = harness({ server: failing, stdio: { sessionID: "probe-2" } });
    expect((await refused.connection.options()).configOptions.map((option) => option.id)).toContain("model");
    expect(failing.calls.map((call) => call.method)).toEqual(["DeleteCascadeTrajectory"]);
    expect(refused.fake.closed).toEqual(["probe-2"]);
    const bare = harness({ stdio: { sessionID: "probe-3" } });
    expect((await bare.connection.options()).modes.map((mode) => mode.id)).toContain("plan");
    expect(bare.fake.closed).toEqual(["probe-3"]);
  });
});

describe("턴", () => {
  test("사람 턴은 프롬프트 블록으로 간다 — 그림은 image, 파일은 resource_link", () => {
    expect(stdioPromptBlocks({
      text: "봐 줘", images: [{ id: "i", mediaType: "image/png", data: new Uint8Array([1, 2]) }],
      files: [{ path: "/tmp/a.ts", directory: false }, { path: "/tmp/dir", directory: true }],
    })).toEqual([
      { type: "image", mimeType: "image/png", data: "AQI=" },
      { type: "text", text: "봐 줘" },
      { type: "resource_link", uri: "file:///tmp/a.ts", name: "a.ts" },
      { type: "resource_link", uri: "file:///tmp/dir", name: "dir/" },
    ]);
  });

  test("프롬프트의 답이 턴의 끝이다 — 흐름·권한·질문을 중립 꼴로 옮기고 오류는 그 줄로 던진다", async () => {
    const { fake, connection, updates, permissions } = harness();
    await connection.open();
    let outcome: unknown;
    let answer: unknown;
    fake.script = async (wire, { sessionID }) => {
      outcome = await wire.request("session/request_permission", {
        sessionId: sessionID, toolCall: { toolCallId: "t1", name: "run_command", kind: "execute", rawInput: { CommandLine: "ls" } },
        options: [{ optionId: "allow-once", name: "Allow", kind: "allow_once" }, { optionId: "reject", name: "Reject", kind: "reject_once" }],
      });
      answer = await wire.request("elicitation/create", { sessionId: sessionID, mode: "form", message: "색은?", requestedSchema: { type: "object", properties: {} } });
      wire.say(sessionID, "했습니다");
    };
    const result = await connection.prompt({ text: "해 줘", images: [], files: [] });
    expect(result).toEqual({ stopReason: "end_turn", usage: { inputTokens: 10, outputTokens: 5, totalTokens: 15 } });
    expect(permissions[0]).toMatchObject({ toolUseID: "t1", toolName: "run_command", kind: "execute", input: { CommandLine: "ls" } });
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "allow-once" } });
    expect(answer).toEqual({ action: "accept", content: { color: "blue" } });
    expect(updates).toContainEqual({ kind: "agentText", text: "했습니다" });
    fake.script = () => { throw new Error("quota exceeded"); };
    await expect(connection.prompt({ text: "또", images: [], files: [] })).rejects.toThrow("quota exceeded");
    expect(await connection.steer()).toBe("idle");
    connection.cancel();
    expect(fake.cancelled).toBe(1);
  });

  test("설정은 그 설정으로, 설정에 없는 모드는 session/set_mode 로 바꾸고 갱신으로 알린다", async () => {
    const { fake, connection, updates } = harness({ stdio: { modeOnly: true } });
    await connection.open();
    const options = await connection.setConfig("model", "haiku");
    expect(options?.find((option) => option.id === "model")?.currentValue).toBe("haiku");
    expect(await connection.setConfig("mode", "plan")).toBeUndefined();
    expect(fake.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "mode", value: "plan" }]);
    expect(fake.received.map((message) => message.method).filter((method) => typeof method === "string" && method.startsWith("session/set_")))
      .toEqual(["session/set_config_option", "session/set_mode"]);
    expect(updates).toContainEqual({ kind: "mode", modeID: "plan" });
  });

  test("하위 대화는 같은 프로세스에서 다시 흘려 받는다 — 그 갱신은 본 대화에 섞이지 않는다", async () => {
    const { fake, connection, updates } = harness({ children: ["child-1", "child-2"] });
    await connection.open();
    fake.replays.set("child-1", [{ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "하위 답" } }]);
    fake.replays.set("child-2", []);
    updates.length = 0;
    expect(connection.subagents!.tool).toBe("invoke_subagent");
    expect(await connection.subagents!.transcripts()).toEqual([[{ kind: "agentText", text: "하위 답" }], []]);
    expect(updates).toEqual([]);
    expect(fake.sessionParams.slice(1).map((entry) => [entry.method, entry.params.sessionId])).toEqual([["session/load", "child-1"], ["session/load", "child-2"]]);
  });
});

describe("language server 로 하는 일", () => {
  const STEPS = { steps: [
    { type: "CORTEX_STEP_TYPE_USER_INPUT" }, { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE" }, { type: "CORTEX_STEP_TYPE_CODE_ACTION" },
    { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE" }, { type: "CORTEX_STEP_TYPE_USER_INPUT" }, { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE" },
  ] };

  test("갈래는 사람 턴의 바로 앞 단계까지 담아 만들고, 새 대화를 이어 여는 길로 돌려준다", async () => {
    const server = fakeServer({ GetCascadeTrajectorySteps: STEPS, ForkConversation: { newCascadeId: "forked-1", forkedAtStepIndex: 3 } });
    const { connection } = harness({ server });
    const opened = await connection.open();
    expect(opened.abilities).toEqual({
      ...NO_SESSION_ABILITIES, fork: true, mcpControl: true, denyFeedback: true, sideQuestion: true, fileRewind: true, rename: true,
    });
    expect(await connection.fork({ turn: 1 })).toEqual({ kind: "resume", sessionID: "forked-1", replay: true });
    expect(server.calls.at(-1)).toEqual({
      method: "ForkConversation",
      body: { sourceCascadeId: "fake-session-1", forkAtStepIndex: 3, targetForkWorkspace: "FORK_TARGET_CURRENT_WORKSPACE" },
    });
    await connection.fork();
    expect(server.calls.at(-1)!.body.forkAtStepIndex).toBe(5);
    await expect(connection.fork({ turn: 0 })).rejects.toThrow("대화가 없습니다");
    await expect(connection.fork({ turn: 9 })).rejects.toThrow("찾지 못했습니다");
    await expect(connection.fork({ cursor: "u-1" })).rejects.toThrow("차례로만");
  });

  test("MCP 서버의 상태를 앱의 꼴로 옮기고 켜고 끄기·다시 잇기를 그 자리에서 한다", async () => {
    const server = fakeServer({ GetMcpServerStates: { states: [
      { spec: { serverName: "knowledge", command: "soguem", args: ["knowledge", "mcp"] }, status: "MCP_SERVER_STATUS_READY" },
      { spec: { serverName: "linear", serverUrl: "https://mcp.linear.app" }, status: "MCP_SERVER_STATUS_ERROR", error: "401", authUrl: "https://linear.app/oauth" },
      { spec: { serverName: "old", command: "old-mcp", disabled: true }, status: "MCP_SERVER_STATUS_READY" },
      { spec: { serverName: "slow", command: "slow-mcp" }, status: "MCP_SERVER_STATUS_PENDING" },
    ] } });
    const { connection } = harness({ server });
    await connection.open();
    expect(await connection.mcp!.status()).toEqual([
      { name: "knowledge", status: "connected", detail: "soguem knowledge mcp" },
      { name: "linear", status: "needs-auth", detail: "https://mcp.linear.app · 401" },
      { name: "old", status: "disabled", detail: "old-mcp" },
      { name: "slow", status: "pending", detail: "slow-mcp" },
    ]);
    await connection.mcp!.act("disable", "knowledge");
    await connection.mcp!.act("reconnect", "linear");
    expect(server.calls.slice(-2)).toEqual([
      { method: "ToggleMcpServer", body: { serverName: "knowledge", enabled: false } },
      { method: "RefreshMcpServers", body: { serverName: "linear" } },
    ]);
  });

  const PERMISSION = {
    toolCall: { toolCallId: "call-1", name: "run_command", kind: "execute", rawInput: { CommandLine: "ls" } },
    options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }, { optionId: "deny", name: "Deny", kind: "reject_once" }],
  };
  const WAITING_STEP = {
    type: "CORTEX_STEP_TYPE_GENERIC", status: "CORTEX_STEP_STATUS_WAITING",
    metadata: { toolCall: { id: "call-1", name: "run_command" }, sourceTrajectoryStepInfo: { trajectoryId: "traj-1", stepIndex: 2, cascadeId: "fake-session-1" } },
    requestedInteraction: { permission: { resource: { action: "command", target: "ls" } } },
  };

  test("거절에 적은 말은 권한을 기다리는 단계에 사유로 싣고, stdio 의 요청에는 거절로 답한다", async () => {
    const server = fakeServer({ GetCascadeTrajectorySteps: { steps: [{ type: "CORTEX_STEP_TYPE_USER_INPUT" }, { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE" }, WAITING_STEP] } });
    const { fake, connection, updates } = harness({ server, decide: () => ({ kind: "selected", optionId: "deny", feedback: " 빌드만 확인해 주세요 " }) });
    await connection.open();
    let outcome: unknown;
    fake.script = async (wire, { sessionID }) => { outcome = await wire.request("session/request_permission", { sessionId: sessionID, ...PERMISSION }); };
    await connection.prompt({ text: "해 줘", images: [], files: [] });
    expect(server.calls.at(-1)).toEqual({
      method: "HandleCascadeUserInteraction",
      body: { cascadeId: "fake-session-1", interaction: { trajectoryId: "traj-1", stepIndex: 2, permission: { allow: false, userDenyInstruction: "빌드만 확인해 주세요" } } },
    });
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "deny" } });
    expect(updates.filter((update) => update.kind === "notice")).toEqual([]);
  });

  test("사유를 실을 단계를 찾지 못하면 거절만 가고 그 사실을 알린다 — 허용과 사유 없는 거절은 서버에 묻지 않는다", async () => {
    const server = fakeServer({ GetCascadeTrajectorySteps: { steps: [{ type: "CORTEX_STEP_TYPE_USER_INPUT" }] } });
    let decision: PermissionDecision = { kind: "selected", optionId: "deny", feedback: "그만" };
    const { fake, connection, updates } = harness({ server, decide: () => decision });
    await connection.open();
    fake.script = async (wire, { sessionID }) => { await wire.request("session/request_permission", { sessionId: sessionID, ...PERMISSION }); };
    await connection.prompt({ text: "해 줘", images: [], files: [] });
    expect(server.calls.some((call) => call.method === "HandleCascadeUserInteraction")).toBe(false);
    expect(updates).toContainEqual({ kind: "notice", severity: "warning", title: "거부 사유를 에이전트에 전하지 못했습니다", description: "그만" });
    const asked = server.calls.length;
    decision = { kind: "selected", optionId: "allow", feedback: "좋아" };
    await connection.prompt({ text: "또", images: [], files: [] });
    decision = { kind: "selected", optionId: "deny" };
    await connection.prompt({ text: "또", images: [], files: [] });
    expect(server.calls.length).toBe(asked);
  });

  test("곁가지 질문은 본 대화를 담은 곁가지 대화에 묻고 답을 읽은 뒤 지운다 — 도구 권한을 물으면 거절한다", async () => {
    const COPIED = [{ type: "CORTEX_STEP_TYPE_USER_INPUT" }, { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE" }, { type: "CORTEX_STEP_TYPE_SYSTEM_MESSAGE" }];
    const asking = {
      type: "CORTEX_STEP_TYPE_GENERIC", status: "CORTEX_STEP_STATUS_WAITING",
      metadata: { toolCall: { id: "side-call" }, sourceTrajectoryStepInfo: { trajectoryId: "side-traj", stepIndex: 5 } },
      requestedInteraction: { permission: { resource: { action: "command", target: "ls" } } },
    };
    const answered = { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE", status: "CORTEX_STEP_STATUS_DONE", plannerResponse: { response: "mango" } };
    let denied = false;
    const server = fakeServer({
      StartCascade: { cascadeId: "side-1" },
      GetCascadeTrajectorySteps: (body): JSONValue => {
        if (body.stepOffset === undefined) return { steps: COPIED };
        const called = { type: "CORTEX_STEP_TYPE_PLANNER_RESPONSE", status: "CORTEX_STEP_STATUS_DONE", plannerResponse: { toolCalls: [{ id: "side-call" }] } };
        return { steps: [{ type: "CORTEX_STEP_TYPE_USER_INPUT" }, called, ...(denied ? [{ type: "CORTEX_STEP_TYPE_RUN_COMMAND", status: "CORTEX_STEP_STATUS_ERROR" }, answered] : [asking])] };
      },
      HandleCascadeUserInteraction: () => { denied = true; return {}; },
    });
    const { connection, updates } = harness({ server });
    await connection.open();
    updates.length = 0;
    expect(await connection.sideQuestion("비밀 낱말은?")).toBe("mango");
    expect(server.calls.find((call) => call.method === "StartCascade")!.body).toEqual({
      baseTrajectoryIdentifier: { cascadeId: "fake-session-1" }, trajectoryType: "CORTEX_TRAJECTORY_TYPE_SIDE_QUESTION", source: "CORTEX_TRAJECTORY_SOURCE_CLI",
    });
    expect(server.calls.find((call) => call.method === "SendUserCascadeMessage")!.body).toEqual({ cascadeId: "side-1", items: [{ text: "비밀 낱말은?" }] });
    expect(server.calls.filter((call) => call.method === "GetCascadeTrajectorySteps").at(-1)!.body).toEqual({ cascadeId: "side-1", stepOffset: 3 });
    expect(server.calls.find((call) => call.method === "HandleCascadeUserInteraction")!.body).toMatchObject({
      cascadeId: "side-1", interaction: { trajectoryId: "side-traj", stepIndex: 5, permission: { allow: false } },
    });
    expect(server.calls.at(-1)).toEqual({ method: "DeleteCascadeTrajectory", body: { cascadeId: "side-1" } });
    expect(updates).toEqual([]);
  });

  test("요금제 한도는 모델 묶음마다의 창을 쓴 몫으로 옮긴다 — 세션을 열지 않은 연결은 세션을 만들어 묻고 그 세션을 지운다", async () => {
    const QUOTA = { response: { groups: [
      { displayName: "Gemini Models", buckets: [
        { bucketId: "gemini-weekly", window: "weekly", remainingFraction: 0.8038492, resetTime: "2026-12-01T15:49:23Z" },
        { bucketId: "gemini-5h", window: "5h", remainingFraction: 0.6, resetTime: "2026-11-25T11:51:18Z" },
      ] },
      { displayName: "Claude and GPT models", buckets: [{ bucketId: "3p-5h", window: "5h", remainingFraction: 1 }] },
    ] } };
    const usage = agyPlanUsage(QUOTA, 1);
    expect(usage.limits.map((limit) => [limit.label, limit.utilization])).toEqual([
      ["5시간 한도 · Gemini Models", 40], ["주간 · Gemini Models", 19.6], ["5시간 한도 · Claude and GPT models", 0],
    ]);
    expect(usage.limits[0]!.resetsAt).toBeDefined();
    expect(usage.limits[2]!.resetsAt).toBeUndefined();
    expect(agyPlanUsage({}, 1)).toEqual({ limits: [], fetchedAt: 1, note: "지금 걸린 한도가 없습니다." });
    const server = fakeServer({ RetrieveUserQuotaSummary: QUOTA });
    const { fake, connection } = harness({ server, stdio: { sessionID: "probe-1" }, spec: baseSpec({ bare: true }) });
    expect((await connection.planUsage()).limits).toHaveLength(3);
    expect(fake.sessionParams.map((entry) => entry.method)).toEqual(["session/new"]);
    expect(server.calls).toEqual([{ method: "RetrieveUserQuotaSummary", body: {} }, { method: "DeleteCascadeTrajectory", body: { cascadeId: "probe-1" } }]);
    expect(fake.closed).toEqual(["probe-1"]);
    expect(fake.prompts).toEqual([]);
    const unreachable = { ...fakeServer(), available: async () => false };
    const apart = harness({ server: unreachable, stdio: { sessionID: "probe-2" }, spec: baseSpec({ bare: true }) });
    await expect(apart.connection.planUsage()).rejects.toThrow("붙지 못했습니다");
    expect(unreachable.calls).toEqual([]);
    expect(apart.fake.closed).toEqual(["probe-2"]);
    const attached = fakeServer({ RetrieveUserQuotaSummary: QUOTA });
    const live = harness({ server: attached });
    await live.connection.open();
    expect((await live.connection.planUsage()).limits).toHaveLength(3);
    expect(live.fake.sessionParams.map((entry) => entry.method)).toEqual(["session/new"]);
    expect(attached.calls.map((call) => call.method)).toEqual(["RetrieveUserQuotaSummary"]);
    expect(live.fake.closed).toEqual([]);
  });

  test("파일 되돌리기는 미리 보기로 달라질 것을 내고, 되돌릴 때는 대화의 사본을 되돌려 본 대화를 건드리지 않는다", async () => {
    const PREVIEW = { codeEditPreviews: [
      { fileUri: "file:///w/a%20b.txt", diff: { lines: [{ text: "two", type: "UNIFIED_DIFF_LINE_TYPE_DELETE" }, { text: "one", type: "UNIFIED_DIFF_LINE_TYPE_INSERT" }] }, actionType: "CODE_REVERT_ACTION_TYPE_MODIFY" },
      { fileUri: "file:///w/d.txt", diff: { lines: [{ text: "x", type: "UNIFIED_DIFF_LINE_TYPE_DELETE" }] }, actionType: "CODE_REVERT_ACTION_TYPE_DELETE" },
    ] };
    expect(revertPreview(PREVIEW)).toEqual({ canRewind: true, files: ["/w/a b.txt", "/w/d.txt"], insertions: 1, deletions: 2, removed: ["/w/d.txt"] });
    const server = fakeServer({
      GetCascadeTrajectorySteps: STEPS, GetRevertPreview: PREVIEW, ForkConversation: { newCascadeId: "copy-1" },
      RevertToCascadeStep: { metadata: { revertedUris: ["file:///w/d.txt", "file:///w/a%20b.txt"] } },
    });
    const { connection } = harness({ server });
    await connection.open();
    expect(await connection.rewindFiles({ turn: 1 }, { dryRun: true })).toEqual({ canRewind: true, files: ["/w/a b.txt", "/w/d.txt"], insertions: 1, deletions: 2, removed: ["/w/d.txt"] });
    expect(server.calls.at(-1)).toEqual({ method: "GetRevertPreview", body: { cascadeId: "fake-session-1", stepIndex: 4 } });
    expect(await connection.rewindFiles({ turn: 1 }, { dryRun: false })).toEqual({ canRewind: true, files: ["/w/d.txt", "/w/a b.txt"], insertions: 1, deletions: 2, removed: ["/w/d.txt"] });
    expect(server.calls.slice(-3)).toEqual([
      { method: "ForkConversation", body: { sourceCascadeId: "fake-session-1", forkAtStepIndex: 5, targetForkWorkspace: "FORK_TARGET_CURRENT_WORKSPACE" } },
      { method: "RevertToCascadeStep", body: { cascadeId: "copy-1", stepIndex: 4 } },
      { method: "DeleteCascadeTrajectory", body: { cascadeId: "copy-1" } },
    ]);
    expect(await connection.rewindFiles({ turn: 7 }, { dryRun: true })).toEqual({ canRewind: false, files: [], error: "되돌릴 지점을 찾지 못했습니다." });
    await expect(connection.rewindFiles({ cursor: "u-1" }, { dryRun: true })).rejects.toThrow("차례로만");
  });

  test("가르기를 거절하는 대화(하위 에이전트를 띄웠다)는 대화 전부의 사본을 만들어 그 단계로 대화만 자른다 — 갈래와 파일 되돌리기가 같은 길이다", async () => {
    const refuse = (): JSONValue => { throw new Error("forking is not supported for conversations that have invoked subagents"); };
    const server = fakeServer({
      GetCascadeTrajectorySteps: STEPS, ForkConversation: refuse, StartCascade: { cascadeId: "copy-1" },
      GetRevertPreview: { codeEditPreviews: [{ fileUri: "file:///w/a.txt", diff: { lines: [] }, actionType: "CODE_REVERT_ACTION_TYPE_MODIFY" }] },
      RevertToCascadeStep: { metadata: { revertedUris: ["file:///w/a.txt"] } },
    });
    const { connection } = harness({ server });
    await connection.open();
    expect(await connection.fork({ turn: 1 })).toEqual({ kind: "resume", sessionID: "copy-1", replay: true });
    expect(server.calls.slice(-3)).toEqual([
      { method: "ForkConversation", body: { sourceCascadeId: "fake-session-1", forkAtStepIndex: 3, targetForkWorkspace: "FORK_TARGET_CURRENT_WORKSPACE" } },
      { method: "StartCascade", body: { baseTrajectoryIdentifier: { cascadeId: "fake-session-1" }, source: "CORTEX_TRAJECTORY_SOURCE_CLI", workspaceUris: ["file:///tmp/repo"] } },
      { method: "RevertToCascadeStep", body: { cascadeId: "copy-1", stepIndex: 3, conversationOnly: true } },
    ]);
    await connection.fork();
    expect(server.calls.at(-1)!.method).toBe("StartCascade");
    expect((await connection.rewindFiles({ turn: 1 }, { dryRun: false })).files).toEqual(["/w/a.txt"]);
    expect(server.calls.slice(-3)).toEqual([
      { method: "StartCascade", body: { baseTrajectoryIdentifier: { cascadeId: "fake-session-1" }, source: "CORTEX_TRAJECTORY_SOURCE_CLI", workspaceUris: ["file:///tmp/repo"] } },
      { method: "RevertToCascadeStep", body: { cascadeId: "copy-1", stepIndex: 4 } },
      { method: "DeleteCascadeTrajectory", body: { cascadeId: "copy-1" } },
    ]);
  });

  test("사본도 만들지 못하면 가르기의 거절을 던지고, 자르지 못한 사본은 남기지 않는다", async () => {
    const refuse = (): JSONValue => { throw new Error("forking is not supported"); };
    const none = fakeServer({ GetCascadeTrajectorySteps: STEPS, ForkConversation: refuse, StartCascade: () => { throw new Error("no base"); } });
    const first = harness({ server: none });
    await first.connection.open();
    await expect(first.connection.fork()).rejects.toThrow("forking is not supported");
    const uncut = fakeServer({ GetCascadeTrajectorySteps: STEPS, ForkConversation: refuse, StartCascade: { cascadeId: "copy-2" }, RevertToCascadeStep: () => { throw new Error("cannot revert"); } });
    const second = harness({ server: uncut });
    await second.connection.open();
    await expect(second.connection.fork({ turn: 1 })).rejects.toThrow("forking is not supported");
    expect(uncut.calls.at(-1)).toEqual({ method: "DeleteCascadeTrajectory", body: { cascadeId: "copy-2" } });
  });

  test("서버의 포트는 그 프로세스의 로그에서 읽고, 요청마다 CSRF 머리를 싣는다 — 오류는 서버의 말로 던진다", async () => {
    const home = mkdtempSync(join(tmpdir(), "agy-ls-"));
    roots.push(home);
    const seen: { path: string; csrf: string | null; body: unknown }[] = [];
    const http = Bun.serve({
      hostname: "127.0.0.1", port: 0,
      fetch: async (request) => {
        const path = new URL(request.url).pathname;
        const raw = new Uint8Array(await request.arrayBuffer());
        const streaming = request.headers.get("content-type") === "application/connect+json";
        seen.push({ path, csrf: request.headers.get("x-codeium-csrf-token"), body: JSON.parse(new TextDecoder().decode(streaming ? raw.subarray(5) : raw)) });
        if (path.endsWith("/Broken")) return Response.json({ code: "internal", message: "internal: 가를 수 없습니다 (error ID: abc123)" }, { status: 500 });
        if (path.endsWith("/StreamAgentStateUpdates")) return new Response(Buffer.concat([envelope({ update: { n: 1 } }), envelope({ update: { n: 2 } }), envelope({}, 2)]));
        if (path.endsWith("/StreamBroken")) return new Response(Buffer.concat([envelope({ update: { n: 1 } }), envelope({ error: { code: "unavailable", message: "대화가 없습니다" } }, 2)]));
        return Response.json({ ok: true });
      },
    });
    try {
      const logs = join(home, ".gemini", "antigravity-cli", "log");
      mkdirSync(logs, { recursive: true });
      const server = new AgyLanguageServer({ csrf: "token-1", home, pid: () => 4242 });
      expect(await server.available(50)).toBe(false);
      writeFileSync(join(logs, "acp-server-20261125_171757-4242.log"), [
        "I1125 server.go:1328] Language server listening on random port at 1 for HTTPS (gRPC)",
        `I1125 server.go:1336] Language server listening on random port at ${http.port} for HTTP`,
        "",
      ].join("\n"));
      writeFileSync(join(logs, "acp-server-20261125_171757-9999.log"), "I1125 server.go:1336] Language server listening on random port at 2 for HTTP\n");
      expect(await server.available()).toBe(true);
      expect(await server.call("GetMcpServerStates", { a: 1 })).toEqual({ ok: true });
      expect(seen[0]).toEqual({ path: "/exa.language_server_pb.LanguageServerService/GetMcpServerStates", csrf: "token-1", body: { a: 1 } });
      await expect(server.call("Broken")).rejects.toThrow(/^가를 수 없습니다$/);
      const frames: JSONValue[] = [];
      for await (const frame of server.stream("StreamAgentStateUpdates", { conversationId: "c-1" }, new AbortController().signal)) frames.push(frame);
      expect(frames).toEqual([{ update: { n: 1 } }, { update: { n: 2 } }]);
      const sent = seen.find((entry) => entry.path.endsWith("/StreamAgentStateUpdates"))!;
      expect(sent).toMatchObject({ csrf: "token-1", body: { conversationId: "c-1" } });
      const broken = (async () => { for await (const _frame of server.stream("StreamBroken", {}, new AbortController().signal)) {} })();
      await expect(broken).rejects.toThrow("대화가 없습니다");
    } finally {
      await http.stop(true);
    }
  });
});

function envelope(message: JSONValue, flags = 0): Uint8Array {
  const json = new TextEncoder().encode(JSON.stringify(message));
  const framed = new Uint8Array(5 + json.length);
  framed[0] = flags;
  new DataView(framed.buffer).setUint32(1, json.length, false);
  framed.set(json, 5);
  return framed;
}

describe("상태 흐름", () => {
  const step = (type: string, status: string, extra: JSONObject = {}): JSONObject => ({ type: `CORTEX_STEP_TYPE_${type}`, status: `CORTEX_STEP_STATUS_${status}`, ...extra });
  const steps = (entries: [number, JSONObject][]): JSONObject => ({ mainTrajectoryUpdate: { stepsUpdate: { indices: entries.map(([index]) => index), steps: entries.map(([, entry]) => entry) } } });

  test("봉투는 조각의 경계와 무관하게 떼어 낸다", () => {
    const reader = new EnvelopeReader();
    const bytes = Buffer.concat([envelope({ a: "가나다" }), envelope({ b: 2 }), envelope({}, 2)]);
    const frames = [...reader.push(bytes.subarray(0, 3)), ...reader.push(bytes.subarray(3, 9)), ...reader.push(bytes.subarray(9, bytes.length - 1)), ...reader.push(bytes.subarray(bytes.length - 1))];
    expect(frames).toEqual([{ end: false, message: { a: "가나다" } }, { end: false, message: { b: 2 } }, { end: true, message: {} }]);
  });

  test("하위 대화는 띄운 호출과 짝지어 낸다 — 호출 id 는 같은 차례의 앞 단계에서 본 것이다", () => {
    const reader = new FlowReader({ main: true, past: false });
    expect(reader.read({ update: { status: "CASCADE_RUN_STATUS_IDLE", fullyIdle: true } })).toMatchObject({ first: true, idle: true, running: false, children: [] });
    reader.read({ update: steps([[2, step("GENERIC", "RUNNING", { metadata: { toolCall: { id: "call-1", name: "invoke_subagent" } } })]]) });
    const invoked = steps([[2, step("INVOKE_SUBAGENT", "DONE", { invokeSubagent: { results: [{ conversationId: "child-1" }, { conversationId: "child-2" }] } })]]);
    expect(reader.read({ update: { status: "CASCADE_RUN_STATUS_RUNNING", ...invoked } })).toMatchObject({
      running: true, first: false,
      children: [{ conversationID: "child-1", stepIndex: 2, toolCallID: "call-1" }, { conversationID: "child-2", stepIndex: 2, toolCallID: "call-1" }],
    });
    expect(reader.read({ update: invoked }).children).toEqual([]);
    expect(reader.stepIndex("call-1")).toBe(2);
  });

  test("처음부터 있던 하위 대화는 다시 흘려 받은 대화에서만 낸다 — 호출 id 는 없다(단계를 따로 읽는다)", () => {
    const past = steps([[2, step("INVOKE_SUBAGENT", "DONE", { invokeSubagent: { results: [{ conversationId: "child-1" }] } })]]);
    expect(new FlowReader({ main: true, past: false }).read({ update: past }).children).toEqual([]);
    expect(new FlowReader({ main: true, past: true }).read({ update: past }).children).toEqual([{ conversationID: "child-1", stepIndex: 2 }]);
  });

  test("뒤로 넘어간 명령은 그 호출의 작업으로 서고 단계가 끝나면 끝난다", () => {
    const reader = new FlowReader({ main: true, past: false });
    reader.read({ update: {} });
    const running = { backgroundTasksUpdate: { indices: [0], backgroundTasks: [{
      taskSnapshot: { taskId: "s/task-2", description: "sleep 20; echo done", stepIndex: 2, logUri: "file:///brain/s/tasks/task%202.log" },
      step: step("GENERIC", "RUNNING", { metadata: { toolCall: { id: "call-9" } } }),
    }] } };
    expect(reader.read({ update: running }).tasks).toEqual([{
      id: "tool:call-9", title: "sleep 20; echo done", state: "running", backgrounded: true, toolUseID: "call-9", outputFile: "/brain/s/tasks/task 2.log",
    }]);
    const failed = steps([[2, step("RUN_COMMAND", "DONE", { taskDetails: { id: "s/task-2" }, runCommand: { exitCode: 1 } })]]);
    expect(reader.read({ update: failed }).tasks).toEqual([{ id: "tool:call-9", state: "failed" }]);
    reader.read({ update: running });
    expect(reader.read({ update: { backgroundTasksUpdate: {} } }).tasks).toEqual([{ id: "tool:call-9", state: "completed" }]);
    expect(new FlowReader({ main: false, past: true }).read({ update: running }).tasks).toEqual([]);
  });

  test("압축은 새로 선 것만 알리고, 컨텍스트는 종류별로 나눠 낸다", () => {
    const reader = new FlowReader({ main: true, past: true });
    const checkpoint = (index: number): JSONObject => steps([[index, step("CHECKPOINT", "DONE", { checkpoint: {} })]]);
    expect(reader.read({ update: checkpoint(3) }).updates).toEqual([]);
    expect(reader.read({ update: checkpoint(7) }).updates).toEqual([{ kind: "compaction", id: "checkpoint-7", status: "completed" }]);
    expect(reader.read({ update: checkpoint(7) }).updates).toEqual([]);
    const usage = { estimatedTokensUsed: 1500, maxContextTokens: 2000, tokenGroups: [
      { name: "System Prompt", type: "TOKEN_TYPE_SYSTEM_PROMPT", numTokens: 1000 }, { name: "Chat Messages", type: "TOKEN_TYPE_CHAT_MESSAGES", numTokens: 400 },
      { name: "새 종류", type: "TOKEN_TYPE_NEW", numTokens: 100 },
    ] };
    const breakdown: ContextUsage = {
      categories: [
        { name: "System prompt", tokens: 1000, kind: "used" }, { name: "Messages", tokens: 400, kind: "used" }, { name: "새 종류", tokens: 100, kind: "used" },
        { name: "Free space", tokens: 500, kind: "free" },
      ],
      totalTokens: 1500, maxTokens: 2000, isAutoCompactEnabled: false,
    };
    expect(contextUsageFromFlow(usage)).toEqual(breakdown);
    expect(reader.read({ update: { contextWindowUsage: usage } }).updates).toEqual([{ kind: "usage", used: 1500, size: 2000, breakdown }]);
    expect(contextUsageFromFlow({})).toBeUndefined();
  });

  test("흐름을 받는 연결은 하위 대화를 살아서 흘려 받아 띄운 호출 아래로 낸다 — 턴 끝에 다시 읽는 길은 없다", async () => {
    const flow = fakeFlow();
    const server = { ...fakeServer(), stream: flow.stream };
    const { fake, connection, updates, tasks } = harness({ server });
    flow.push("fake-session-1", { status: "CASCADE_RUN_STATUS_IDLE", fullyIdle: true });
    await connection.open();
    expect(connection.subagents).toBeUndefined();
    updates.length = 0;
    fake.replays.set("child-1", [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "부모가 준 지시" } },
      { sessionUpdate: "usage_update", used: 10, size: 100 },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "하위 답" } },
      { sessionUpdate: "tool_call", toolCallId: "t-child", name: "run_command", kind: "execute", status: "in_progress", rawInput: {} },
    ]);
    flow.push("fake-session-1", steps([[2, step("GENERIC", "RUNNING", { metadata: { toolCall: { id: "call-1", name: "invoke_subagent" } } })]]));
    flow.push("fake-session-1", steps([[2, step("INVOKE_SUBAGENT", "DONE", { invokeSubagent: { results: [{ conversationId: "child-1" }] } })]]));
    await until(() => updates.length >= 2);
    expect(updates).toEqual([
      { kind: "agentText", text: "하위 답", parentToolUseID: "call-1" },
      { kind: "toolCall", created: true, update: { toolCallId: "t-child", name: "run_command", kind: "execute", status: "in_progress", rawInput: {}, parentToolUseID: "call-1" } },
    ]);
    expect(fake.sessionParams.at(-1)).toMatchObject({ method: "session/load", params: { sessionId: "child-1" } });
    fake.update("child-1", { sessionUpdate: "tool_call_update", toolCallId: "t-child", status: "completed" });
    fake.update("stranger", { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "남의 말" } });
    await until(() => updates.length >= 3);
    expect(updates.slice(2)).toEqual([{ kind: "toolCall", created: false, update: { toolCallId: "t-child", status: "completed", parentToolUseID: "call-1" } }]);
    await until(() => flow.opened.includes("child-1"));
    flow.push("fake-session-1", { backgroundTasksUpdate: { backgroundTasks: [{ taskSnapshot: { taskId: "s/task-4", description: "sleep 9", stepIndex: 4 }, step: step("GENERIC", "RUNNING", { metadata: { toolCall: { id: "call-4" } } }) }] } });
    flow.push("fake-session-1", steps([[5, step("CHECKPOINT", "DONE")]]));
    await until(() => tasks.length >= 1 && updates.length >= 4);
    expect(tasks).toEqual([{ id: "tool:call-4", title: "sleep 9", state: "running", backgrounded: true, toolUseID: "call-4" }]);
    expect(updates[3]).toEqual({ kind: "compaction", id: "checkpoint-5", status: "completed" });
    await connection.close();
  });

  test("다시 흘려 받은 대화는 처음부터 있던 하위 대화를 세션이 열리기 전에 흘려 받는다 — 띄운 호출은 단계를 읽어 안다", async () => {
    const flow = fakeFlow();
    const base = fakeServer({ GetCascadeTrajectorySteps: (body) => ({ steps: body.stepOffset === 2 ? [{ metadata: { toolCall: { id: "call-old" } } }] : [] }) });
    const server = { ...base, stream: flow.stream };
    const { fake, connection, updates } = harness({ server, open: { kind: "resume", sessionID: "past", replay: true } });
    fake.replays.set("past", [{ sessionUpdate: "tool_call", toolCallId: "call-old", name: "invoke_subagent", kind: "other", status: "completed", rawInput: {} }]);
    fake.replays.set("child-old", [{ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "지난 하위 답" } }]);
    flow.push("past", { fullyIdle: true, ...steps([[2, step("INVOKE_SUBAGENT", "DONE", { invokeSubagent: { results: [{ conversationId: "child-old" }] } })]]) });
    flow.push("child-old", { status: "CASCADE_RUN_STATUS_IDLE", fullyIdle: true });
    await connection.open();
    expect(updates.at(-1)).toEqual({ kind: "agentText", text: "지난 하위 답", parentToolUseID: "call-old" });
    expect(base.calls.find((call) => call.method === "GetCascadeTrajectorySteps")!.body).toEqual({ cascadeId: "past", stepOffset: 2 });
    await connection.close();
  });

  test("다 돈 하위 대화와 돌지 않는 하위 대화는 그만 듣는다 — 본 대화는 멈출 때까지 듣는다", async () => {
    const flow = fakeFlow();
    const downs: number[] = [];
    const agy = new AgyFlow({ call: async () => ({}), stream: flow.stream }, {
      child: () => undefined, backgroundTask: () => undefined, update: () => undefined, down: () => downs.push(1),
    }, { past: false, childIdleGraceMs: 20 });
    flow.push("main", { fullyIdle: true });
    expect(await agy.start("main", 1_000)).toBe(true);
    flow.push("idle-child", { status: "CASCADE_RUN_STATUS_IDLE", fullyIdle: true });
    agy.watchChild("idle-child", false);
    await until(() => flow.closed.includes("idle-child"));
    flow.push("ran-child", { status: "CASCADE_RUN_STATUS_RUNNING" });
    flow.push("ran-child", { status: "CASCADE_RUN_STATUS_IDLE", fullyIdle: true });
    agy.watchChild("ran-child", false);
    await until(() => flow.closed.includes("ran-child"));
    expect(agy.live).toBe(true);
    expect(flow.closed).not.toContain("main");
    agy.stop();
    await until(() => flow.closed.includes("main"));
    expect(agy.live).toBe(false);
    expect(downs).toEqual([]);
  });

  test("받던 흐름이 끊기면 다시 붙고, 끝내 못 붙으면 끊겼다고 알린다", async () => {
    let attempts = 0;
    const downs: number[] = [];
    const stream = async function* (): AsyncGenerator<JSONValue> {
      attempts += 1;
      if (attempts === 1) yield { update: { fullyIdle: true } };
      throw new Error("끊겼습니다");
    };
    const agy = new AgyFlow({ call: async () => ({}), stream }, {
      child: () => undefined, backgroundTask: () => undefined, update: () => undefined, down: () => downs.push(1),
    }, { past: false, retryDelayMs: 1 });
    expect(await agy.start("main", 1_000)).toBe(true);
    await until(() => downs.length === 1);
    expect(attempts).toBe(4);
    expect(agy.live).toBe(false);
  });

  test("흐름의 첫 메시지가 오지 않으면 하위 대화를 턴 끝에 다시 읽는 길로 남는다", async () => {
    const server = { ...fakeServer(), stream: async function* (): AsyncGenerator<JSONValue> { throw new Error("unimplemented"); } };
    const { connection } = harness({ server, children: ["child-1"] });
    const opened = await connection.open();
    expect(opened.abilities.fork).toBe(true);
    expect(connection.subagents?.tool).toBe("invoke_subagent");
  });
});

describe("닫기 — 글을 받지 않은 세션", () => {
  const prompt = { text: "안녕", images: [], files: [] };

  test("새로 만들어 글을 한 번도 보내지 않은 세션을 버리며 닫으면 그 대화를 지운 뒤 닫는다 — 닫기만 하면 빈 대화가 agy 에 남는다", async () => {
    let wire: FakeAgy | undefined;
    const closedAtDelete: string[][] = [];
    const server = fakeServer({ DeleteCascadeTrajectory: () => {
      closedAtDelete.push([...wire!.closed]);
      return {};
    } });
    const { fake, connection } = harness({ server });
    wire = fake;
    await connection.open();
    await connection.close({ discard: true });
    expect(server.calls).toEqual([
      { method: "GetCascadeTrajectorySteps", body: { cascadeId: "fake-session-1" } },
      { method: "DeleteCascadeTrajectory", body: { cascadeId: "fake-session-1" } },
    ]);
    expect(closedAtDelete).toEqual([[]]);
    expect(fake.closed).toEqual(["fake-session-1"]);
    expect(fake.prompts).toEqual([]);
  });

  test("버린다고 하지 않은 닫기는 지우지 않는다 — 목록에 남겨 이어 열 세션이다", async () => {
    const server = fakeServer();
    const { fake, connection } = harness({ server });
    await connection.open();
    await connection.close();
    expect(server.calls).toEqual([]);
    expect(fake.closed).toEqual(["fake-session-1"]);
  });

  test("글을 보낸 세션은 버리며 닫아도 지우지 않는다 — 답이 오기 전에 닫혀도", async () => {
    const answered = fakeServer();
    const done = harness({ server: answered });
    await done.connection.open();
    await done.connection.prompt(prompt);
    await done.connection.close({ discard: true });
    expect(answered.calls).toEqual([]);
    expect(done.fake.closed).toEqual(["fake-session-1"]);
    const pending = fakeServer();
    const turning = harness({ server: pending });
    let release: () => void = () => undefined;
    turning.fake.script = () => new Promise<void>((resolve) => { release = resolve; });
    await turning.connection.open();
    const turn = turning.connection.prompt(prompt);
    await turning.connection.close({ discard: true });
    expect(pending.calls).toEqual([]);
    release();
    await turn;
  });

  test("이어 연 세션과 갈래는 버리며 닫아도 지우지 않는다 — 이 연결이 만든 대화가 아니다", async () => {
    for (const replay of [true, false]) {
      const server = fakeServer();
      const { fake, connection } = harness({ server, open: { kind: "resume", sessionID: "forked-1", replay } });
      await connection.open();
      await connection.close({ discard: true });
      expect(server.calls).toEqual([]);
      expect(fake.closed).toEqual(["forked-1"]);
    }
  });

  test("지우지 못해도 닫기는 간다 — 서버에 붙지 못했거나, 단계가 있다고 답했거나, 지우기가 실패했다", async () => {
    const unreachable = { ...fakeServer(), available: async () => false };
    const apart = harness({ server: unreachable });
    await apart.connection.open();
    await apart.connection.close({ discard: true });
    expect(unreachable.calls).toEqual([]);
    expect(apart.fake.closed).toEqual(["fake-session-1"]);
    const stepped = fakeServer({ GetCascadeTrajectorySteps: { steps: [{ type: "CORTEX_STEP_TYPE_USER_INPUT" }] } });
    const written = harness({ server: stepped });
    await written.connection.open();
    await written.connection.close({ discard: true });
    expect(stepped.calls.map((call) => call.method)).toEqual(["GetCascadeTrajectorySteps"]);
    expect(written.fake.closed).toEqual(["fake-session-1"]);
    const failing = fakeServer({ DeleteCascadeTrajectory: () => { throw new Error("대화가 없습니다"); } });
    const refused = harness({ server: failing });
    await refused.connection.open();
    await refused.connection.close({ discard: true });
    expect(failing.calls.map((call) => call.method)).toEqual(["GetCascadeTrajectorySteps", "DeleteCascadeTrajectory"]);
    expect(refused.fake.closed).toEqual(["fake-session-1"]);
    const bare = harness();
    await bare.connection.open();
    await bare.connection.close({ discard: true });
    expect(bare.fake.closed).toEqual(["fake-session-1"]);
  });

  test("세션 id 를 받기 전의 닫기는 지울 것도 닫을 것도 없다", async () => {
    const server = fakeServer();
    const { fake, connection } = harness({ server });
    await connection.close({ discard: true });
    expect(server.calls).toEqual([]);
    expect(fake.closed).toEqual([]);
  });

  test("버린 빈 대화는 떠 있는 형제 프로세스에서도 지운다 — 제 프로세스가 먼저이고, 형제가 다 답한 뒤에 닫는다", async () => {
    const blanks = new AgyBlanks();
    const order: string[] = [];
    const tracing = (name: string) => fakeServer({ DeleteCascadeTrajectory: (body) => {
      order.push(`${name}:${String(body.cascadeId)}`);
      return {};
    } });
    const mine = harness({ blanks, server: tracing("나"), stdio: { sessionID: "blank-1" } });
    const tab = harness({ blanks, server: tracing("탭"), stdio: { sessionID: "tab-1" } });
    const resumed = harness({ blanks, server: tracing("이어 연"), open: { kind: "resume", sessionID: "past", replay: true } });
    await mine.connection.open();
    await tab.connection.open();
    await tab.connection.prompt(prompt);
    await resumed.connection.open();
    await mine.connection.close({ discard: true });
    expect(order[0]).toBe("나:blank-1");
    expect(order.slice(1).sort()).toEqual(["이어 연:blank-1", "탭:blank-1"]);
    expect(mine.fake.closed).toEqual(["blank-1"]);
    expect(tab.fake.closed).toEqual([]);
    order.length = 0;
    await tab.connection.close({ discard: true });
    expect(order).toEqual([]);
  });

  test("서버에 아직 붙지 못한 형제는 붙은 뒤에 지운다 — 나간 형제는 부르지 않는다", async () => {
    const blanks = new AgyBlanks();
    let up = false;
    const late = { ...fakeServer(), available: async () => up };
    const booting = harness({ blanks, server: late, stdio: { sessionID: "late-1" } });
    const gone = fakeServer();
    const exited = harness({ blanks, server: gone, stdio: { sessionID: "gone-1" } });
    await exited.connection.open();
    exited.fake.exit(0);
    await until(() => !exited.connection.isRunning);
    await Bun.sleep(1);
    const mine = harness({ blanks, server: fakeServer(), stdio: { sessionID: "blank-1" } });
    await mine.connection.open();
    await mine.connection.close({ discard: true });
    expect(late.calls).toEqual([]);
    expect(gone.calls).toEqual([]);
    up = true;
    await booting.connection.open();
    await until(() => late.calls.length === 1);
    expect(late.calls).toEqual([{ method: "DeleteCascadeTrajectory", body: { cascadeId: "blank-1" } }]);
    const next = harness({ blanks, server: fakeServer(), stdio: { sessionID: "blank-2" } });
    await next.connection.open();
    await next.connection.close({ discard: true });
    expect(late.calls.map((call) => call.body.cascadeId)).toEqual(["blank-1", "blank-2"]);
  });

  test("제 프로세스에서 지우지 못한 대화는 형제에게도 지우게 하지 않는다", async () => {
    const blanks = new AgyBlanks();
    const sibling = fakeServer();
    const other = harness({ blanks, server: sibling, stdio: { sessionID: "tab-1" } });
    await other.connection.open();
    const stepped = harness({ blanks, server: fakeServer({ GetCascadeTrajectorySteps: { steps: [{ type: "CORTEX_STEP_TYPE_USER_INPUT" }] } }), stdio: { sessionID: "written-1" } });
    await stepped.connection.open();
    await stepped.connection.close({ discard: true });
    const failing = harness({ blanks, server: fakeServer({ DeleteCascadeTrajectory: () => { throw new Error("대화가 없습니다"); } }), stdio: { sessionID: "refused-1" } });
    await failing.connection.open();
    await failing.connection.close({ discard: true });
    expect(sibling.calls).toEqual([]);
  });
});

describe("어휘와 모드", () => {
  const AGY_MODES = { current: "default", ids: ["default", "accept-edits", "auto", "plan"] };

  test("agy 의 모드 id 는 중립 id 로 내고, 보낼 때는 agy 의 id 로 맞바꾼다", async () => {
    const { fake, connection } = harness({ stdio: { modes: AGY_MODES } });
    const opened = await connection.open();
    expect(opened.modes?.modes.map((mode) => mode.id)).toEqual(["default", "acceptEdits", "auto", "plan", "bypassPermissions"]);
    expect(opened.configOptions?.find((option) => option.category === "mode")?.options.map((choice) => choice.value))
      .toEqual(["default", "acceptEdits", "auto", "plan", "bypassPermissions"]);
    const options = await connection.setConfig("mode", "acceptEdits");
    expect(fake.configChanges).toEqual([{ configId: "mode", value: "accept-edits" }]);
    expect(options?.find((option) => option.category === "mode")?.currentValue).toBe("acceptEdits");
    expect(decodeSessionUpdate({ sessionUpdate: "current_mode_update", currentModeId: "accept-edits" })).toEqual({ kind: "mode", modeID: "acceptEdits" });
  });

  const REQUEST: JSONObject = {
    toolCall: { toolCallId: "b1", name: "run_command", kind: "execute", rawInput: { CommandLine: "npm test" } },
    options: [{ optionId: "allow", name: "Allow", kind: "allow_once" }, { optionId: "deny", name: "Deny", kind: "reject_once" }],
  };

  test("권한 건너뛰기 — 다시 띄우지 않고 켜고 끈다. 켜져 있는 동안의 요청에만 표를 단다", async () => {
    const { fake, connection, permissions, updates } = harness({ stdio: { modes: { ...AGY_MODES, current: "plan" } } });
    const opened = await connection.open();
    expect(opened.modes?.modes.at(-1)?.id).toBe("bypassPermissions");
    expect(opened.modes?.current).toBe("plan");
    const on = await connection.setConfig("mode", "bypassPermissions");
    expect(fake.configChanges).toEqual([{ configId: "mode", value: "default" }]);
    expect(on?.find((option) => option.category === "mode")?.currentValue).toBe("bypassPermissions");
    await fake.request("session/request_permission", { sessionId: "fake-session-1", ...REQUEST });
    expect(permissions.at(-1)?.autoApprove).toBe(true);
    await fake.request("session/request_permission", { sessionId: "child-1", ...REQUEST });
    expect(permissions.at(-1)?.autoApprove).toBe(true);
    updates.length = 0;
    fake.update("fake-session-1", { sessionUpdate: "current_mode_update", currentModeId: "default" });
    await Bun.sleep(5);
    expect(updates).toEqual([]);
    const off = await connection.setConfig("mode", "acceptEdits");
    expect(fake.configChanges.at(-1)).toEqual({ configId: "mode", value: "accept-edits" });
    expect(off?.find((option) => option.category === "mode")?.currentValue).toBe("acceptEdits");
    await fake.request("session/request_permission", { sessionId: "fake-session-1", ...REQUEST });
    expect(permissions.at(-1)?.autoApprove).toBeUndefined();
  });

  test("권한 건너뛰기로 띄운 세션은 처음부터 그 모드다 — 계획 모드로 이어 열렸으면 default 로 둔다. 모델만 묻는 기동에는 더하지 않는다", async () => {
    const skipped = harness({ spec: baseSpec({ skipPermissions: true }), open: { kind: "resume", sessionID: "old", replay: true }, stdio: { modes: { ...AGY_MODES, current: "plan" } } });
    const opened = await skipped.connection.open();
    expect(skipped.fake.configChanges).toEqual([{ configId: "mode", value: "default" }]);
    expect(opened.modes?.current).toBe("bypassPermissions");
    expect(opened.configOptions?.find((option) => option.category === "mode")?.currentValue).toBe("bypassPermissions");
    const bare = harness({ spec: baseSpec({ bare: true, skipPermissions: true }), stdio: { modes: AGY_MODES } });
    expect((await bare.connection.open()).modes?.modes.map((mode) => mode.id)).toEqual(["default", "acceptEdits", "auto", "plan"]);
    await bare.fake.request("session/request_permission", { sessionId: "fake-session-1", ...REQUEST });
    expect(bare.permissions.at(-1)?.autoApprove).toBeUndefined();
  });

  test("agy 의 모드를 바꾸지 못하면 — 켜기는 켜지지 않고, 끄기는 그래도 꺼진다", async () => {
    const { fake, connection, permissions, updates } = harness({ stdio: { modes: { ...AGY_MODES, current: "plan" } } });
    await connection.open();
    fake.configError = { code: -32603, message: "모드를 못 바꿈" };
    await expect(connection.setConfig("mode", "bypassPermissions")).rejects.toThrow("모드를 못 바꿈");
    await fake.request("session/request_permission", { sessionId: "fake-session-1", ...REQUEST });
    expect(permissions.at(-1)?.autoApprove).toBeUndefined();
    fake.configError = undefined;
    await connection.setConfig("mode", "bypassPermissions");
    fake.configError = { code: -32603, message: "모드를 못 바꿈" };
    await expect(connection.setConfig("mode", "plan")).rejects.toThrow("모드를 못 바꿈");
    expect(updates.at(-1)).toEqual({ kind: "mode", modeID: "default" });
    await fake.request("session/request_permission", { sessionId: "fake-session-1", ...REQUEST });
    expect(permissions.at(-1)?.autoApprove).toBeUndefined();
  });

  test("세션 — 도는 턴에서 건너뛰기를 고르면 그 뒤의 요청을 앱이 허용한다. 관문이 묻게 한 것과 판정하지 못한 것은 사람에게 남긴다", async () => {
    const fake = new FakeAgy({ modes: AGY_MODES });
    const spec = baseSpec({ gateCommand: "soguem" });
    const definition = agyAgent({ workspace: "/tmp/unused" });
    const live = new LiveSessionController({
      id: "bypass", claims: new SessionClaims(() => false),
      start: {
        agent: definition, spec,
        connection: new AgyConnection({ spec, open: { kind: "new" }, command: { argv: [], cwd: spec.cwd, env: {} }, sessionParams: {}, subagentSessions: () => [], transport: fake }),
      },
    });
    const ask = (id: string, command: string) => fake.request("session/request_permission", {
      sessionId: fake.sessionID, ...REQUEST, toolCall: { toolCallId: id, name: "run_command", kind: "execute", rawInput: { CommandLine: command } },
    });
    const allowed = { outcome: { outcome: "selected", optionId: "allow" } };
    let finish: () => void = () => undefined;
    fake.script = () => new Promise<void>((resolve) => { finish = resolve; });
    live.start("해 줘");
    await until(() => fake.prompts.length === 1);
    live.setPermissionMode("bypassPermissions");
    await until(() => live.snapshot.status.permissionMode === "bypassPermissions");
    expect(live.snapshot.status.isTurnActive).toBe(true);
    live.notePassed("Bash", "npm test");
    expect(await ask("c1", "npm test")).toEqual(allowed);
    expect(live.snapshot.pending).toEqual([]);
    void ask("c2", "npm test");
    await until(() => live.snapshot.pending.length === 1);
    live.respond(live.snapshot.pending[0]!.requestID, { kind: "selected", optionId: "deny" });
    await until(() => live.snapshot.pending.length === 0);
    live.notePassed("Bash", "ls");
    void ask("c3", "rm -rf build");
    await until(() => live.snapshot.pending.length === 1);
    live.respond(live.snapshot.pending[0]!.requestID, { kind: "selected", optionId: "deny" });
    await until(() => live.snapshot.pending.length === 0);
    live.noteGuard("Bash", "gh pr comment 1", "관문이 물었습니다");
    void ask("c4", "gh pr comment 1");
    await until(() => live.snapshot.pending.length === 1);
    expect(live.snapshot.pending[0]).toMatchObject({ kind: "permission", request: { guardReason: "관문이 물었습니다" } });
    live.respond(live.snapshot.pending[0]!.requestID, { kind: "selected", optionId: "deny" });
    await until(() => live.snapshot.pending.length === 0);
    live.setPermissionMode("default");
    await until(() => live.snapshot.status.permissionMode === "default");
    live.notePassed("Bash", "npm test");
    void ask("c5", "npm test");
    await until(() => live.snapshot.pending.length === 1);
    live.respond(live.snapshot.pending[0]!.requestID, { kind: "selected", optionId: "allow" });
    finish();
    await live.close();
  });

  test("실행 인자 — 주 에이전트를 싣고(권한 건너뛰기는 연결이 한다), stdio 에 길이 없는 칸은 띄우기를 거절한다", () => {
    const root = mkdtempSync(join(tmpdir(), "soguem-agy-args-"));
    roots.push(root);
    const definition = agyAgent({ workspace: root });
    expect(definition.command(baseSpec()).argv).toEqual(["/bin/agy", "acp", "--add-dir", root]);
    expect(definition.command(baseSpec({ persona: "review-agent", skipPermissions: true })).argv)
      .toEqual(["/bin/agy", "acp", "--agent", "review-agent", "--add-dir", root]);
    expect(() => definition.validate(baseSpec({ thinkingOff: true }))).toThrow("생각");
    expect(() => definition.validate(baseSpec({ deniedTools: ["Bash"] }))).toThrow("관문");
    expect(() => definition.validate(baseSpec({ bare: true, isolated: true }))).not.toThrow();
  });

  test("하위 에이전트를 띄우는 호출에는 중립 표식을 단다 — 관문의 말씨가 권한 요청의 셸 명령을 읽는다", () => {
    const decoded = decodeSessionUpdate({
      sessionUpdate: "tool_call", toolCallId: "c1", name: "invoke_subagent", kind: "other", status: "in_progress",
      rawInput: { Role: "Test Runner", TypeName: "research", Prompt: "테스트를 돌려라\n둘째 줄", Model: "gemini-3.8-flash" },
    });
    expect(decoded.kind === "toolCall" && decoded.update.subagent).toEqual({ type: "research", task: "Test Runner", prompt: "테스트를 돌려라\n둘째 줄", model: "gemini-3.8-flash" });
    const other = decodeSessionUpdate({ sessionUpdate: "tool_call", toolCallId: "c2", name: "run_command", kind: "execute", status: "in_progress", rawInput: { CommandLine: "ls" } });
    expect(other.kind === "toolCall" && other.update.subagent).toBeUndefined();
    const gate = agyAgent({ workspace: "/tmp/unused" }).gate;
    expect(gate.command({ CommandLine: "npm test" })).toBe("npm test");
    expect(gate.command({ Input: "y" })).toBe("y");
    expect(gate.command({ Query: "x" })).toBeUndefined();
  });

  test("입력에서 화면이 먼저 보는 것을 뽑아 싣는다 — 화면은 이 에이전트의 칸 이름을 모른다", () => {
    const facts = (rawInput: JSONObject) => {
      const decoded = decodeSessionUpdate({ sessionUpdate: "tool_call", toolCallId: "c", name: "tool", kind: "other", status: "in_progress", rawInput });
      return decoded.kind === "toolCall" ? decoded.update.facts : undefined;
    };
    expect(facts({ CommandLine: "npm test", Cwd: "/repo", toolSummary: "테스트를 돌린다" })).toEqual({ command: "npm test", summary: "npm test" });
    expect(facts({ Path: "/repo/src/a.ts", StartLine: 1 })).toEqual({ path: "/repo/src/a.ts", summary: "a.ts" });
    expect(facts({ AbsolutePath: "/repo/src/a.ts" })).toEqual({ path: "/repo/src/a.ts", summary: "a.ts" });
    expect(facts({ TargetFile: "/repo/b.ts", CodeContent: "x" })).toEqual({ path: "/repo/b.ts", summary: "b.ts" });
    expect(facts({ Url: "https://example.com/a" })).toEqual({ url: "https://example.com/a", summary: "https://example.com/a" });
    expect(facts({ SearchPath: "/repo", Query: "정렬" })).toEqual({ summary: "/repo" });
    expect(facts({ zeta: "값", toolSummary: "요약" })).toEqual({ summary: "값" });
    expect(facts({ toolSummary: "요약", count: 3 })).toEqual({ summary: "요약" });
    expect(facts({ command: "ls", description: "목록" })).toEqual({ command: "ls", summary: "목록" });
    expect(facts({})).toBeUndefined();
    expect(decodePermissionRequest({ toolCall: { toolCallId: "p", name: "run_command", kind: "execute", rawInput: { CommandLine: "ls" } }, options: [] }))
      .toMatchObject({ input: { CommandLine: "ls" }, facts: { command: "ls", summary: "ls" } });
  });
});

describe("language server 로 하는 일 — 작업 멈추기와 제목", () => {
  const step = (type: string, status: string, extra: JSONObject = {}): JSONObject => ({ type: `CORTEX_STEP_TYPE_${type}`, status: `CORTEX_STEP_STATUS_${status}`, ...extra });
  const steps = (entries: [number, JSONObject][]): JSONObject => ({ mainTrajectoryUpdate: { stepsUpdate: { indices: entries.map(([index]) => index), steps: entries.map(([, entry]) => entry) } } });

  test("제목은 대화의 주석에 건다", async () => {
    const server = fakeServer();
    const { connection } = harness({ server });
    const opened = await connection.open();
    expect(opened.abilities.rename).toBe(true);
    await connection.rename("결제 리팩터링");
    expect(server.calls.at(-1)).toEqual({ method: "UpdateConversationAnnotations", body: { cascadeIds: ["fake-session-1"], annotations: { title: "결제 리팩터링" }, mergeAnnotations: true } });
  });

  test("뒤로 넘어간 명령은 그 단계를 취소해 멈춘다 — 단계는 상태 흐름이 안다", async () => {
    const flow = fakeFlow();
    const server = { ...fakeServer(), stream: flow.stream };
    const { connection, tasks } = harness({ server });
    flow.push("fake-session-1", { status: "CASCADE_RUN_STATUS_IDLE", fullyIdle: true });
    const opened = await connection.open();
    expect(opened.abilities.stopTask).toBe(true);
    flow.push("fake-session-1", steps([[4, step("GENERIC", "RUNNING", { metadata: { toolCall: { id: "call-4", name: "run_command" } } })]]));
    flow.push("fake-session-1", { backgroundTasksUpdate: { backgroundTasks: [{ taskSnapshot: { taskId: "s/task-4", description: "sleep 120", stepIndex: 4 }, step: step("GENERIC", "RUNNING", { metadata: { toolCall: { id: "call-4" } } }) }] } });
    await until(() => tasks.length >= 1);
    await connection.stopTask(tasks[0]!.id);
    expect(server.calls.at(-1)).toEqual({ method: "CancelCascadeSteps", body: { cascadeId: "fake-session-1", stepIndices: [4] } });
    const unknown = await connection.stopTask("tool:모르는-호출").then(() => undefined, (error: unknown) => error);
    expect(agentErrorCode(unknown)).toBe("not-found");
    await connection.close();
  });

  test("상태 흐름에 붙지 못한 세션은 작업을 하나씩 멈추는 길이 없다", async () => {
    const { connection } = harness({ server: fakeServer() });
    const opened = await connection.open();
    expect(opened.abilities.stopTask).toBe(false);
  });
});


describe("세션에 실은 MCP 도구의 결과", () => {
  const STAMPED = "Created At: 2026-11-26T02:12:54+09:00\nCompleted At: 2026-11-26T02:12:54+09:00\n";
  const call = (id: string, status: string, extra: JSONObject = {}): JSONObject => ({
    sessionUpdate: status === "pending" ? "tool_call" : "tool_call_update", toolCallId: id, status, ...extra,
  });
  const toolStep = (id: string, result?: JSONObject, status = "CORTEX_STEP_STATUS_DONE"): JSONObject => ({
    type: "CORTEX_STEP_TYPE_GENERIC", status, metadata: { toolCall: { id, name: "mcp_turn_update_plan" } },
    generic: { args: {}, ...(result !== undefined ? { result } : {}) },
  });
  const results = (updates: readonly SessionUpdate[]) => updates.flatMap((update) => (
    update.kind === "toolCall" && (update.update.text !== undefined || update.update.images !== undefined) ? [update.update] : []
  ));

  test("단계의 글에서 agy 가 붙인 시각 줄과 떼어 낸 그림의 자리를 뗀다", () => {
    expect(agyResultText(`${STAMPED}echo:hi\nsecond line`)).toBe("echo:hi\nsecond line");
    expect(agyResultText(`${STAMPED}shot ok\n[Resource offloaded to file:///h/brain/c/.system_generated/steps/6/media_0.png]`)).toBe("shot ok");
    expect(agyResultText(STAMPED)).toBeUndefined();
    expect(agyResultText("plain")).toBe("plain");
    expect(agyStepResult(toolStep("c", { result: `${STAMPED}ok`, media: [{ mimeType: "image/png", inlineData: "AAAA", uri: "file:///x.png" }, { mimeType: "audio/wav", inlineData: "BBBB" }] })))
      .toEqual({ text: "ok", images: [{ mediaType: "image/png", data: "AAAA" }] });
    expect(agyStepResult(toolStep("c"))).toBeUndefined();
  });

  test("살아 있는 호출이 결과 없이 끝나면 서버의 단계에서 읽어 채운다 — 다른 도구와 결과를 실어 온 호출은 건드리지 않는다", async () => {
    const server = fakeServer({ GetCascadeTrajectorySteps: { steps: [
      { type: "CORTEX_STEP_TYPE_USER_INPUT" }, toolStep("call-1", { result: `${STAMPED}Plan shown (3 steps).` }), toolStep("call-3", { result: `${STAMPED}ignored` }),
    ] } });
    const { fake, connection, updates } = harness({ server });
    await connection.open();
    fake.script = async (wire, { sessionID }) => {
      wire.update(sessionID, call("call-1", "pending", { name: "mcp_turn_update_plan", title: "Run mcp_turn_update_plan", rawInput: {} }));
      wire.update(sessionID, call("call-1", "completed"));
      wire.update(sessionID, call("call-2", "pending", { name: "run_command", rawInput: { CommandLine: "ls" } }));
      wire.update(sessionID, call("call-2", "completed", { rawOutput: { output: "a" } }));
      wire.update(sessionID, call("call-3", "pending", { name: "mcp_turn_wrap_up", rawInput: {} }));
      wire.update(sessionID, call("call-3", "completed", { content: [{ type: "content", content: { type: "text", text: "제 글" } }] }));
      return "end_turn";
    };
    await connection.prompt({ text: "go", images: [], files: [] });
    await until(() => results(updates).some((update) => update.text === "Plan shown (3 steps)."));
    expect(results(updates).map((update) => [update.toolCallId, update.text, update.status])).toEqual([
      ["call-3", "제 글", "completed"], ["call-1", "Plan shown (3 steps).", undefined],
    ]);
    expect(server.calls.filter((entry) => entry.method === "GetCascadeTrajectorySteps")).toHaveLength(1);
  });

  test("다시 흘려 받은 대화는 디스크의 대화에서 읽어 채운다 — 맨몸으로 띄운 연결도 같다. 거기 없는 것만 서버에 묻는다", async () => {
    const replay = [
      call("call-1", "completed", { sessionUpdate: "tool_call", name: "mcp_turn_update_plan", rawInput: {} }),
      call("call-2", "completed", { sessionUpdate: "tool_call", name: "mcp_preview_preview_screenshot", rawInput: {} }),
      call("call-9", "completed", { sessionUpdate: "tool_call", name: "read_file", rawInput: { Path: "/a" } }),
    ];
    const asked: string[] = [];
    const onDisk = (sessionID: string): Map<string, AgyToolResult> => {
      asked.push(sessionID);
      return new Map([["call-1", { text: "Plan shown." }], ["call-9", { text: "읽기의 결과는 채우지 않는다" }]]);
    };
    const bare = harness({ spec: baseSpec({ bare: true }), open: { kind: "resume", sessionID: "past", replay: true }, toolResults: onDisk });
    bare.fake.replay = replay;
    await bare.connection.open();
    expect(results(bare.updates).map((update) => [update.toolCallId, update.text])).toEqual([["call-1", "Plan shown."]]);
    expect(asked).toEqual(["past"]);
    const server = fakeServer({ GetCascadeTrajectorySteps: { steps: [toolStep("call-2", { media: [{ mimeType: "image/png", inlineData: "AAAA" }] })] } });
    const live = harness({ server, open: { kind: "resume", sessionID: "past", replay: true }, toolResults: onDisk });
    live.fake.replay = replay;
    await live.connection.open();
    expect(results(live.updates).map((update) => [update.toolCallId, update.text, update.images?.length])).toEqual([["call-1", "Plan shown.", undefined], ["call-2", undefined, 1]]);
  });

  test("턴 끝에 다시 읽는 하위 대화의 호출에도 채운다", async () => {
    const { fake, connection } = harness({ children: ["child-1"], toolResults: (id) => new Map(id === "child-1" ? [["c-1", { text: "하위 결과" }]] : []) });
    await connection.open();
    fake.replays.set("child-1", [call("c-1", "completed", { sessionUpdate: "tool_call", name: "mcp_knowledge_search", rawInput: {} })]);
    const [transcript] = await connection.subagents!.transcripts();
    expect(results(transcript!).map((update) => [update.toolCallId, update.text])).toEqual([["c-1", "하위 결과"]]);
  });
});

