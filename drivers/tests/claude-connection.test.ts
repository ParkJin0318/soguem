import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type {
  ElicitationRequest, PermissionDecision, PermissionRequest, SessionUpdate,
} from "../../shared/session/agent-protocol.ts";
import type { BackgroundTaskUpdate } from "../../shared/session/background-task.ts";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";
import type { McpServerState } from "../../shared/session/session-panel.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import { claudeAgent, claudeArguments, claudeCommand } from "../claude/agent.ts";
import { claudeContent } from "../claude/connection.ts";
import { projectDirectoryName } from "../claude/history.ts";
import { parsePartialJSON } from "../claude/messages.ts";
import { AgentAuthRequired, agentErrorCode, type AgentConnection, type AgentTurnEvent, type SessionOpen } from "../connection/connection.ts";
import { FakeClaude, streamText, streamTool, toolResult } from "./fake-claude.ts";
import { until } from "./fake-agent.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function baseSpec(patch: Partial<AgentSessionSpec> = {}): AgentSessionSpec {
  return { agent: "claude", cwd: "/tmp/repo", env: { HOME: "/tmp/no-home" }, executable: "/bin/claude", packs: [], mcpServers: [], additionalDirectories: [], ...patch };
}

interface Harness {
  fake: FakeClaude;
  connection: AgentConnection;
  updates: SessionUpdate[];
  permissions: PermissionRequest[];
  questions: ElicitationRequest[];
  tasks: BackgroundTaskUpdate[];
  mcp: McpServerState[][];
  turns: AgentTurnEvent[];
  withdrawn: (AbortSignal | undefined)[];
  decide: (request: PermissionRequest) => PermissionDecision | Promise<PermissionDecision>;
  answer: (request: ElicitationRequest) => JSONValue;
}

function harness(spec: AgentSessionSpec = baseSpec(), open: SessionOpen = { kind: "new" }): Harness {
  const fake = new FakeClaude();
  const made: Harness = {
    fake, updates: [], permissions: [], questions: [], tasks: [], mcp: [], turns: [], withdrawn: [],
    connection: claudeAgent().connect(spec, open, fake),
    decide: (request) => ({ kind: "selected", optionId: request.options.find((option) => option.kind === "allow_once")!.optionId }),
    answer: () => ({ action: "cancel" }),
  };
  made.connection.start({
    update: (update) => made.updates.push(update),
    permission: async (request, withdrawn) => {
      made.permissions.push(request);
      made.withdrawn.push(withdrawn);
      return made.decide(request);
    },
    elicitation: async (request) => {
      made.questions.push(request);
      return made.answer(request);
    },
    backgroundTask: (update) => made.tasks.push(update),
    mcpServers: (servers) => made.mcp.push(servers),
    agentTurn: (event) => made.turns.push(event),
    exited: () => undefined,
  });
  return made;
}

const kinds = (updates: SessionUpdate[]): string[] => updates.map((update) => update.kind);
const initializeOf = (fake: FakeClaude): JSONObject => fake.requests.find((request) => request.subtype === "initialize")!;

describe("실행 인자", () => {
  const flag = (argv: string[], name: string): string | undefined => {
    const at = argv.indexOf(name);
    return at === -1 ? undefined : argv[at + 1];
  };

  test("stream-json 으로 띄우고 조각·되울림·stdio 권한을 켠다 — 세션 id 는 띄우는 쪽이 정한다", () => {
    const argv = claudeArguments(baseSpec(), {}, { sessionID: "new-1", open: { kind: "new" } });
    expect(argv.slice(0, 8)).toEqual([
      "--output-format", "stream-json", "--verbose", "--input-format", "stream-json",
      "--include-partial-messages", "--replay-user-messages", "--permission-prompt-tool=stdio",
    ]);
    expect(argv).toEqual(expect.arrayContaining(["--thinking=adaptive", "--thinking-display", "summarized"]));
    expect(flag(argv, "--session-id")).toBe("new-1");
    expect(argv).not.toContain("--resume");
  });

  test("도는지 한가한지 알리게 env 를 준다 — 없으면 CLI 는 상태를 알리지 않는다", () => {
    expect(claudeCommand(baseSpec(), {}).env).toMatchObject({ CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS: "1" });
  });

  test("CLI 의 헤드리스 이름(sdk-cli)으로 띄우고 요청에는 soguem 을 붙인다 — 공식 SDK 이름(sdk-ts)은 쓰지 않는다", () => {
    expect(claudeCommand(baseSpec(), {}).env).toMatchObject({ CLAUDE_CODE_ENTRYPOINT: "sdk-cli", CLAUDE_AGENT_SDK_CLIENT_APP: "soguem" });
  });

  test("사람이 쓰는 세션은 터미널처럼 Artifact 도구를 켠다 — 헤드리스·온보딩·설정 프로브는 SDK 기본(끔), 사람이 env 로 준 값은 그대로", () => {
    expect(claudeCommand(baseSpec(), {}).env.CLAUDE_CODE_ARTIFACT).toBe("1");
    for (const patch of [{ bare: true }, { isolated: true }, { noBuiltinTools: true }]) {
      expect(claudeCommand(baseSpec(patch), {}).env.CLAUDE_CODE_ARTIFACT).toBeUndefined();
    }
    expect(claudeCommand(baseSpec({ env: { HOME: "/tmp/no-home", CLAUDE_CODE_ARTIFACT: "0" } }), {}).env.CLAUDE_CODE_ARTIFACT).toBe("0");
  });

  test("이어 열기는 --resume, 갈래는 원본을 지점까지 담아 새 id 로 연다", () => {
    const resumed = claudeArguments(baseSpec(), {}, { sessionID: "old", open: { kind: "resume", sessionID: "old", replay: true } });
    expect(flag(resumed, "--resume")).toBe("old");
    expect(resumed).not.toContain("--session-id");
    const forked = claudeArguments(baseSpec(), {}, { sessionID: "new-2", open: { kind: "fork", sessionID: "old", at: "uuid-9" } });
    expect(flag(forked, "--resume")).toBe("old");
    expect(forked).toContain("--fork-session");
    expect(flag(forked, "--session-id")).toBe("new-2");
    expect(flag(forked, "--resume-session-at")).toBe("uuid-9");
  });

  test("팩은 플러그인 폴더, 앱 도구는 http MCP, 앱의 값은 플래그 층, 떨어진 런은 사람의 설정을 싣지 않는다", () => {
    const argv = claudeArguments(baseSpec({
      packs: ["/packs/a", "/packs/b"], additionalDirectories: ["/extra"], isolated: true, noBuiltinTools: true, thinkingOff: true,
      mcpServers: [{ name: "turn", url: "http://127.0.0.1:1/mcp/k/turn", headers: [{ name: "Authorization", value: "Bearer t" }] }],
    }), { flagSettings: () => ({ enabledPlugins: { "soguem@skills-dir": false } }) });
    expect(argv.filter((_arg, index) => argv[index - 1] === "--plugin-dir")).toEqual(["/packs/a", "/packs/b"]);
    expect(flag(argv, "--add-dir")).toBe("/extra");
    expect(flag(argv, "--setting-sources")).toBe("");
    expect(flag(argv, "--tools")).toBe("");
    expect(argv).toContain("--thinking=disabled");
    expect(JSON.parse(flag(argv, "--settings")!)).toEqual({ enabledPlugins: { "soguem@skills-dir": false }, disableClaudeAiConnectors: true });
    expect(JSON.parse(flag(argv, "--mcp-config")!)).toEqual({
      mcpServers: { turn: { type: "http", url: "http://127.0.0.1:1/mcp/k/turn", headers: { Authorization: "Bearer t" } } },
    });
  });

  test("사람 턴의 그림은 image 블록, 파일은 링크 글 블록 하나씩이다", () => {
    expect(claudeContent({
      text: "봐 줘", images: [{ id: "i", mediaType: "image/png", data: new Uint8Array([1, 2]) }],
      files: [{ path: "/w/a b.txt", directory: false }, { path: "/w/src", directory: true }],
    })).toEqual([
      { type: "image", source: { type: "base64", media_type: "image/png", data: "AQI=" } },
      { type: "text", text: "봐 줘" },
      { type: "text", text: "[@a b.txt](file:///w/a%20b.txt)" },
      { type: "text", text: "[@src/](file:///w/src)" },
    ]);
  });
});

describe("기동", () => {
  test("initialize 에 프롬프트 끝과 관문 훅을 싣고, 답에서 모델·노력도·모드를 설정으로 짓는다", async () => {
    const { fake, connection, updates } = harness(baseSpec({ systemPromptAppend: "앱의 계약", gate: () => undefined }));
    const opened = await connection.open();
    const initialize = initializeOf(fake);
    expect(initialize).toMatchObject({ appendSystemPrompt: "앱의 계약", promptSuggestions: true, perTaskStopAffordance: true });
    expect(initialize.hooks).toEqual({
      PreToolUse: [{ matcher: "Bash|Monitor|Grep|Glob|mcp__.*", hookCallbackIds: ["soguem_gate"], timeout: 60 }],
      PreSkillShellCommand: [{ hookCallbackIds: ["soguem_gate_skill_shell"], timeout: 60 }],
    });
    expect(opened.abilities).toEqual({
      fork: true, steering: true, denyFeedback: true, sideQuestion: true, stopTask: true, mcpControl: true,
      taskOutput: true, fileRewind: true, reload: true, inspect: true, background: true, rename: true,
    });
    const options = opened.configOptions!;
    expect(options.map((option) => [option.id, option.category, option.currentValue])).toEqual([
      ["model", "model", "sonnet"], ["effort", "thought_level", "default"], ["mode", "mode", "default"],
    ]);
    expect(options[0]!.options.map((choice) => choice.value)).toEqual(["default", "sonnet", "haiku"]);
    expect(options[1]!.options.map((choice) => choice.value)).toEqual(["default", "low", "medium", "high"]);
    expect(opened.modes?.modes.map((mode) => mode.id)).toEqual(["default", "acceptEdits", "plan", "auto", "bypassPermissions"]);
    expect(updates.find((update) => update.kind === "commands")).toEqual({ kind: "commands", commands: [{ name: "compact", description: "Compact the conversation", hint: "[instructions]" }] });
    await until(() => updates.some((update) => update.kind === "usage"));
    expect(updates.find((update) => update.kind === "usage")).toEqual({ kind: "usage", used: 1200, size: 200_000 });
  });

  test("관문이 없는 세션은 훅을 걸지 않는다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    expect(initializeOf(fake).hooks).toBeUndefined();
  });

  test("로그인 전이면 AgentAuthRequired 를 던진다", async () => {
    const { fake, connection } = harness();
    fake.initialize = { account: { apiProvider: "firstParty", apiKeySource: "none", tokenSource: "none" } };
    await expect(connection.open()).rejects.toBeInstanceOf(AgentAuthRequired);
  });

  test("세션 없이 묻기는 initialize 만 보낸다", async () => {
    const { fake, connection } = harness(baseSpec({ bare: true }));
    const options = await connection.options();
    expect(options.configOptions.find((option) => option.id === "model")?.options).toHaveLength(3);
    expect(initializeOf(fake)).toEqual({ subtype: "initialize" });
    expect(fake.users).toEqual([]);
  });
});

describe("턴", () => {
  test("조각으로 온 글은 한 번만 내고 도구 호출은 카드로 열고 결과로 닫는다 — 턴의 끝은 result 다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    fake.script = (claude) => {
      streamTool(claude, "msg_1", "toolu_1", "Bash", { command: "echo hi" });
      toolResult(claude, "toolu_1", "hi", { tool_use_result: { stdout: "hi", stderr: "" } });
      streamText(claude, "msg_2", "했습니다");
      claude.result();
    };
    const result = await connection.prompt({ text: "해 줘", images: [], files: [] });
    expect(result).toEqual({ stopReason: "end_turn", usage: { inputTokens: 10, outputTokens: 5, cachedReadTokens: 100, totalTokens: 115 } });
    expect(fake.users[0]).toMatchObject({ type: "user", parent_tool_use_id: null, message: { role: "user", content: [{ type: "text", text: "해 줘" }] } });
    expect(updates.find((update) => update.kind === "userRecorded")).toEqual({ kind: "userRecorded", messageID: fake.users[0]!.uuid as string });
    const tools = updates.flatMap((update) => (update.kind === "toolCall" ? [update] : []));
    expect(tools.map((tool) => [tool.created, tool.update.status])).toEqual([[true, "pending"], [false, "in_progress"], [false, "completed"]]);
    expect(tools[1]!.update).toMatchObject({ toolCallId: "toolu_1", name: "Bash", kind: "execute", title: "echo hi", rawInput: { command: "echo hi" } });
    expect(tools[2]!.update.text).toBe("hi");
    expect(updates.filter((update) => update.kind === "agentText")).toEqual([{ kind: "agentText", text: "했습니다", messageID: "msg_2" }]);
    const usage = updates.filter((update) => update.kind === "usage").at(-1);
    expect(usage).toMatchObject({ kind: "usage", size: 200_000, cost: { amount: 0.25, currency: "USD" } });
  });

  test("그림을 돌려준 도구 결과는 그림을 갱신에 싣고 구조화 값에서 본문을 뗀다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    const image = { type: "image", source: { type: "base64", media_type: "image/png", data: "iVBORw0KGgo=" } };
    fake.script = (claude) => {
      streamTool(claude, "msg_1", "toolu_1", "Read", { file_path: "/tmp/repo/shot.png" });
      claude.emit({
        type: "user", parent_tool_use_id: null,
        message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_1", content: [image, { type: "text", text: "8x8" }] }] },
        tool_use_result: { type: "image", file: { base64: "iVBORw0KGgo=", type: "image/png", originalSize: 75 } },
      });
      streamTool(claude, "msg_2", "toolu_2", "Bash", { command: "echo hi" });
      toolResult(claude, "toolu_2", "hi", { tool_use_result: { stdout: "hi", stderr: "" } });
      claude.result();
    };
    await connection.prompt({ text: "이 그림 봐 줘", images: [], files: [] });
    const done = updates.flatMap((update) => (update.kind === "toolCall" && update.update.status === "completed" ? [update.update] : []));
    expect(done[0]).toMatchObject({ toolCallId: "toolu_1", text: "8x8", images: [{ mediaType: "image/png", data: "iVBORw0KGgo=" }] });
    expect(done[0]!.rawOutput).toEqual({ type: "image", file: { type: "image/png", originalSize: 75 } });
    expect(done[1]!.images).toBeUndefined();
    expect(done[1]!.rawOutput).toEqual({ stdout: "hi", stderr: "" });
  });

  test("하위 에이전트의 메시지는 띄운 호출 아래에 단다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    fake.script = (claude) => {
      streamText(claude, "msg_sub", "하위 답", "toolu_agent");
      claude.result();
    };
    await connection.prompt({ text: "찾아 줘", images: [], files: [] });
    expect(updates.find((update) => update.kind === "agentText")).toEqual({ kind: "agentText", text: "하위 답", messageID: "msg_sub", parentToolUseID: "toolu_agent" });
    expect(updates.filter((update) => update.kind === "usage" && update.used === 1000)).toEqual([]);
  });

  test("오류로 끝난 턴은 던지고, 요청 수 한도는 그 까닭으로 끝난다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.script = (claude) => claude.result({ subtype: "success", is_error: true, result: "API Error: overloaded" });
    await expect(connection.prompt({ text: "가", images: [], files: [] })).rejects.toThrow("API Error: overloaded");
    fake.script = (claude) => claude.result({ subtype: "error_max_turns", is_error: true });
    expect((await connection.prompt({ text: "나", images: [], files: [] })).stopReason).toBe("max_turn_requests");
  });

  test("끼워 넣기는 도는 턴에 priority:next 로 쓴다 — 도는 턴이 없으면 넣지 않는다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    expect(await connection.steer({ text: "혼자", images: [], files: [] })).toBe("idle");
    let finish: () => void = () => undefined;
    fake.script = async (claude, message) => {
      if (message.priority !== undefined) return;
      await new Promise<void>((resolve) => { finish = resolve; });
      claude.result();
    };
    const turn = connection.prompt({ text: "첫", images: [], files: [] });
    await until(() => fake.users.length === 1);
    expect(await connection.steer({ text: "끼움", images: [], files: [] })).toBe("injected");
    await until(() => fake.users.length === 2);
    expect(fake.users[1]).toMatchObject({ priority: "next", message: { content: [{ type: "text", text: "끼움" }] } });
    finish();
    expect((await turn).stopReason).toBe("end_turn");
  });

  test("줄 선 프롬프트가 앞 턴에 합쳐지면 한가해질 때 함께 끝난다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    let count = 0;
    fake.script = (claude) => {
      count += 1;
      if (count === 2) claude.result();
    };
    const first = connection.prompt({ text: "하나", images: [], files: [] });
    const second = connection.prompt({ text: "둘", images: [], files: [] });
    expect((await first).stopReason).toBe("end_turn");
    expect((await second).stopReason).toBe("end_turn");
  });

  test("멈추면 interrupt 를 보내고 그 턴은 cancelled 로 끝난다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.script = () => undefined;
    fake.replies.interrupt = () => {
      fake.result({ subtype: "error_during_execution", is_error: true, stop_reason: null });
      return {};
    };
    const turn = connection.prompt({ text: "길게", images: [], files: [] });
    await until(() => fake.users.length === 1);
    connection.cancel();
    expect((await turn).stopReason).toBe("cancelled");
    expect(fake.requests.some((request) => request.subtype === "interrupt")).toBe(true);
  });

  test("입력을 쓰는 도중에 멈춘 도구 호출은 턴이 끝날 때 닫는다 — CLI 는 그 호출의 결과를 보내지 않는다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    fake.script = () => undefined;
    fake.replies.interrupt = () => {
      fake.emit({ type: "user", parent_tool_use_id: null, message: { role: "user", content: [{ type: "text", text: "[Request interrupted by user]" }] } });
      fake.result({ subtype: "error_during_execution", is_error: true, stop_reason: null, terminal_reason: "aborted_streaming" });
      return {};
    };
    const turn = connection.prompt({ text: "긴 파일을 써 줘", images: [], files: [] });
    await until(() => fake.users.length === 1);
    const event = (body: JSONObject, parent: string | null = null): void => fake.emit({ type: "stream_event", event: body, parent_tool_use_id: parent });
    streamTool(fake, "m1", "toolu_done", "Read", { file_path: "/w/a.ts" });
    toolResult(fake, "toolu_done", "본문");
    event({ type: "message_start", message: { id: "m2" } });
    event({ type: "content_block_start", index: 0, content_block: { type: "tool_use", id: "toolu_writing", name: "Write", input: {} } });
    event({ type: "message_start", message: { id: "m3" } }, "toolu_agent");
    event({ type: "content_block_start", index: 0, content_block: { type: "tool_use", id: "toolu_child", name: "Grep", input: {} } }, "toolu_agent");
    await until(() => updates.some((update) => update.kind === "toolCall" && update.update.toolCallId === "toolu_child"));
    connection.cancel();
    expect((await turn).stopReason).toBe("cancelled");
    const states: Record<string, string | undefined> = {};
    for (const update of updates) if (update.kind === "toolCall") states[update.update.toolCallId] = update.update.status;
    expect(states).toEqual({ toolu_done: "completed", toolu_writing: "failed", toolu_child: "pending" });
  });

  test("할일 도구는 카드가 아니라 할일 목록으로 낸다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    fake.script = (claude) => {
      streamTool(claude, "msg_1", "toolu_todo", "TodoWrite", { todos: [{ content: "살피기", status: "completed" }, { content: "고치기", status: "in_progress", activeForm: "고치는 중" }] });
      toolResult(claude, "toolu_todo", "ok");
      streamTool(claude, "msg_2", "toolu_create", "TaskCreate", { subject: "테스트", activeForm: "테스트하는 중" });
      toolResult(claude, "toolu_create", "Task #7 created successfully: 테스트");
      streamTool(claude, "msg_3", "toolu_update", "TaskUpdate", { taskId: "7", status: "in_progress" });
      claude.result();
    };
    await connection.prompt({ text: "계획", images: [], files: [] });
    expect(kinds(updates)).not.toContain("toolCall");
    expect(updates.filter((update) => update.kind === "plan")).toEqual([
      { kind: "plan", entries: [{ content: "살피기", status: "completed" }, { content: "고치는 중", status: "in_progress" }] },
      { kind: "plan", entries: [{ content: "테스트", status: "pending" }] },
      { kind: "plan", entries: [{ content: "테스트하는 중", status: "in_progress" }] },
    ]);
  });

  test("사람이 보낸 턴만 origin 에 사람이라고 밝힌다 — 앱이 넣은 턴과 밝히지 않은 턴은 싣지 않는다(CLI 가 stdin 에서 받지 않는다)", async () => {
    const { fake, connection } = harness();
    await connection.open();
    await connection.prompt({ text: "사람이 친 글", images: [], files: [], origin: { kind: "human" } });
    await connection.prompt({ text: "이어 갑니다", images: [], files: [], origin: { kind: "auto-continuation" } });
    await connection.prompt({ text: "옆 세션의 말", images: [], files: [], origin: { kind: "peer", from: "s2", name: "옆 세션" } });
    await connection.prompt({ text: "출처를 밝히지 않은 글", images: [], files: [] });
    expect(fake.users.map((message) => message.origin)).toEqual([{ kind: "human" }, undefined, undefined, undefined]);
  });

  test("턴의 끝과 한가함 사이에 보낸 다음 프롬프트는 앞 턴의 늦은 한가함에 풀리지 않는다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.script = async (claude, message) => {
      const said = (message.message as JSONObject).content as JSONObject[];
      if (said[0]!.text === "첫") {
        claude.resultOnly();
        await until(() => claude.users.length === 2);
        claude.idle();
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 20));
      streamText(claude, "m2", "둘째의 답");
      claude.result({ stop_reason: "max_tokens" });
    };
    expect((await connection.prompt({ text: "첫", images: [], files: [] })).stopReason).toBe("end_turn");
    expect((await connection.prompt({ text: "둘째", images: [], files: [] })).stopReason).toBe("max_tokens");
  });

  test("CLI 가 스스로 연 턴의 시작과 끝을 알린다 — 그 사이 보낸 프롬프트는 제 턴의 끝으로 끝난다", async () => {
    const { fake, connection, turns, updates } = harness();
    await connection.open();
    fake.script = () => undefined;
    fake.emit({ type: "system", subtype: "task_notification", task_id: "bg1", status: "completed", summary: "끝" });
    fake.emit({ type: "system", subtype: "session_state_changed", state: "running" });
    streamText(fake, "m1", "빌드가 끝났습니다");
    await until(() => turns.length === 1);
    expect(turns).toEqual([{ kind: "began" }]);

    let settled: string | undefined;
    const prompt = connection.prompt({ text: "다음 일", images: [], files: [] }).then((result) => { settled = result.stopReason; });
    await until(() => fake.users.length === 1);
    fake.resultOnly({ origin: { kind: "task-notification", producer: "session-task" }, user_message_uuids: [] });
    await until(() => turns.length === 2);
    expect(turns[1]).toMatchObject({ kind: "ended", result: { stopReason: "end_turn" } });
    expect(settled).toBeUndefined();

    streamText(fake, "m2", "다음 일의 답");
    fake.result({ origin: { kind: "human" }, user_message_uuids: [fake.users[0]!.uuid as string], stop_reason: "max_tokens" });
    await prompt;
    expect(settled).toBe("max_tokens");
    expect(turns).toHaveLength(2);
    expect(updates.flatMap((update) => (update.kind === "agentText" ? [update.text] : []))).toEqual(["빌드가 끝났습니다", "다음 일의 답"]);
  });

  test("스스로 연 턴도 멈출 수 있다 — 열린 프롬프트가 없어도 interrupt 를 보낸다", async () => {
    const { fake, connection, turns } = harness();
    await connection.open();
    connection.cancel();
    expect(fake.requests.some((request) => request.subtype === "interrupt")).toBe(false);
    fake.replies.interrupt = () => {
      fake.result({ subtype: "error_during_execution", is_error: true, stop_reason: null, origin: { kind: "task-notification" }, user_message_uuids: [] });
      return {};
    };
    fake.emit({ type: "system", subtype: "session_state_changed", state: "running" });
    await until(() => turns.length === 1);
    connection.cancel();
    await until(() => turns.length === 2);
    expect(turns[1]).toEqual({ kind: "ended", result: { stopReason: "cancelled", usage: { inputTokens: 10, outputTokens: 5, cachedReadTokens: 100, totalTokens: 115 } } });
  });

  test("끝을 알리지 않고 한가해진 제 턴은 한가함에 닫는다 — 프롬프트의 턴은 스스로 연 턴으로 알리지 않는다", async () => {
    const { fake, connection, turns } = harness();
    await connection.open();
    fake.emit({ type: "system", subtype: "session_state_changed", state: "running" });
    fake.emit({ type: "system", subtype: "session_state_changed", state: "idle" });
    await until(() => turns.length === 2);
    expect(turns).toEqual([{ kind: "began" }, { kind: "ended", result: { stopReason: "end_turn" } }]);
    await connection.prompt({ text: "안녕", images: [], files: [] });
    expect(turns).toHaveLength(2);
  });

  test("명령의 출력이 사람 줄로 되울려도 보낸 턴의 기록 id 로 세지 않는다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    fake.script = (claude, message) => {
      claude.emit({ type: "user", isReplay: true, uuid: "stdout-line", parent_tool_use_id: null, message: { role: "user", content: "<local-command-stdout>Compacted </local-command-stdout>" } });
      claude.emit({ type: "user", isReplay: true, uuid: `${String(message.uuid)}-command`, parent_tool_use_id: null, message: { role: "user", content: "<command-name>/compact</command-name>\n<command-message>compact</command-message>\n<command-args></command-args>" } });
      claude.result();
    };
    await connection.prompt({ text: "/compact", images: [], files: [], origin: { kind: "human" } });
    const sent = fake.users[0]!.uuid as string;
    expect(updates.flatMap((update) => (update.kind === "userRecorded" ? [update.messageID] : []))).toEqual([sent, `${sent}-command`]);
  });

  test("답이 늦거나 호출이 조용히 막힌 까닭을 안내로 낸다 — API 재시도·묻지 않은 거절·로그인 실패", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    const notices = (): { title: string; description?: string }[] => updates.flatMap((update) => (
      update.kind === "notice" ? [{ title: update.title, ...(update.description !== undefined ? { description: update.description } : {}) }] : []
    ));
    fake.emit({ type: "system", subtype: "api_retry", attempt: 1, max_retries: 10, retry_delay_ms: 500, error_status: 529 });
    fake.emit({ type: "system", subtype: "api_retry", attempt: 2, max_retries: 10, retry_delay_ms: 1000, error_status: 529 });
    fake.emit({ type: "system", subtype: "api_retry", attempt: 3, max_retries: 10, retry_delay_ms: 2000, error_status: 529 });
    streamText(fake, "m1", "답");
    fake.emit({ type: "system", subtype: "api_retry", attempt: 1, max_retries: 1, retry_delay_ms: 0, error_status: null, no_response: { waited_ms: 60000, retry_wait_ms: 120000 } });
    fake.emit({ type: "system", subtype: "permission_denied", tool_name: "Bash", tool_use_id: "t1", decision_reason_type: "classifier", decision_reason: "원격 저장소를 지웁니다", message: "denied" });
    fake.emit({ type: "system", subtype: "permission_denied", tool_name: "Grep", tool_use_id: "t2", decision_reason_type: "hook", message: "검색을 먼저 하십시오" });
    fake.emit({ type: "auth_status", isAuthenticating: false, output: [], error: "OAuth token expired" });
    await until(() => notices().length >= 4);
    expect(notices()).toEqual([
      { title: "API 가 서버가 붐벼 다시 시도하는 중입니다", description: "2/10번째" },
      { title: "API 가 응답이 없어 다시 시도하는 중입니다", description: "1/1번째" },
      { title: "auto 모드의 판정이 Bash 호출을 거절했습니다", description: "원격 저장소를 지웁니다" },
      { title: "로그인을 확인하지 못했습니다", description: "OAuth token expired" },
    ]);
  });

  test("컨텍스트 창을 종류별로 나눈 것은 턴 사이에 물은 갱신에만 싣는다", async () => {
    const { fake, connection, updates } = harness();
    fake.replies.get_context_usage = {
      totalTokens: 1200, maxTokens: 200_000, isAutoCompactEnabled: true,
      categories: [{ name: "System prompt", tokens: 900, kind: "used" }, { name: "Messages", tokens: 300, kind: "used" }, { name: "Free space", tokens: 198_800, kind: "free" }],
    };
    await connection.open();
    await until(() => updates.some((update) => update.kind === "usage"));
    const first = updates.find((update) => update.kind === "usage");
    expect(first).toMatchObject({
      used: 1200, size: 200_000,
      breakdown: { totalTokens: 1200, maxTokens: 200_000, isAutoCompactEnabled: true, categories: [{ name: "System prompt", tokens: 900, kind: "used" }, { name: "Messages", tokens: 300, kind: "used" }, { name: "Free space", tokens: 198_800, kind: "free" }] },
    });
    updates.length = 0;
    fake.emit({ type: "rate_limit_event", rate_limit_info: { status: "allowed", rateLimitType: "five_hour" } });
    await until(() => updates.some((update) => update.kind === "usage"));
    const next = updates.find((update) => update.kind === "usage");
    expect(next?.kind === "usage" ? next.breakdown : "none").toBeUndefined();
  });

  test("압축·백그라운드 작업·한도·제안·MCP 서버·CLI 가 바꾼 모드를 옮긴다", async () => {
    const { fake, connection, updates, tasks, mcp } = harness();
    await connection.open();
    updates.length = 0;
    fake.emit({ type: "system", subtype: "init", permissionMode: "default", mcp_servers: [{ name: "knowledge", status: "connected", source: "user" }] });
    fake.emit({ type: "system", subtype: "status", status: "compacting" });
    fake.emit({ type: "system", subtype: "status", status: null, compact_result: "success" });
    fake.emit({ type: "system", subtype: "task_started", task_id: "bg1", description: "dev 서버", task_type: "local_bash", tool_use_id: "t1" });
    fake.emit({ type: "system", subtype: "task_started", task_id: "sub1", description: "찾기", task_type: "local_agent" });
    fake.emit({ type: "system", subtype: "task_notification", task_id: "bg1", status: "failed", output_file: "/tmp/bg1.output", summary: "exit 1" });
    fake.emit({ type: "rate_limit_event", rate_limit_info: { status: "allowed_warning", resetsAt: 1790000000, rateLimitType: "five_hour", unifiedWindows: { five_hour: { utilization: 0.91 } } } });
    fake.emit({ type: "prompt_suggestion", suggestion: "테스트도 돌려 줘" });
    fake.emit({ type: "system", subtype: "status", status: null, permissionMode: "acceptEdits" });
    await until(() => updates.some((update) => update.kind === "configOptions"));
    expect(mcp.at(-1)).toEqual([{ name: "knowledge", status: "connected", detail: "user" }]);
    expect(updates.filter((update) => update.kind === "compaction").map((update) => update.kind === "compaction" ? update.status : "")).toEqual(["in_progress", "completed"]);
    expect(tasks).toEqual([
      { id: "bg1", title: "dev 서버", state: "running", backgrounded: true, toolUseID: "t1" },
      { id: "bg1", state: "failed", outputFile: "/tmp/bg1.output", summary: "exit 1" },
    ]);
    expect(updates.find((update) => update.kind === "usage" && update.rateLimit !== undefined)).toMatchObject({
      rateLimit: { status: "allowed_warning", resetsAt: 1790000000, window: "five_hour", utilization: 0.91 },
    });
    expect(updates).toContainEqual({ kind: "suggestions", prompts: ["테스트도 돌려 줘"] });
    const config = updates.filter((update) => update.kind === "configOptions").at(-1);
    expect(config?.kind === "configOptions" ? config.options.find((option) => option.id === "mode")?.currentValue : undefined).toBe("acceptEdits");
  });
});

describe("권한·질문·관문", () => {
  const ask = (fake: FakeClaude, request: JSONObject) => fake.ask({ subtype: "can_use_tool", tool_use_id: "toolu_1", ...request });

  test("권한 요청은 카드가 되고 허용·다시 묻지 않기·사유를 단 거부를 CLI 의 답으로 옮긴다", async () => {
    const made = harness();
    const { fake, connection, permissions } = made;
    await connection.open();
    const suggestions = [{ type: "addRules", behavior: "allow", destination: "localSettings", rules: [{ toolName: "Bash", ruleContent: "npm test:*" }] }];
    const request = { tool_name: "Bash", input: { command: "npm test" }, permission_suggestions: suggestions, decision_reason: "외부 발신입니다", decision_reason_type: "hook" };
    expect(await ask(fake, request)).toEqual({ behavior: "allow", updatedInput: { command: "npm test" }, toolUseID: "toolu_1" });
    expect(permissions[0]).toMatchObject({ toolUseID: "toolu_1", toolName: "Bash", kind: "execute", title: "npm test", input: { command: "npm test" }, guardReason: "외부 발신입니다" });
    expect(permissions[0]!.options).toEqual([
      { optionId: "allow-once", name: "허용", kind: "allow_once" },
      { optionId: "allow-with-updates", name: "다시 묻지 않기 · Bash(npm test:*)", kind: "allow_always" },
      { optionId: "reject", name: "거부", kind: "reject_once" },
    ]);
    made.decide = () => ({ kind: "selected", optionId: "allow-with-updates" });
    expect(await ask(fake, request)).toMatchObject({ behavior: "allow", updatedPermissions: suggestions });
    made.decide = () => ({ kind: "selected", optionId: "reject", feedback: "dist 만 지워 주십시오" });
    const denied = await ask(fake, request);
    expect(denied.behavior).toBe("deny");
    expect(denied.message).toEndWith("the user said:\ndist 만 지워 주십시오");
    expect(denied.interrupt).toBeUndefined();
    made.decide = () => ({ kind: "cancelled" });
    expect(await ask(fake, request)).toMatchObject({ behavior: "deny", interrupt: true });
  });

  test("CLI 가 거둔 권한 요청은 그 신호를 앱에 넘긴다 — 거둔 요청에는 답하지 않는다", async () => {
    const made = harness();
    const { fake, connection, withdrawn } = made;
    await connection.open();
    let decide: (decision: PermissionDecision) => void = () => undefined;
    made.decide = () => new Promise<PermissionDecision>((resolve) => { decide = resolve; });
    void fake.ask({ subtype: "can_use_tool", tool_name: "Bash", tool_use_id: "toolu_9", input: { command: "ls" } });
    await until(() => withdrawn.length === 1);
    expect(withdrawn[0]?.aborted).toBe(false);
    fake.emit({ type: "control_cancel_request", request_id: "cli_1" });
    await until(() => withdrawn[0]?.aborted === true);
    decide({ kind: "cancelled" });
    await Bun.sleep(5);
    expect(fake.sent.filter((message) => message.type === "control_response")).toEqual([]);
  });

  test("계획 승인은 모드를 바꾸는 갈래다 — 고른 모드로 넘어간다", async () => {
    const made = harness();
    const { fake, connection, permissions } = made;
    await connection.open();
    made.decide = () => ({ kind: "selected", optionId: "exit-plan-auto" });
    const answer = await ask(fake, { tool_name: "ExitPlanMode", input: { plan: "1. 고친다" } });
    expect(permissions[0]).toMatchObject({ kind: "switch_mode", input: { plan: "1. 고친다" } });
    expect(permissions[0]!.options.map((option) => [option.optionId, option.kind])).toEqual([
      ["exit-plan-auto", "allow_always"], ["exit-plan-bypassPermissions", "allow_always"], ["exit-plan-default", "allow_once"], ["reject", "reject_once"],
    ]);
    expect(answer).toMatchObject({ behavior: "allow", updatedPermissions: [{ type: "setMode", mode: "auto", destination: "session" }] });
  });

  test("질문 도구는 양식으로 묻고 답을 updatedInput.answers 로 돌려준다", async () => {
    const made = harness();
    const { fake, connection, questions, permissions } = made;
    await connection.open();
    const input: JSONObject = { questions: [
      { question: "어느 색입니까?", header: "색", multiSelect: false, options: [{ label: "빨강", description: "따뜻함" }, { label: "파랑" }] },
      { question: "무엇을 넣습니까?", header: "재료", multiSelect: true, options: [{ label: "소금" }, { label: "설탕" }] },
    ] };
    made.answer = () => ({ action: "accept", content: { question_0: "파랑", question_0_custom: "진하게", question_1: ["소금"], question_1_custom: "후추" } });
    const answer = await ask(fake, { tool_name: "AskUserQuestion", input });
    expect(permissions).toEqual([]);
    expect(questions[0]).toMatchObject({ mode: "form", message: "아래 질문에 답해 주십시오." });
    const properties = (questions[0]!.requestedSchema as { properties: Record<string, JSONObject> }).properties;
    expect(Object.keys(properties)).toEqual(["question_0", "question_0_custom", "question_1", "question_1_custom"]);
    expect(properties.question_0).toEqual({ type: "string", title: "색", description: "어느 색입니까?", oneOf: [{ const: "빨강", title: "빨강", description: "따뜻함" }, { const: "파랑", title: "파랑" }] });
    expect(properties.question_1).toMatchObject({ type: "array", items: { anyOf: [{ const: "소금", title: "소금" }, { const: "설탕", title: "설탕" }] } });
    expect(answer).toEqual({
      behavior: "allow", toolUseID: "toolu_1",
      updatedInput: { ...input, answers: { "어느 색입니까?": "파랑", "무엇을 넣습니까?": "소금, 후추" }, annotations: { "어느 색입니까?": { notes: "진하게" } } },
    });
    made.answer = () => ({ action: "cancel" });
    expect(await ask(fake, { tool_name: "AskUserQuestion", input })).toMatchObject({ behavior: "deny", interrupt: true });
  });

  test("관문은 훅 콜백으로 묻는다 — 판정을 훅 출력으로, 끼어들지 않으면 빈 답으로", async () => {
    const calls: unknown[] = [];
    const { fake, connection } = harness(baseSpec({
      gate: (call) => {
        calls.push(call);
        if (call.toolName === "Bash" && String(call.input.command).startsWith("gh ")) return { kind: "ask", reason: "외부 발신입니다" };
        if (call.toolName === "Grep") throw new Error("판정 중 오류");
        return undefined;
      },
    }));
    await connection.open();
    const hook = (tool: string, input: JSONObject) => fake.ask({
      subtype: "hook_callback", callback_id: "soguem_gate",
      input: { hook_event_name: "PreToolUse", tool_name: tool, tool_input: input, cwd: "/tmp/repo", permission_mode: "default" },
    });
    expect(await hook("Bash", { command: "gh pr comment 1" })).toEqual({
      hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "ask", permissionDecisionReason: "외부 발신입니다" },
    });
    expect(await hook("Bash", { command: "ls" })).toEqual({});
    expect(await hook("Grep", { pattern: "x" })).toMatchObject({ hookSpecificOutput: { permissionDecision: "ask" } });
    expect(calls[0]).toEqual({ toolName: "Bash", input: { command: "gh pr comment 1" }, cwd: "/tmp/repo", mode: "default" });
  });

  test("스킬·명령의 글에 박힌 셸 명령도 같은 관문을 지난다 — 도구 호출이 아니라 제 훅(`PreSkillShellCommand`)으로 묻고 그 이름으로 답한다", async () => {
    const calls: unknown[] = [];
    const { fake, connection } = harness(baseSpec({
      gate: (call) => {
        calls.push(call);
        return String(call.input.command).startsWith("gh ") ? { kind: "ask", reason: "외부 발신입니다" } : undefined;
      },
    }));
    await connection.open();
    const initialize = fake.requests.find((request) => request.subtype === "initialize") as JSONObject;
    expect(Object.keys(initialize.hooks as JSONObject)).toEqual(["PreToolUse", "PreSkillShellCommand"]);
    const hook = (command: string) => fake.ask({
      subtype: "hook_callback", callback_id: "soguem_gate_skill_shell",
      input: {
        hook_event_name: "PreSkillShellCommand", tool_name: "Bash", tool_input: { command }, tool_use_id: "skill-1", command_name: "release:notes", invoked_by: "claude",
        cwd: "/tmp/repo", permission_mode: "default",
      },
    });
    expect(await hook("gh pr comment 1 --body hi")).toEqual({
      hookSpecificOutput: { hookEventName: "PreSkillShellCommand", permissionDecision: "ask", permissionDecisionReason: "외부 발신입니다" },
    });
    expect(await hook("git status")).toEqual({});
    expect(calls[0]).toEqual({ toolName: "Bash", input: { command: "gh pr comment 1 --body hi" }, cwd: "/tmp/repo", mode: "default" });
    expect(await fake.ask({ subtype: "hook_callback", callback_id: "someone_else", input: { tool_name: "Bash", tool_input: { command: "gh pr comment 1" } } })).toEqual({});
  });
});

describe("설정과 곁의 요청", () => {
  test("모델·노력도·fast·모드를 제어 요청으로 바꾼다 — 새 모델이 받지 않는 값은 내린다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.requests.length = 0;
    await connection.setConfig("effort", "high");
    let options = await connection.setConfig("model", "default");
    await connection.setConfig("fast", "on");
    await connection.setConfig("mode", "auto");
    expect(fake.requests).toEqual([
      { subtype: "apply_flag_settings", settings: { effortLevel: "high" } },
      { subtype: "set_model", model: "default" },
      { subtype: "apply_flag_settings", settings: { fastMode: false } },
      { subtype: "apply_flag_settings", settings: { fastMode: true } },
      { subtype: "set_permission_mode", mode: "auto" },
    ]);
    expect(options?.map((option) => option.id)).toEqual(["model", "effort", "fast", "ultracode", "mode"]);
    fake.requests.length = 0;
    options = await connection.setConfig("model", "haiku");
    expect(fake.requests).toEqual([{ subtype: "set_model", model: "haiku" }, { subtype: "set_permission_mode", mode: "acceptEdits" }]);
    expect(options?.map((option) => [option.id, option.currentValue])).toEqual([["model", "haiku"], ["mode", "acceptEdits"]]);
    await expect(connection.setConfig("effort", "max")).rejects.toThrow("그 설정이나 값이 없습니다");
  });

  test("출력 스타일은 고를 것을 알리는 판에서만 설정으로 서고, 세션의 설정으로 바꾼다", async () => {
    const { fake, connection } = harness();
    fake.initialize = { output_style: "Concise", available_output_styles: ["default", "Concise", "Mind-sized"] };
    const opened = await connection.open();
    const style = opened.configOptions?.find((option) => option.id === "output_style");
    expect(style).toEqual({
      id: "output_style", name: "Output style", category: "output_style", currentValue: "Concise",
      options: [{ value: "default", name: "Default" }, { value: "Concise", name: "Concise" }, { value: "Mind-sized", name: "Mind-sized" }],
    });
    fake.requests.length = 0;
    const options = await connection.setConfig("output_style", "Mind-sized");
    expect(fake.requests).toEqual([{ subtype: "apply_flag_settings", settings: { outputStyle: "Mind-sized" } }]);
    expect(options?.find((option) => option.id === "output_style")?.currentValue).toBe("Mind-sized");
    await expect(connection.setConfig("output_style", "없는 스타일")).rejects.toThrow("그 설정이나 값이 없습니다");
  });

  test("곁가지 질문·작업 멈추기·MCP·요금제 한도는 제어 요청이다", async () => {
    const { fake, connection, mcp } = harness();
    await connection.open();
    fake.replies.side_question = { response: "목요일입니다.", synthetic: false };
    fake.replies.get_usage = { subscription_type: "max", rate_limits_available: true, rate_limits: { five_hour: null, seven_day: { utilization: 5, resets_at: "2026-12-01T22:59:59Z" } } };
    expect(await connection.sideQuestion!("배포가 언제였지?")).toBe("목요일입니다.");
    await connection.stopTask!("bg1");
    await connection.mcp!.act("reconnect", "knowledge");
    await connection.mcp!.act("disable", "knowledge");
    expect(await connection.planUsage!()).toMatchObject({ subscription: "max", limits: [{ label: "주간 · 전체 모델", utilization: 5, resetsAt: expect.stringMatching(/12월 \d+일 \d{2}:\d{2}/) }] });
    expect(fake.requests).toEqual(expect.arrayContaining([
      { subtype: "side_question", question: "배포가 언제였지?" },
      { subtype: "stop_task", task_id: "bg1" },
      { subtype: "mcp_reconnect", serverName: "knowledge" },
      { subtype: "mcp_toggle", serverName: "knowledge", enabled: false },
    ]));
    expect(mcp.at(-1)).toEqual([{ name: "knowledge", status: "connected", detail: "user" }]);
  });

  test("MCP 로그인은 mcp_authenticate 다 — 주소를 돌려주고, 되돌아옴을 기다리는 로그인만 스스로 다시 붙는다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.replies.mcp_authenticate = { authUrl: "https://mcp.example.com/authorize?state=s", requiresUserAction: true, callbackExpected: true, redirectScheme: "localhost", callbackPort: 50894 };
    expect(await connection.mcp!.signIn!("plugin:cf:cf")).toEqual({ url: "https://mcp.example.com/authorize?state=s", reconnects: true });
    expect(fake.requests.at(-1)).toEqual({ subtype: "mcp_authenticate", serverName: "plugin:cf:cf" });
    fake.replies.mcp_authenticate = { authUrl: "https://claude.ai/settings/connectors", requiresUserAction: true, callbackExpected: false };
    expect(await connection.mcp!.signIn!("claude.ai Linear")).toEqual({ url: "https://claude.ai/settings/connectors", reconnects: false });
    fake.replies.mcp_authenticate = { requiresUserAction: false, callbackExpected: false };
    expect(await connection.mcp!.signIn!("plugin:cf:cf")).toEqual({ reconnects: true });
    fake.replies.mcp_authenticate = () => { throw new Error('Server type "stdio" does not support OAuth authentication'); };
    await expect(connection.mcp!.signIn!("knowledge")).rejects.toThrow("does not support OAuth");
  });

  test("인증이 필요한 서버를 다시 이으면 CLI 의 글 대신 풀 길을 말한다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.replies.mcp_reconnect = () => { throw new Error("Server status: needs-auth"); };
    await expect(connection.mcp!.act("reconnect", "plugin:cf:cf")).rejects.toThrow("인증이 필요한 서버입니다. 로그인한 뒤 다시 연결하세요.");
    fake.replies.mcp_reconnect = () => { throw new Error("Connection failed"); };
    await expect(connection.mcp!.act("reconnect", "plugin:cf:cf")).rejects.toThrow("Connection failed");
  });
});

describe("세션 중의 요청 — 작업 출력·파일 되감기·다시 읽기·세션이 아는 것", () => {
  test("파일 지점은 띄울 때 env 로 켠다 — 설정만 묻는 기동에는 켜지 않는다", () => {
    const definition = claudeAgent();
    expect(definition.command(baseSpec()).env.CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING).toBe("true");
    expect(definition.command(baseSpec({ bare: true })).env.CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING).toBeUndefined();
  });

  test("백그라운드 작업의 출력 끝을 묻는다 — 모르는 작업이면 답이 없다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.replies.get_task_output = (request) => {
      if (request.task_id !== "b1") throw new Error("get_task_output: no shell or Monitor task with that task_id in this session");
      return { output: "tick 1\ntick 2\n", total_bytes: 14, truncated: false };
    };
    expect(await connection.taskOutput!("b1")).toEqual({ text: "tick 1\ntick 2\n", truncated: false });
    expect(await connection.taskOutput!("nope")).toBeUndefined();
  });

  test("파일 되감기는 미리 보기를 먼저 묻는다 — 되돌린 답에는 파일이 실리지 않는다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.replies.rewind_files = (request): JSONValue => {
      if (request.user_message_id !== "u1") return { canRewind: false, error: "No file checkpoint found for this message." };
      if (request.dry_run === true) return { canRewind: true, filesChanged: ["/tmp/repo/a.txt"], insertions: 1, deletions: 2 };
      return { canRewind: true, skippedLinks: 0 };
    };
    const calls = (): JSONObject[] => fake.requests.filter((request) => request.subtype === "rewind_files");
    expect(await connection.rewindFiles!({ cursor: "u1" }, { dryRun: true })).toEqual({ canRewind: true, files: ["/tmp/repo/a.txt"], insertions: 1, deletions: 2 });
    expect(calls()).toHaveLength(1);
    expect(await connection.rewindFiles!({ cursor: "u1" }, { dryRun: false })).toEqual({ canRewind: true, files: ["/tmp/repo/a.txt"], insertions: 1, deletions: 2 });
    expect(calls().map((request) => request.dry_run === true)).toEqual([true, true, false]);
    expect(await connection.rewindFiles!({ cursor: "u9" }, { dryRun: false })).toEqual({ canRewind: false, files: [], error: "이 메시지에는 에이전트가 남긴 파일 지점이 없습니다." });
    expect(calls()).toHaveLength(4);
    expect((await connection.rewindFiles!({ message: "msg_1" }, { dryRun: true })).canRewind).toBe(false);
  });

  test("다시 읽기는 스킬과 플러그인을 다시 읽고 명령·MCP 서버를 갱신한다 — 턴이 도는 중에는 하지 않는다", async () => {
    const { fake, connection, updates, mcp } = harness();
    await connection.open();
    fake.replies.reload_skills = { skills: [{ name: "one" }, { name: "two" }] };
    fake.replies.reload_plugins = {
      commands: [{ name: "one", description: "첫째" }, { name: "plug:run", description: "돌린다" }, { name: "compact", description: "" }],
      agents: [], plugins: [{ name: "plug" }], mcpServers: [{ name: "plugin:plug:srv", status: "connected", scope: "dynamic" }], error_count: 1,
    };
    updates.length = 0;
    const outcome = await connection.reload!();
    expect(outcome.summary).toBe("플러그인 1개 · 스킬 2개 · 명령 3개를 다시 읽었습니다 · 오류 1건");
    expect(fake.requests.find((request) => request.subtype === "reload_plugins")).toMatchObject({ refuse_if_busy: true });
    expect(updates.flatMap((update) => (update.kind === "commands" ? [update.commands.map((command) => command.name)] : []))).toEqual([["one", "plug:run", "compact"]]);
    expect(mcp.at(-1)).toEqual([{ name: "plugin:plug:srv", status: "connected", detail: "dynamic" }]);
    fake.script = () => undefined;
    void connection.prompt({ text: "오래 도는 일", images: [], files: [] }).catch(() => undefined);
    await until(() => fake.users.length === 1);
    await expect(connection.reload!()).rejects.toThrow("턴이 도는 중에는 다시 읽지 못합니다");
  });

  test("세션이 아는 것을 줄로 옮긴다 — 앱의 패널이 이미 보이는 줄과 설정 파일의 것은 뺀다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.replies.get_status = { sections: [
      { title: "Session", rows: [{ label: "Version", value: "2.1.332" }, { label: "Session ID", value: "s1" }, { label: "Login method", value: "Claude Max account" }, { label: "Email", value: "dev@example.com" }] },
      { title: "Environment", rows: [{ label: "Model", value: "claude-sonnet-5-5" }, { label: "Setting sources", value: "User settings" }, { label: "Sandbox", value: "Off" }] },
    ] };
    fake.replies.get_binary_version = { version: "2.1.332", buildTime: "2026-11-24T19:09:44Z" };
    expect(await connection.inspect!("status")).toEqual([{ title: "에이전트가 알린 것", rows: [
      { title: "CLI 판", trailing: "2.1.332 · 2026-11-24" }, { title: "로그인", trailing: "Claude Max account" }, { title: "계정", trailing: "dev@example.com" },
      { title: "설정 출처", trailing: "User settings" }, { title: "Sandbox", trailing: "Off" },
    ] }]);
    fake.replies.list_permission_rules = { state: {
      rules: [
        { behavior: "allow", source: "userSettings", rule: "Bash(ls:*)" }, { behavior: "allow", source: "session", rule: "Bash(git push:*)" },
        { behavior: "deny", source: "cliArg", rule: "WebFetch" },
      ],
      workspaceDirectories: [{ path: "/tmp/repo", source: "session" }, { path: "/tmp/other", source: "session" }],
    } };
    expect(await connection.inspect!("permissions")).toEqual([
      { title: "설정 파일 밖의 규칙", rows: [{ title: "허용 · Bash(git push:*)", trailing: "이 세션" }, { title: "거부 · WebFetch", trailing: "실행 인자" }] },
      { title: "더한 작업 폴더", rows: [{ title: "작업 폴더 · /tmp/other", trailing: "이 세션" }] },
    ]);
    fake.replies.get_hooks_listing = {
      hooks: [
        { event: "PreToolUse", matcher: "Bash", source: "userSettings", sourceLabel: "User settings", displayText: "gate.sh" },
        { event: "PostToolUse", matcher: "Edit|Write", source: "pluginHook", sourceLabel: "Plugin hooks", pluginName: "soguem-knowledge@inline", displayText: "위키 쪽 검증" },
        { event: "SessionStart", matcher: "", source: "sessionHook", sourceLabel: "Session hooks", commandText: "echo hi", disabled: true },
      ],
      policy: { disabledByPolicy: false, managedOnly: true },
    };
    expect(await connection.inspect!("hooks")).toEqual([
      { title: "정책", rows: [{ title: "관리 설정의 훅만 돕니다" }] },
      { title: "플러그인과 세션의 훅", rows: [
        { title: "PostToolUse (Edit|Write)", detail: "위키 쪽 검증", trailing: "soguem-knowledge@inline" },
        { title: "SessionStart", detail: "echo hi", trailing: "Session hooks · 꺼짐" },
      ] },
    ]);
    fake.replies.get_hooks_listing = () => { throw new Error("unknown request"); };
    expect(await connection.inspect!("hooks")).toEqual([]);
  });

  test("하위 에이전트의 진행은 띄운 호출의 줄에 단다 — 호출을 모르는 작업의 진행은 넘긴다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    fake.script = (cli) => {
      streamTool(cli, "msg_1", "toolu_agent", "Agent", { description: "조사", prompt: "찾아라" });
      cli.emit({ type: "system", subtype: "task_progress", task_id: "a1", tool_use_id: "toolu_agent", description: "Running tests", usage: { total_tokens: 22212, tool_uses: 3, duration_ms: 1800 }, last_tool_name: "Bash" });
      cli.emit({ type: "system", subtype: "task_progress", task_id: "b1", tool_use_id: "toolu_unknown", description: "elsewhere", usage: { total_tokens: 1, tool_uses: 1, duration_ms: 1 } });
      cli.result();
    };
    await connection.prompt({ text: "조사해", images: [], files: [] });
    const progress = updates.flatMap((update) => (update.kind === "toolCall" && update.update.progress !== undefined ? [update.update] : []));
    expect(progress).toEqual([{ toolCallId: "toolu_agent", progress: { activity: "Running tests", toolUses: 3, tokens: 22212 } }]);
  });

  const statesOf = (updates: SessionUpdate[], toolID: string): [string, string | undefined][] => updates.flatMap((update): [string, string | undefined][] =>
    (update.kind === "toolCall" && update.update.toolCallId === toolID && update.update.status !== undefined ? [[update.update.status, update.update.text]] : []));
  const launch = (cli: FakeClaude, toolID: string, taskID: string): void => {
    streamTool(cli, `msg_${toolID}`, toolID, "Agent", { description: "조사", prompt: "찾아라", run_in_background: true });
    cli.emit({ type: "system", subtype: "task_started", task_id: taskID, tool_use_id: toolID, description: "조사", subagent_type: "general-purpose", is_backgrounded: true, task_type: "local_agent" });
    toolResult(cli, toolID, "Async agent launched successfully.", { tool_use_result: { isAsync: true, status: "async_launched", agentId: taskID } });
  };

  test("뒤에서 도는 하위 에이전트의 호출은 띄운 답이 아니라 작업의 끝에 닫는다 — 알림의 보고가 그 호출의 결과다", async () => {
    const { fake, connection, updates, tasks } = harness();
    await connection.open();
    fake.script = (cli) => {
      launch(cli, "toolu_bg", "a1");
      cli.result();
    };
    await connection.prompt({ text: "조사해", images: [], files: [] });
    expect(statesOf(updates, "toolu_bg")).toEqual([["pending", undefined], ["in_progress", undefined]]);
    fake.emit({ type: "system", subtype: "task_updated", task_id: "a1", patch: { status: "completed", end_time: 1795613682989 } });
    fake.emit({ type: "system", subtype: "task_notification", task_id: "a1", tool_use_id: "toolu_bg", status: "completed", output_file: "/tmp/a1.output", summary: "찾았습니다" });
    fake.emit({ type: "system", subtype: "background_tasks_changed", tasks: [] });
    await until(() => statesOf(updates, "toolu_bg").length === 4);
    expect(statesOf(updates, "toolu_bg").slice(2)).toEqual([["completed", undefined], ["completed", "찾았습니다"]]);
    expect(tasks.filter((task) => task.title !== undefined)).toEqual([]);
  });

  test("멈춘 하위 에이전트는 실패로 닫고, 끝의 알림 없이 도는 목록에서 빠진 것도 닫는다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    fake.script = (cli) => {
      launch(cli, "toolu_stop", "a1");
      launch(cli, "toolu_lost", "a2");
      cli.result();
    };
    await connection.prompt({ text: "조사해", images: [], files: [] });
    fake.emit({ type: "system", subtype: "task_notification", task_id: "a1", tool_use_id: "toolu_stop", status: "killed", output_file: "", summary: "" });
    fake.emit({ type: "system", subtype: "background_tasks_changed", tasks: [{ task_id: "a2", task_type: "local_agent" }] });
    fake.emit({ type: "system", subtype: "background_tasks_changed", tasks: [] });
    await until(() => statesOf(updates, "toolu_lost").length === 3);
    expect(statesOf(updates, "toolu_stop").at(-1)).toEqual(["failed", undefined]);
    expect(statesOf(updates, "toolu_lost").slice(2)).toEqual([["completed", undefined]]);
  });
});

describe("기록 — 재생과 갈래", () => {
  function transcript(sessionID: string, entries: JSONObject[]): { home: string; cwd: string } {
    const root = mkdtempSync(join(tmpdir(), "claude-transcript-"));
    roots.push(root);
    const home = join(root, "home");
    const cwd = join(root, "repo");
    mkdirSync(cwd, { recursive: true });
    const directory = join(home, ".claude", "projects", projectDirectoryName(realpathSync(cwd)));
    mkdirSync(directory, { recursive: true });
    let parent: string | null = null;
    const lines = entries.map((entry) => {
      const line: JSONObject = { parentUuid: parent, isSidechain: false, sessionId: sessionID, ...entry };
      if (typeof entry.uuid === "string") parent = entry.uuid;
      return JSON.stringify(line);
    });
    writeFileSync(join(directory, `${sessionID}.jsonl`), `${lines.join("\n")}\n`);
    return { home, cwd };
  }

  const ENTRIES: JSONObject[] = [
    { type: "user", uuid: "u1", message: { role: "user", content: [{ type: "text", text: "첫 요청" }, { type: "text", text: "[@a.ts](file:///w/a.ts)" }] } },
    { type: "attachment", uuid: "x1", attachment: { type: "hook_additional_context" } },
    { type: "assistant", uuid: "a1", message: { id: "msg_1", content: [{ type: "tool_use", id: "toolu_1", name: "Read", input: { file_path: "/w/a.ts" } }] } },
    { type: "user", uuid: "r1", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_1", content: "1\tconst a = 1;" }] } },
    { type: "assistant", uuid: "a2", message: { id: "msg_2", content: [{ type: "text", text: "읽었습니다" }] } },
    { type: "ai-title", aiTitle: "첫 요청 처리" },
    { type: "user", uuid: "u2", message: { role: "user", content: "둘째 요청" } },
    { type: "attachment", uuid: "x2", attachment: { type: "queued_command", commandMode: "prompt", source_uuid: "u3", prompt: [{ type: "text", text: "끼워 넣은 말" }] } },
    { type: "assistant", uuid: "a3", message: { id: "msg_3", content: [{ type: "text", text: "둘째 답" }] } },
  ];

  test("이어 연 세션은 기록 파일의 본 대화를 다시 낸다 — 사람 턴의 기록 id·파일 칩·끼워 넣은 턴까지", async () => {
    const { home, cwd } = transcript("past", ENTRIES);
    const { connection, updates } = harness(baseSpec({ cwd, env: { HOME: home } }), { kind: "resume", sessionID: "past", replay: true });
    const opened = await connection.open();
    expect(opened.sessionID).toBe("past");
    const replayed = updates.filter((update) => !["commands", "usage"].includes(update.kind));
    expect(replayed).toEqual([
      { kind: "userText", text: "첫 요청", messageID: "u1" },
      { kind: "userFile", path: "/w/a.ts", directory: false },
      { kind: "toolCall", created: true, update: { toolCallId: "toolu_1", name: "Read", kind: "read", title: "Read /w/a.ts", status: "in_progress", rawInput: { file_path: "/w/a.ts" }, locations: [{ path: "/w/a.ts", line: 1 }] } },
      { kind: "toolCall", created: false, update: { toolCallId: "toolu_1", status: "completed", text: "1\tconst a = 1;" } },
      { kind: "agentText", text: "읽었습니다", messageID: "msg_2" },
      { kind: "userText", text: "둘째 요청", messageID: "u2" },
      { kind: "userText", text: "끼워 넣은 말", messageID: "u3" },
      { kind: "agentText", text: "둘째 답", messageID: "msg_3" },
      { kind: "sessionInfo", title: "첫 요청 처리" },
    ]);
    expect(await connection.listSessions(cwd)).toMatchObject([{ sessionID: "past", title: "첫 요청 처리", cwd }]);
  });

  const replayOf = async (sessionID: string, entries: JSONObject[]): Promise<SessionUpdate[]> => {
    const { home, cwd } = transcript(sessionID, entries);
    const { connection, updates } = harness(baseSpec({ cwd, env: { HOME: home } }), { kind: "resume", sessionID, replay: true });
    await connection.open();
    return updates.filter((update) => !["commands", "usage", "sessionInfo"].includes(update.kind));
  };
  const call = (uuid: string, parentUuid: string, message: string, toolID: string): JSONObject =>
    ({ type: "assistant", uuid, parentUuid, message: { id: message, content: [{ type: "tool_use", id: toolID, name: "Read", input: { file_path: `/w/${toolID}.ts` } }] } });
  const result = (uuid: string, parentUuid: string, toolID: string): JSONObject =>
    ({ type: "user", uuid, parentUuid, message: { role: "user", content: [{ type: "tool_result", tool_use_id: toolID, content: `${toolID} 의 결과` }] } });
  const toolStates = (updates: SessionUpdate[]): Record<string, string | undefined> => {
    const states: Record<string, string | undefined> = {};
    for (const update of updates) if (update.kind === "toolCall") states[update.update.toolCallId] = update.update.status;
    return states;
  };

  test("나란히 부른 도구의 결과 줄은 사슬 밖에 있어도 되살려 낸다 — 결과 없이 도는 호출로 남기지 않는다", async () => {
    const updates = await replayOf("parallel", [
      { type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: "셋을 읽어 줘" } },
      call("a1", "u1", "msg_1", "toolu_1"),
      call("a2", "a1", "msg_1", "toolu_2"),
      call("a3", "a2", "msg_1", "toolu_3"),
      { type: "attachment", uuid: "h3", parentUuid: "a3", attachment: { type: "hook_success" } },
      result("r1", "a1", "toolu_1"),
      result("r2", "a2", "toolu_2"),
      result("r3", "a3", "toolu_3"),
      { type: "assistant", uuid: "a4", parentUuid: "r3", message: { id: "msg_2", content: [{ type: "text", text: "셋 다 읽었습니다" }] } },
    ]);
    expect(toolStates(updates)).toEqual({ toolu_1: "completed", toolu_2: "completed", toolu_3: "completed" });
    expect(updates.flatMap((update) => (update.kind === "toolCall" ? [`${update.update.toolCallId}:${update.update.status}`] : []))).toEqual([
      "toolu_1:in_progress", "toolu_2:in_progress", "toolu_3:in_progress", "toolu_1:completed", "toolu_2:completed", "toolu_3:completed",
    ]);
    expect(updates.at(-1)).toEqual({ kind: "agentText", text: "셋 다 읽었습니다", messageID: "msg_2" });
  });

  test("기록 속 뒤에서 돌던 하위 에이전트의 호출은 띄운 답으로 닫는다 — 재생에는 작업의 끝을 알릴 메시지가 없다", async () => {
    const updates = await replayOf("launched", [
      { type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: "조사해" } },
      { type: "assistant", uuid: "a1", parentUuid: "u1", message: { id: "msg_1", content: [{ type: "tool_use", id: "toolu_bg", name: "Agent", input: { description: "조사", prompt: "찾아라", run_in_background: true } }] } },
      { type: "user", uuid: "r1", parentUuid: "a1", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_bg", content: "Async agent launched successfully." }] }, toolUseResult: { isAsync: true, status: "async_launched", agentId: "t1" } },
      { type: "assistant", uuid: "a2", parentUuid: "r1", message: { id: "msg_2", content: [{ type: "text", text: "띄웠습니다" }] } },
    ]);
    expect(toolStates(updates)).toEqual({ toolu_bg: "completed" });
  });

  test("사슬이 앞쪽 호출의 결과로 이어지면 사슬 밖의 형제 호출 줄과 그 결과도 되살린다", async () => {
    const updates = await replayOf("siblings", [
      { type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: "셋을 읽어 줘" } },
      call("a1", "u1", "msg_1", "toolu_1"),
      call("a2", "a1", "msg_1", "toolu_2"),
      call("a3", "a2", "msg_1", "toolu_3"),
      result("r2", "a2", "toolu_2"),
      result("r3", "a3", "toolu_3"),
      result("r1", "a1", "toolu_1"),
      { type: "assistant", uuid: "a4", parentUuid: "r1", message: { id: "msg_2", content: [{ type: "text", text: "끝" }] } },
    ]);
    expect(toolStates(updates)).toEqual({ toolu_1: "completed", toolu_2: "completed", toolu_3: "completed" });
    expect(updates.flatMap((update) => (update.kind === "toolCall" && update.created ? [update.update.name] : []))).toEqual(["Read", "Read", "Read"]);
  });

  test("되감아 버린 가지의 줄은 되살리지 않는다 — 사슬 위 메시지의 호출만이다", async () => {
    const updates = await replayOf("rewound", [
      { type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: "첫 요청" } },
      call("x1", "u1", "msg_old", "toolu_old"),
      result("xr", "x1", "toolu_old"),
      call("a1", "u1", "msg_1", "toolu_1"),
      result("r1", "a1", "toolu_1"),
    ]);
    expect(toolStates(updates)).toEqual({ toolu_1: "completed" });
  });

  test("사람이 치지 않은 사람 줄은 사람 말로 내지 않는다 — 작업 알림·명령의 출력·심은 줄. 슬래시 명령은 친 꼴로, 멈춤은 멈췄다는 줄로 낸다", async () => {
    const updates = await replayOf("machine", [
      { type: "user", uuid: "u1", message: { role: "user", content: "빌드를 뒤에서 돌려 줘" }, origin: { kind: "human" } },
      { type: "assistant", uuid: "a1", message: { id: "msg_1", content: [{ type: "text", text: "돌렸습니다" }] } },
      { type: "user", uuid: "n1", origin: { kind: "task-notification", producer: "session-task" }, message: { role: "user", content: "<task-notification>\n<task-id>bg1</task-id>\n<status>completed</status>\n</task-notification>" } },
      { type: "attachment", uuid: "n2", attachment: { type: "queued_command", commandMode: "task-notification", prompt: "<task-notification>\n<task-id>bg2</task-id>\n</task-notification>", origin: { kind: "task-notification" } } },
      { type: "attachment", uuid: "n3", attachment: { type: "queued_command", commandMode: "prompt", source_uuid: "p1", prompt: "<agent-message from=\"a9\">다른 세션의 말</agent-message>", origin: { kind: "peer" } } },
      { type: "assistant", uuid: "a2", message: { id: "msg_2", content: [{ type: "text", text: "빌드가 끝났습니다" }] } },
      { type: "user", uuid: "c0", isMeta: true, message: { role: "user", content: "<local-command-caveat>Caveat: …</local-command-caveat>" } },
      { type: "user", uuid: "c1", message: { role: "user", content: "<command-name>/usage</command-name>\n            <command-message>usage</command-message>\n            <command-args></command-args>" } },
      { type: "system", uuid: "c2", subtype: "local_command", content: "<local-command-stdout>이번 주 12% 사용</local-command-stdout>", level: "info" },
      { type: "user", uuid: "c3", message: { role: "user", content: "<command-message>review</command-message>\n<command-name>/review</command-name>\n<command-args>PR 12</command-args>" }, origin: { kind: "human" } },
      { type: "assistant", uuid: "a3", message: { id: "msg_3", model: "<synthetic>", content: [{ type: "text", text: "No response requested." }] } },
      { type: "assistant", uuid: "a4", message: { id: "msg_4", content: [{ type: "tool_use", id: "toolu_1", name: "Bash", input: { command: "sleep 60" } }] } },
      { type: "user", uuid: "r1", message: { role: "user", content: [{ type: "tool_result", tool_use_id: "toolu_1", content: "The user doesn't want to proceed", is_error: true }] } },
      { type: "user", uuid: "i1", message: { role: "user", content: [{ type: "text", text: "[Request interrupted by user for tool use]" }] } },
      { type: "user", uuid: "s1", message: { role: "user", content: "<bash-stdout>터미널 셸의 출력</bash-stdout><bash-stderr></bash-stderr>" } },
    ]);
    expect(updates.filter((update) => update.kind !== "toolCall")).toEqual([
      { kind: "userText", text: "빌드를 뒤에서 돌려 줘", messageID: "u1" },
      { kind: "agentText", text: "돌렸습니다", messageID: "msg_1" },
      { kind: "agentText", text: "빌드가 끝났습니다", messageID: "msg_2" },
      { kind: "userText", text: "/usage", messageID: "c1" },
      { kind: "agentText", text: "이번 주 12% 사용\n" },
      { kind: "userText", text: "/review PR 12", messageID: "c3" },
      { kind: "interrupted" },
    ]);
    expect(toolStates(updates)).toEqual({ toolu_1: "failed" });
  });

  test("압축한 기록은 압축을 시킨 명령이 먼저 서고 구분선이 그 뒤다 — 자동 압축은 다음 줄 앞에 구분선만 선다", async () => {
    const updates = await replayOf("compacted", [
      { type: "user", uuid: "u1", message: { role: "user", content: "길게 얘기하자" } },
      { type: "assistant", uuid: "a1", message: { id: "msg_1", content: [{ type: "text", text: "네" }] } },
      { type: "system", uuid: "b1", parentUuid: null, logicalParentUuid: "a1", subtype: "compact_boundary", content: "Conversation compacted" },
      { type: "user", uuid: "s1", isCompactSummary: true, isVisibleInTranscriptOnly: true, message: { role: "user", content: "This session is being continued from a previous conversation…" } },
      { type: "user", uuid: "c0", isMeta: true, message: { role: "user", content: "<local-command-caveat>Caveat: …</local-command-caveat>" } },
      { type: "user", uuid: "c1", message: { role: "user", content: "<command-name>/compact</command-name>\n            <command-message>compact</command-message>\n            <command-args>짧게</command-args>" } },
      { type: "user", uuid: "c2", message: { role: "user", content: "<local-command-stdout>Compacted </local-command-stdout>" } },
      { type: "user", uuid: "u2", message: { role: "user", content: "이어서" } },
      { type: "assistant", uuid: "a2", message: { id: "msg_2", content: [{ type: "text", text: "이어 갑니다" }] } },
      { type: "system", uuid: "b2", parentUuid: null, logicalParentUuid: "a2", subtype: "compact_boundary", content: "Conversation compacted" },
      { type: "user", uuid: "s2", isCompactSummary: true, message: { role: "user", content: "This session is being continued from a previous conversation…" } },
      { type: "assistant", uuid: "a3", message: { id: "msg_3", content: [{ type: "text", text: "계속합니다" }] } },
      { type: "system", uuid: "b3", parentUuid: null, logicalParentUuid: "a3", subtype: "compact_boundary", content: "Conversation compacted" },
    ]);
    expect(updates).toEqual([
      { kind: "userText", text: "길게 얘기하자", messageID: "u1" },
      { kind: "agentText", text: "네", messageID: "msg_1" },
      { kind: "userText", text: "/compact 짧게", messageID: "c1" },
      { kind: "compaction", id: "compaction-1", status: "completed" },
      { kind: "userText", text: "이어서", messageID: "u2" },
      { kind: "agentText", text: "이어 갑니다", messageID: "msg_2" },
      { kind: "compaction", id: "compaction-2", status: "completed" },
      { kind: "agentText", text: "계속합니다", messageID: "msg_3" },
      { kind: "compaction", id: "compaction-3", status: "completed" },
    ]);
  });

  test("가를 지점의 사람 턴은 재생이 사람 줄로 그리는 줄과 같다 — 작업 알림·멈춤 표시는 사람 턴이 아니고, 지점은 사슬 위의 답이다", async () => {
    const { home, cwd } = transcript("points", [
      { type: "user", uuid: "u1", parentUuid: null, message: { role: "user", content: "첫 요청" } },
      call("a1", "u1", "msg_1", "toolu_1"),
      call("a2", "a1", "msg_1", "toolu_2"),
      result("r1", "a1", "toolu_1"),
      result("r2", "a2", "toolu_2"),
      { type: "user", uuid: "i1", parentUuid: "r2", message: { role: "user", content: "[Request interrupted by user for tool use]" } },
      { type: "user", uuid: "n1", parentUuid: "i1", origin: { kind: "task-notification" }, message: { role: "user", content: "<task-notification>끝</task-notification>" } },
      { type: "user", uuid: "u2", parentUuid: "n1", message: { role: "user", content: "<command-name>/usage</command-name>\n<command-message>usage</command-message>\n<command-args></command-args>" } },
    ]);
    const { connection } = harness(baseSpec({ cwd, env: { HOME: home } }), { kind: "resume", sessionID: "points", replay: false });
    await connection.open();
    expect(await connection.fork({ turn: 1 })).toEqual({ kind: "fork", sessionID: "points", at: "a2" });
    expect(await connection.fork({ cursor: "u2" })).toEqual({ kind: "fork", sessionID: "points", at: "a2" });
    await expect(connection.fork({ turn: 2 })).rejects.toThrow("가를 지점을 찾지 못했습니다");
    await expect(connection.fork({ cursor: "n1" })).rejects.toThrow("가를 지점을 찾지 못했습니다");
  });

  test("갈래는 지점 앞의 마지막 답까지 담아 여는 길이다 — 기록 id·끼워 넣은 턴의 id·사람 턴의 차례로 가리킨다", async () => {
    const { home, cwd } = transcript("past", ENTRIES);
    const { connection } = harness(baseSpec({ cwd, env: { HOME: home } }), { kind: "resume", sessionID: "past", replay: false });
    await connection.open();
    expect(await connection.fork()).toEqual({ kind: "fork", sessionID: "past" });
    expect(await connection.fork({ cursor: "u2" })).toEqual({ kind: "fork", sessionID: "past", at: "a2" });
    expect(await connection.fork({ cursor: "u3" })).toEqual({ kind: "fork", sessionID: "past", at: "a2" });
    expect(await connection.fork({ turn: 1 })).toEqual({ kind: "fork", sessionID: "past", at: "a2" });
    expect(await connection.fork({ message: "msg_2" })).toEqual({ kind: "fork", sessionID: "past", at: "a2" });
    await expect(connection.fork({ cursor: "u1" })).rejects.toThrow("가를 지점을 찾지 못했습니다");
  });

  test("갈래로 연 세션은 원본의 기록을 지점까지만 낸다", async () => {
    const { home, cwd } = transcript("past", ENTRIES);
    const { connection, updates } = harness(baseSpec({ cwd, env: { HOME: home } }), { kind: "fork", sessionID: "past", at: "a2" });
    const opened = await connection.open();
    expect(opened.sessionID).not.toBe("past");
    expect(updates.flatMap((update) => (update.kind === "userText" ? [update.text] : []))).toEqual(["첫 요청"]);
    expect(updates.flatMap((update) => (update.kind === "agentText" ? [update.text] : []))).toEqual(["읽었습니다"]);
  });
});

describe("parsePartialJSON", () => {
  test("덜 온 입력을 닫아 읽는다 — 열린 글·오브젝트·값 없는 열쇠", () => {
    expect(parsePartialJSON('{"html": "<div>안녕')).toEqual({ html: "<div>안녕" });
    expect(parsePartialJSON('{"a": {"b": [1, 2')).toEqual({ a: { b: [1, 2] } });
    expect(parsePartialJSON('{"a": 1, "b":')).toEqual({ a: 1 });
    expect(parsePartialJSON('{"a": 1, "b')).toEqual({ a: 1 });
    expect(parsePartialJSON("")).toBeUndefined();
  });
});

describe("명세의 칸과 새 요청", () => {
  const flag = (argv: string[], name: string): string | undefined => {
    const at = argv.indexOf(name);
    return at === -1 ? undefined : argv[at + 1];
  };

  test("도구의 정책·주 에이전트·하위 에이전트 정의는 실행 인자다 — 떨어진 런은 사람의 MCP 서버도 싣지 않는다", () => {
    const argv = claudeArguments(baseSpec({
      allowedTools: ["Read", "mcp__turn__update_plan"], deniedTools: ["WebFetch"], persona: "reviewer", isolated: true, skipPermissions: true,
      subagents: { finder: { description: "코드를 찾는다", prompt: "찾아라", tools: ["Grep", "Read"] } },
    }), {});
    expect(flag(argv, "--allowedTools")).toBe("Read,mcp__turn__update_plan");
    expect(flag(argv, "--disallowedTools")).toBe("WebFetch");
    expect(flag(argv, "--agent")).toBe("reviewer");
    expect(JSON.parse(flag(argv, "--agents")!)).toEqual({ finder: { description: "코드를 찾는다", prompt: "찾아라", tools: ["Grep", "Read"] } });
    expect(argv).toContain("--strict-mcp-config");
    expect(flag(argv, "--permission-mode")).toBe("bypassPermissions");
    expect(argv).toContain("--forward-subagent-text");
    const plain = claudeArguments(baseSpec(), {});
    for (const absent of ["--allowedTools", "--disallowedTools", "--agent", "--agents", "--strict-mcp-config", "--permission-mode"]) expect(plain).not.toContain(absent);
    expect(claudeArguments(baseSpec({ bare: true, persona: "reviewer" }), {})).not.toContain("--agent");
  });

  test("도는 명령을 뒤로 보내고, 제목을 걸고, 다시 읽을 때 출력 스타일도 읽는다", async () => {
    const { fake, connection } = harness();
    fake.replies.reload_plugins = { commands: [], plugins: [], mcpServers: [], error_count: 0 };
    const opened = await connection.open();
    expect(opened.abilities).toMatchObject({ background: true, rename: true });
    await connection.sendToBackground!("toolu_1");
    await connection.sendToBackground!();
    await connection.rename!("결제 리팩터링");
    await connection.reload!();
    const sent = (subtype: string) => fake.requests.filter((request) => request.subtype === subtype);
    expect(sent("background_tasks")).toEqual([{ subtype: "background_tasks", tool_use_id: "toolu_1" }, { subtype: "background_tasks" }]);
    expect(sent("rename_session")).toEqual([{ subtype: "rename_session", title: "결제 리팩터링", source: "host", session_id: opened.sessionID }]);
    expect(sent("reload_output_styles").length).toBe(1);
    const unknown = await connection.stopTask!("tool:call-1").then(() => undefined, (error: unknown) => error);
    expect(agentErrorCode(unknown)).toBe("not-found");
    expect(sent("stop_task")).toEqual([]);
  });

  test("CLI 의 판을 읽어 연 세션에 싣는다 — 못 읽어도 세션은 뜬다", async () => {
    const { fake, connection } = harness();
    fake.replies.get_binary_version = { version: "2.1.332", buildTime: "2026-11-20" };
    expect((await connection.open()).agentVersion).toBe("2.1.332");
    const silent = harness();
    silent.fake.replies.get_binary_version = () => {
      throw new Error("모르는 요청");
    };
    expect((await silent.connection.open()).agentVersion).toBeUndefined();
  });

  test("금액 한도에 닿아 끝난 턴은 오류가 아니라 그 까닭의 끝이다", async () => {
    const { fake, connection } = harness();
    await connection.open();
    fake.script = (claude) => claude.result({ subtype: "error_max_budget_usd", is_error: true });
    expect((await connection.prompt({ text: "해 줘", images: [], files: [] })).stopReason).toBe("max_budget");
  });
});

describe("안내로 옮기는 메시지", () => {
  const notices = (updates: SessionUpdate[]) => updates.flatMap((update) => (update.kind === "notice" ? [[update.severity, update.title, update.description]] : []));

  test("메모리 불러오기·모델의 거절·알림·플러그인 설치 실패·기록 유실을 안내로 보인다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    fake.emit({ type: "system", subtype: "memory_recall", mode: "select", memories: [{ path: "/Users/me/.claude/memory/soguem-repos.md", scope: "personal" }, { path: "<synthesis:/x>", scope: "personal", content: "…" }] });
    fake.emit({ type: "system", subtype: "model_refusal_no_fallback", original_model: "claude-fable-5-2", content: "이 요청은 처리할 수 없습니다." });
    fake.emit({ type: "system", subtype: "notification", key: "tip", text: "팁입니다", priority: "low" });
    fake.emit({ type: "system", subtype: "notification", key: "mcp", text: "MCP 서버 1개가 인증을 기다립니다", priority: "medium" });
    fake.emit({ type: "system", subtype: "notification", key: "limit", text: "한도에 가까워졌습니다", priority: "immediate" });
    fake.emit({ type: "system", subtype: "plugin_install", status: "installed", name: "ok-plugin" });
    fake.emit({ type: "system", subtype: "plugin_install", status: "failed", name: "bad-plugin", error: "404" });
    fake.emit({ type: "system", subtype: "session_writes_lost", error_code: "ENOSPC", lost: ["transcript"] });
    await Bun.sleep(1);
    expect(notices(updates)).toEqual([
      ["info", "메모리 2건을 불러왔습니다.", "soguem-repos.md"],
      ["warning", "claude-fable-5-2 이 이 요청을 거절했습니다.", "이 요청은 처리할 수 없습니다."],
      ["info", "MCP 서버 1개가 인증을 기다립니다", undefined],
      ["warning", "한도에 가까워졌습니다", undefined],
      ["warning", "플러그인을 설치하지 못했습니다 · bad-plugin", "404"],
      ["error", "디스크가 가득 차 대화 기록을 저장하지 못했습니다.", "이 대화를 이어 열면 일부가 빠질 수 있습니다. 디스크를 비운 뒤 다시 하십시오."],
    ]);
  });

  test("맥락을 비우고 새 대화로 넘어가면 세션 id 가 바뀐다 — 그 뒤의 사람 턴과 제목은 새 id 로 간다", async () => {
    const { fake, connection, updates } = harness();
    const opened = await connection.open();
    fake.emit({ type: "conversation_reset", new_conversation_id: "next-session", trigger: "plan_mode_exit" });
    await Bun.sleep(1);
    expect(updates).toContainEqual({ kind: "conversationReset", sessionID: "next-session" });
    fake.script = (claude) => claude.result();
    await connection.prompt({ text: "이어서", images: [], files: [] });
    expect(fake.users.at(-1)?.session_id).toBe("next-session");
    await connection.rename!("새 대화");
    expect(fake.requests.findLast((request) => request.subtype === "rename_session")).toMatchObject({ session_id: "next-session" });
    expect(opened.sessionID).not.toBe("next-session");
  });

  test("하위 에이전트를 띄우는 호출에는 중립 표식을 달고, 그 에이전트의 글은 띄운 호출 아래로 온다", async () => {
    const { fake, connection, updates } = harness();
    await connection.open();
    updates.length = 0;
    fake.emit({ type: "assistant", parent_tool_use_id: null, message: { id: "msg_1", content: [{ type: "tool_use", id: "toolu_a", name: "Agent", input: { description: "코드 찾기", subagent_type: "Explore", prompt: "찾아라", model: "haiku" } }] } });
    fake.emit({ type: "assistant", parent_tool_use_id: "toolu_a", message: { id: "msg_s", content: [{ type: "thinking", thinking: "어디 있을까" }, { type: "text", text: "찾았습니다" }] } });
    await Bun.sleep(1);
    const launch = updates.find((update) => update.kind === "toolCall");
    expect(launch?.kind === "toolCall" && launch.update.subagent).toEqual({ type: "Explore", task: "코드 찾기", prompt: "찾아라", model: "haiku" });
    expect(updates.filter((update) => update.kind === "thought" || update.kind === "agentText")).toEqual([
      { kind: "thought", text: "어디 있을까", parentToolUseID: "toolu_a" },
      { kind: "agentText", text: "찾았습니다", messageID: "msg_s", parentToolUseID: "toolu_a" },
    ]);
  });
});
