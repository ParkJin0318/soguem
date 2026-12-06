import { describe, expect, test } from "bun:test";
import { claudeAgent } from "../claude/agent.ts";
import { decodeTask } from "../claude/messages.ts";
import { LiveSessionController, promptInput } from "../session/live-session-controller.ts";
import { SessionClaims } from "../session/session-claims.ts";
import type { ConversationModel } from "../../shared/session/conversation-model.ts";
import { FakeAgent, until } from "./fake-agent.ts";

function controller(agent: FakeAgent, extra: Partial<ConstructorParameters<typeof LiveSessionController>[0]["start"]> = {}): LiveSessionController {
  if (extra.open !== undefined) agent.opening = extra.open;
  return new LiveSessionController({
    id: "c1",
    claims: new SessionClaims(() => false),
    start: {
      agent: claudeAgent(),
      spec: { agent: "claude", cwd: "/tmp/repo", env: {}, executable: "/bin/claude", packs: [], mcpServers: [], additionalDirectories: [] },
      connection: agent,
      ...extra,
    },
  });
}

async function booted(live: LiveSessionController): Promise<void> {
  await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
  await Bun.sleep(1);
}

function texts(model: ConversationModel, kind: "user" | "assistant" | "thinking"): string[] {
  return model.items.flatMap((item) => (item.content.kind === kind ? [item.content.text] : []));
}

describe("LiveSessionController", () => {
  test("뜨기 전에 보낸 첫 프롬프트는 뜬 뒤 나가고 흘러온 글이 답이 된다", async () => {
    const agent = new FakeAgent();
    agent.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "생각" } });
      fake.say(sessionID, "안녕");
      fake.say(sessionID, "하세요");
    };
    const live = controller(agent);
    live.start("처음");
    await until(() => !live.snapshot.status.isTurnActive && live.snapshot.items.some((item) => item.content.kind === "notice"));
    const model = live.snapshot;
    expect(texts(model, "user")).toEqual(["처음"]);
    expect(texts(model, "thinking")).toEqual(["생각"]);
    expect(texts(model, "assistant")).toEqual(["안녕하세요"]);
    expect(model.status.sessionID).toBe("fake-session-1");
    expect(model.status.model).toBe("sonnet");
    expect(agent.prompts.map((prompt) => prompt.text)).toEqual(["처음"]);
  });

  test("생각을 내지 않기로 한 세션은 에이전트가 보낸 생각을 대화에 싣지 않는다 — 살아 있는 흐름도 읽은 기록도 같다", async () => {
    const omitted = { agent: "claude" as const, cwd: "/tmp/repo", env: {}, executable: "/bin/claude", packs: [], mcpServers: [], additionalDirectories: [], thinkingDisplay: "omitted" as const };
    const agent = new FakeAgent();
    agent.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "생각" } });
      fake.say(sessionID, "답");
    };
    const live = controller(agent, { spec: omitted });
    live.start("처음");
    await until(() => !live.snapshot.status.isTurnActive && live.snapshot.items.some((item) => item.content.kind === "notice"));
    expect(texts(live.snapshot, "thinking")).toEqual([]);
    expect(texts(live.snapshot, "assistant")).toEqual(["답"]);
    const recorded = [{ kind: "userText" as const, text: "지난 질문" }, { kind: "thought" as const, text: "지난 생각" }, { kind: "agentText" as const, text: "지난 답" }];
    const past = controller(new FakeAgent(), { spec: omitted });
    past.replayRecorded(recorded);
    expect(texts(past.snapshot, "thinking")).toEqual([]);
    expect(texts(past.snapshot, "assistant")).toEqual(["지난 답"]);
    const shown = controller(new FakeAgent());
    shown.replayRecorded(recorded);
    expect(texts(shown.snapshot, "thinking")).toEqual(["지난 생각"]);
  });

  test("기동 때 모드·모델·노력도를 다시 싣는다 — 에이전트가 내지 않는 값은 건너뛴다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent, { preferences: { mode: "plan", model: "haiku", effort: "nope" } });
    live.start();
    await until(() => agent.configChanges.length >= 2);
    expect(agent.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "mode", value: "plan" }]);
    await until(() => live.snapshot.status.permissionMode === "plan");
    expect(live.snapshot.status.model).toBe("haiku");
  });

  test("권한 요청은 대기 카드가 되고 고른 선택지로 답한다", async () => {
    const agent = new FakeAgent();
    let outcome: unknown;
    agent.script = async (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "t1", name: "Bash", title: "echo hi", kind: "execute", status: "pending", rawInput: { command: "echo hi" } });
      outcome = await fake.request("session/request_permission", {
        sessionId: sessionID,
        toolCall: { toolCallId: "t1", name: "Bash", title: "echo hi", kind: "execute", rawInput: { command: "echo hi" } },
        options: [{ optionId: "allow-once", name: "Allow", kind: "allow_once" }, { optionId: "reject", name: "Reject", kind: "reject_once" }],
      });
      fake.update(sessionID, { sessionUpdate: "tool_call_update", toolCallId: "t1", status: "completed", rawOutput: "hi" });
    };
    const live = controller(agent);
    live.start("해 줘");
    await until(() => live.snapshot.pending.length === 1);
    const pending = live.snapshot.pending[0]!;
    expect(pending.kind).toBe("permission");
    const tool = live.snapshot.items.find((item) => item.content.kind === "tool");
    expect(tool?.content.kind === "tool" ? tool.content.call.state : undefined).toBe("awaitingDecision");
    live.respond(pending.requestID, { kind: "selected", optionId: "allow-once" });
    await until(() => !live.snapshot.status.isTurnActive);
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "allow-once" } });
    const done = live.snapshot.items.find((item) => item.content.kind === "tool");
    expect(done?.content.kind === "tool" ? [done.content.call.state, done.content.call.result, done.content.call.kind] : []).toEqual(["succeeded", "hi", "execute"]);
  });

  test("관문이 물은 호출이면 카드에 사유를 단다", async () => {
    const agent = new FakeAgent();
    agent.script = async (fake, { sessionID }) => {
      await fake.request("session/request_permission", {
        sessionId: sessionID,
        toolCall: { toolCallId: "t2", name: "Bash", title: "gh pr comment", rawInput: { command: "gh pr comment 1 -b hi" } },
        options: [{ optionId: "a", name: "Allow", kind: "allow_once" }, { optionId: "r", name: "Reject", kind: "reject_once" }],
      });
    };
    const live = controller(agent);
    live.noteGuard("Bash", "gh pr comment 1 -b hi", "발신입니다");
    live.start("보내");
    await until(() => live.snapshot.pending.length === 1);
    const pending = live.snapshot.pending[0]!;
    expect(pending.kind === "permission" ? pending.request.guardReason : undefined).toBe("발신입니다");
    live.respond(pending.requestID, { kind: "selected", optionId: "r" });
  });

  test("앱 도구는 묻지 않고 허용한다", async () => {
    const agent = new FakeAgent();
    let outcome: unknown;
    agent.script = async (fake, { sessionID }) => {
      outcome = await fake.request("session/request_permission", {
        sessionId: sessionID,
        toolCall: { toolCallId: "t3", name: "mcp_turn_update_plan", rawInput: {} },
        options: [{ optionId: "a", name: "Allow", kind: "allow_once" }, { optionId: "r", name: "Reject", kind: "reject_once" }],
      });
    };
    const live = controller(agent, { autoAllow: (name) => name === "mcp__turn__update_plan" });
    live.start("계획");
    await until(() => outcome !== undefined);
    expect(outcome).toEqual({ outcome: { outcome: "selected", optionId: "a" } });
    expect(live.snapshot.pending).toEqual([]);
  });

  test("질문(elicitation)에 답한다", async () => {
    const agent = new FakeAgent();
    let answer: unknown;
    agent.script = async (fake, { sessionID }) => {
      answer = await fake.request("elicitation/create", {
        sessionId: sessionID, mode: "form", message: "색은?",
        requestedSchema: { type: "object", properties: { color: { type: "string", oneOf: [{ const: "red", title: "빨강" }, { const: "blue", title: "파랑" }] } } },
      });
    };
    const live = controller(agent);
    live.start("물어 봐");
    await until(() => live.snapshot.pending.length === 1);
    const pending = live.snapshot.pending[0]!;
    expect(pending.kind === "elicitation" ? pending.fields[0]?.choices?.map((choice) => choice.label) : []).toEqual(["빨강", "파랑"]);
    live.answer(pending.requestID, { action: "accept", content: { color: "blue" } });
    await until(() => answer !== undefined);
    expect(answer).toEqual({ action: "accept", content: { color: "blue" } });
  });

  test("도는 턴에 바로 넣은 글은 합류하고 열린 프롬프트가 모두 끝나야 턴이 닫힌다", async () => {
    const agent = new FakeAgent();
    let release: (() => void) | undefined;
    agent.script = (fake, { sessionID, text }) => {
      if (text === "첫") return new Promise<string>((resolve) => { release = () => resolve("end_turn"); });
      fake.say(sessionID, "합쳐 답함");
      return "end_turn";
    };
    const live = controller(agent);
    live.start("첫");
    await until(() => agent.prompts.length === 1);
    live.sendNow("둘째");
    await until(() => agent.prompts.length === 2);
    await until(() => texts(live.snapshot, "assistant").length === 1);
    expect(live.snapshot.status.isTurnActive).toBe(true);
    release!();
    await until(() => !live.snapshot.status.isTurnActive);
    expect(live.snapshot.items.filter((item) => item.content.kind === "notice" && item.content.notice.kind === "turnStats")).toHaveLength(1);
  });

  test("끼워 넣기를 알린 에이전트에는 바로 넣는 글을 그 길로 넣고 턴의 끝은 먼저 보낸 프롬프트가 받는다", async () => {
    const agent = new FakeAgent({ steering: true });
    let release: () => void = () => undefined;
    agent.script = async (fake, { sessionID }) => {
      await new Promise<void>((resolve) => { release = resolve; });
      fake.say(sessionID, "끝");
    };
    const live = controller(agent);
    live.start("첫째");
    await until(() => agent.prompts.length === 1);
    live.sendNow("끼워 넣는 글");
    await until(() => agent.steered.length === 1);
    expect(agent.steered).toEqual(["끼워 넣는 글"]);
    expect(agent.prompts.map((prompt) => prompt.text)).toEqual(["첫째"]);
    expect(live.snapshot.status.isTurnActive).toBe(true);
    release();
    await until(() => !live.snapshot.status.isTurnActive);
    expect(texts(live.snapshot, "user")).toEqual(["첫째", "끼워 넣는 글"]);
  });

  test("도는 턴이 없을 때의 끼워 넣기는 프롬프트로 간다", async () => {
    const agent = new FakeAgent({ steering: true });
    const live = controller(agent);
    live.start();
    await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
    live.sendNow("그냥 보낸다");
    await until(() => agent.prompts.length === 1);
    expect(agent.steered).toEqual([]);
    expect(agent.prompts[0]!.text).toBe("그냥 보낸다");
  });

  test("가르기를 알린 연결의 대화를 가르면 갈래를 여는 길이 온다", async () => {
    const agent = new FakeAgent({ fork: true });
    const live = controller(agent);
    live.start();
    await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
    expect(live.abilities.fork).toBe(true);
    expect(live.abilities.steering).toBe(false);
    expect(await live.fork({ cursor: "u-2" })).toEqual({ kind: "resume", sessionID: "fork-1", replay: true });
    expect(await live.fork({ turn: 3 })).toEqual({ kind: "resume", sessionID: "fork-2", replay: true });
    expect(agent.forks).toEqual([{ cursor: "u-2" }, { turn: 3 }]);
  });

  test("가르기를 알리지 않은 에이전트의 가르기는 던진다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    live.start();
    await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
    await expect(live.fork()).rejects.toThrow("가르지 못합니다");
  });

  test("압축·안내·제안·하위 에이전트 글·비용과 한도의 갱신을 대화에 싣는다", async () => {
    const agent = new FakeAgent();
    agent.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "plan", entries: [{ content: "첫 일", status: "completed", priority: "medium" }, { content: "둘째 일", status: "in_progress", priority: "medium" }] });
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "agent-1", name: "Agent", kind: "other", status: "in_progress", rawInput: { prompt: "찾아 줘" } });
      fake.emit({ kind: "agentText", text: "하위 답", parentToolUseID: "agent-1" });
      fake.emit({ kind: "toolCall", created: true, update: { toolCallId: "t-child", name: "Read", kind: "read", status: "completed", parentToolUseID: "agent-1" } });
      fake.update(sessionID, { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "본 답" }, messageId: "msg_1" });
      fake.emit({ kind: "notice", severity: "warning", title: "Stop says", description: "확인하십시오" });
      fake.emit({ kind: "compaction", id: "c1", status: "in_progress" });
      fake.emit({ kind: "compaction", id: "c1", status: "completed", summary: "요약" });
      fake.emit({
        kind: "usage", used: 1200, size: 200000, cost: { amount: 0.42, currency: "USD" },
        rateLimit: { status: "allowed_warning", resetsAt: 1790000000, window: "five_hour", utilization: 0.91 },
      });
    };
    const live = controller(agent);
    live.start("해 줘");
    await until(() => !live.snapshot.status.isTurnActive && live.snapshot.items.some((item) => item.content.kind === "assistant"));
    agent.emit({ kind: "suggestions", prompts: ["테스트도 돌려 줘"] });
    await until(() => live.snapshot.status.promptSuggestion !== undefined);
    const model = live.snapshot;
    expect(model.tasks.map((task) => [task.subject, task.status])).toEqual([["첫 일", "completed"], ["둘째 일", "in_progress"]]);
    const child = model.items.filter((item) => item.parentToolUseID === "agent-1");
    expect(child.map((item) => item.content.kind)).toEqual(["assistant", "tool"]);
    const main = model.items.find((item) => item.content.kind === "assistant" && item.parentToolUseID === undefined);
    expect(main?.messageID).toBe("msg_1");
    const notices = model.items.flatMap((item) => (item.content.kind === "notice" ? [item.content.notice] : []));
    expect(notices.map((notice) => notice.kind)).toContain("compacted");
    expect(notices.some((notice) => notice.text === "Stop says · 확인하십시오")).toBe(true);
    expect(model.status.isCompacting).toBeUndefined();
    expect(model.status.cost).toEqual({ amount: 0.42, currency: "USD" });
    expect(model.status.rateLimit).toEqual({ status: "allowed_warning", resetsAt: 1790000000, window: "five_hour", utilization: 0.91 });
    expect(model.status.promptSuggestion).toBe("테스트도 돌려 줘");
    live.send("다음");
    await until(() => live.snapshot.status.promptSuggestion === undefined);
  });

  test("작업의 시작·끝을 따로 알리는 에이전트의 백그라운드 작업 — 하위 에이전트의 작업과 앞에서 도는 작업은 목록에 서지 않는다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    live.start();
    await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
    const raw = (message: Record<string, unknown>) => {
      const update = decodeTask({ type: "system", ...message } as never);
      if (update !== undefined) agent.backgroundTask(update);
    };
    raw({ subtype: "task_started", task_id: "bg1", description: "dev 서버", task_type: "local_bash", is_backgrounded: true, tool_use_id: "t1" });
    raw({ subtype: "task_started", task_id: "fg1", description: "테스트 실행", task_type: "local_bash", is_backgrounded: false });
    raw({ subtype: "task_started", task_id: "sub1", description: "찾기", task_type: "local_agent", subagent_type: "Explore" });
    await until(() => live.snapshot.background.length === 2);
    expect(live.snapshot.background.map((task) => [task.id, task.title, task.state, task.backgrounded])).toEqual([
      ["bg1", "dev 서버", "running", true], ["fg1", "테스트 실행", "running", false],
    ]);
    raw({ subtype: "task_updated", task_id: "fg1", patch: { is_backgrounded: true } });
    raw({ subtype: "task_notification", task_id: "sub1", status: "completed", output_file: "/tmp/sub.output", summary: "끝" });
    raw({ subtype: "task_notification", task_id: "bg1", status: "failed", output_file: "/tmp/bg1.output", summary: "exit 1" });
    await until(() => live.snapshot.background.some((task) => task.state === "failed"));
    expect(live.snapshot.background.map((task) => [task.id, task.state, task.backgrounded, task.outputFile])).toEqual([
      ["bg1", "failed", true, "/tmp/bg1.output"], ["fg1", "running", true, undefined],
    ]);
  });

  test("답이 이어지는데 아직 도는 명령은 백그라운드 작업이다 — 그 호출이 끝나면 작업도 끝난다", async () => {
    const agent = new FakeAgent();
    let finish: () => void = () => undefined;
    agent.script = async (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "cmd", name: "run_command", kind: "execute", status: "in_progress", rawInput: { CommandLine: "npm run dev" } });
      fake.say(sessionID, "띄웠습니다");
      await new Promise<void>((resolve) => { finish = resolve; });
      fake.update(sessionID, { sessionUpdate: "tool_call_update", toolCallId: "cmd", status: "completed", rawOutput: { output: "ready\nlistening on 3000" } });
    };
    const live = controller(agent);
    live.start("서버 띄워 줘");
    await until(() => live.snapshot.background.length === 1);
    expect(live.snapshot.background[0]).toMatchObject({ id: "tool:cmd", title: "npm run dev", state: "running", toolUseID: "cmd" });
    finish();
    await until(() => live.snapshot.background[0]!.state === "completed");
    expect(live.snapshot.background[0]!.summary).toBe("listening on 3000");
  });

  test("도구 결과의 그림은 본문을 모델의 표에 두고 호출에는 참조만 단다", async () => {
    const agent = new FakeAgent();
    const body = "iVBORw0KGgoAAAANSUhEUg";
    agent.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "shot", name: "mcp_preview_preview_screenshot", kind: "other", status: "in_progress", rawInput: {} });
      fake.update(sessionID, {
        sessionUpdate: "tool_call_update", toolCallId: "shot", status: "completed",
        content: [{ type: "content", content: { type: "image", mimeType: "image/png", data: body } }],
      });
    };
    const live = controller(agent);
    live.start("화면 찍어 줘");
    await until(() => !live.snapshot.status.isTurnActive && live.snapshot.items.some((item) => item.content.kind === "tool"));
    const model = live.snapshot;
    const call = model.items.flatMap((item) => (item.content.kind === "tool" ? [item.content.call] : []))[0]!;
    expect(call.resultImages).toEqual([{ id: "shot:image:0", mediaType: "image/png" }]);
    expect(model.images.get("shot:image:0")).toEqual({ mediaType: "image/png", data: body });
    expect(JSON.stringify(model.items).includes(body)).toBe(false);
  });

  test("하위 대화를 따로 쥐는 연결은 턴이 끝날 때 그 대화를 다시 읽어 띄운 호출 아래에 단다", async () => {
    const agent = new FakeAgent({ subagentTool: "invoke_subagent" });
    agent.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "spawn", name: "invoke_subagent", kind: "other", status: "completed", rawInput: { Prompt: "읽어 줘" } });
      fake.say(sessionID, "하위 에이전트가 읽었습니다");
      fake.subagentTranscripts = [[
        { sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "읽는다" } },
        { sessionUpdate: "tool_call", toolCallId: "child-read", name: "read_file", kind: "read", status: "completed" },
        { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "hello 입니다" } },
      ]];
    };
    const live = controller(agent);
    live.start("a.txt 를 하위 에이전트로 읽어 줘");
    await until(() => live.snapshot.items.some((item) => item.parentToolUseID === "spawn"));
    const children = live.snapshot.items.filter((item) => item.parentToolUseID === "spawn");
    expect(children.map((item) => item.content.kind)).toEqual(["thinking", "tool", "assistant"]);
    expect(agent.subagentReads).toBe(1);
    expect(texts(live.snapshot, "assistant").filter((text) => text === "hello 입니다")).toHaveLength(1);
    expect(live.snapshot.items.filter((item) => item.parentToolUseID === undefined && item.content.kind === "assistant")).toHaveLength(1);
    agent.script = (fake, { sessionID }) => { fake.say(sessionID, "네"); };
    live.send("고마워");
    await until(() => agent.subagentReads === 2);
    await until(() => live.snapshot.items.filter((item) => item.parentToolUseID === "spawn").length === 3);
    expect(live.snapshot.items.filter((item) => item.id === "child-read")).toHaveLength(1);
  });

  test("턴 중에 보낸 글은 쌓였다가 턴이 끝나면 한 턴으로 나간다", async () => {
    const agent = new FakeAgent();
    let release: (() => void) | undefined;
    agent.script = (_fake, { text }) => (text === "첫" ? new Promise<string>((resolve) => { release = () => resolve("end_turn"); }) : "end_turn");
    const live = controller(agent);
    live.start("첫");
    await until(() => agent.prompts.length === 1);
    live.send("가");
    live.send("나");
    expect(live.snapshot.queued.map((message) => message.text)).toEqual(["가", "나"]);
    release!();
    await until(() => agent.prompts.length === 2);
    expect(agent.prompts[1]!.text).toBe("가\n\n나");
  });

  test("턴의 출처를 연결에 건넨다 — 사람이 보낸 글은 첫 턴이든 뒤의 턴이든 사람, 앱의 이어 가기는 그 출처다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    live.start("첫 턴의 글");
    await until(() => agent.prompts.length === 1 && !live.snapshot.status.isTurnActive);
    live.send("사람이 친 글");
    await until(() => agent.prompts.length === 2 && !live.snapshot.status.isTurnActive);
    live.sendFrom("이어 가 주십시오", "auto-continuation", "이어 갑니다");
    await until(() => agent.prompts.length === 3 && !live.snapshot.status.isTurnActive);
    live.sendFrom("옆 세션의 말", { kind: "peer", from: "s2", name: "옆 세션" }, "옆 세션의 말");
    await until(() => agent.prompts.length === 4);
    expect(agent.prompts.map((prompt) => prompt.input.origin)).toEqual([
      { kind: "human" }, { kind: "human" }, { kind: "auto-continuation" }, { kind: "peer", from: "s2", name: "옆 세션" },
    ]);
  });

  test("멈추면 열린 권한 요청을 거두고 턴을 멈춘다", async () => {
    const agent = new FakeAgent();
    let outcome: unknown;
    agent.script = async (fake, { sessionID }) => {
      outcome = await fake.request("session/request_permission", {
        sessionId: sessionID, toolCall: { toolCallId: "t4", name: "Bash", rawInput: {} },
        options: [{ optionId: "a", name: "Allow", kind: "allow_once" }],
      });
      return "cancelled";
    };
    const live = controller(agent);
    live.start("길게");
    await until(() => live.snapshot.pending.length === 1);
    live.interrupt();
    await until(() => !live.snapshot.status.isTurnActive);
    expect(outcome).toEqual({ outcome: { outcome: "cancelled" } });
    expect(agent.cancelled).toBe(1);
    expect(live.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.kind === "interrupted")).toBe(true);
  });

  test("에이전트가 스스로 연 턴은 사람 줄 없이 열리고, 끝나면 흘리던 답을 닫고 쌓인 글을 내보낸다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    const ends: boolean[] = [];
    live.setObservers(undefined, (status) => ends.push(status.isTurnActive));
    live.start();
    await booted(live);
    agent.agentTurn({ kind: "began" });
    agent.say(agent.sessionID, "빌드가 끝났습니다");
    await until(() => texts(live.snapshot, "assistant").length === 1);
    expect(live.snapshot.status.isTurnActive).toBe(true);
    expect(texts(live.snapshot, "user")).toEqual([]);
    live.send("다음 일");
    expect(live.snapshot.queued.map((message) => message.text)).toEqual(["다음 일"]);
    expect(agent.prompts).toEqual([]);

    agent.agentTurn({ kind: "ended", result: { stopReason: "end_turn", usage: { outputTokens: 12, totalTokens: 12 } } });
    await until(() => agent.prompts.length === 1);
    const answer = live.snapshot.items.find((item) => item.content.kind === "assistant")!;
    expect(answer.content.kind === "assistant" && answer.content.isStreaming).toBe(false);
    expect(ends[0]).toBe(false);
    expect(texts(live.snapshot, "user")).toEqual(["다음 일"]);
    await until(() => !live.snapshot.status.isTurnActive);
  });

  test("스스로 연 턴도 멈춘다 — 열린 프롬프트가 없어도 연결에 멈춤을 보낸다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    live.start();
    await booted(live);
    live.interrupt();
    expect(agent.cancelled).toBe(0);
    agent.agentTurn({ kind: "began" });
    await until(() => live.snapshot.status.isTurnActive);
    live.interrupt();
    expect(agent.cancelled).toBe(1);
    agent.agentTurn({ kind: "ended", result: { stopReason: "cancelled" } });
    await until(() => !live.snapshot.status.isTurnActive);
    expect(live.snapshot.items.at(-1)?.content).toEqual({ kind: "notice", notice: { kind: "interrupted", text: "중단했습니다." } });
  });

  test("스스로 연 턴 도중에 바로 보낸 프롬프트가 있으면 그 답까지 턴이 이어진다 — 시작을 알리지 못한 턴의 끝도 흘리던 답을 닫는다", async () => {
    const agent = new FakeAgent();
    let release: () => void = () => undefined;
    agent.script = () => new Promise<void>((resolve) => { release = resolve; });
    const live = controller(agent);
    live.start();
    await booted(live);
    agent.agentTurn({ kind: "began" });
    await until(() => live.snapshot.status.isTurnActive);
    live.sendNow("이것도");
    await until(() => agent.prompts.length === 1);
    agent.agentTurn({ kind: "ended", result: { stopReason: "end_turn" } });
    await Bun.sleep(5);
    expect(live.snapshot.status.isTurnActive).toBe(true);
    release();
    await until(() => !live.snapshot.status.isTurnActive);

    agent.say(agent.sessionID, "알림에 답합니다");
    await until(() => texts(live.snapshot, "assistant").includes("알림에 답합니다"));
    agent.agentTurn({ kind: "ended", result: { stopReason: "end_turn" } });
    await until(() => live.snapshot.items.every((item) => item.content.kind !== "assistant" || !item.content.isStreaming));
    expect(live.snapshot.status.isTurnActive).toBe(false);
  });

  test("에이전트가 거둔 권한 요청은 카드를 내린다", async () => {
    const agent = new FakeAgent();
    const withdrawn = new AbortController();
    let outcome: unknown;
    agent.script = async (fake, { sessionID }) => {
      outcome = await fake.request("session/request_permission", {
        sessionId: sessionID,
        toolCall: { toolCallId: "t1", name: "Bash", title: "echo hi", kind: "execute", rawInput: { command: "echo hi" } },
        options: [{ optionId: "allow-once", name: "Allow", kind: "allow_once" }, { optionId: "reject", name: "Reject", kind: "reject_once" }],
      }, withdrawn.signal);
    };
    const live = controller(agent);
    live.start("해 줘");
    await until(() => live.snapshot.pending.length === 1);
    withdrawn.abort();
    await until(() => outcome !== undefined);
    expect(outcome).toEqual({ outcome: { outcome: "cancelled" } });
    expect(live.snapshot.pending).toEqual([]);
  });

  test("이어 열기는 기록을 다시 흘려 받는다", async () => {
    const agent = new FakeAgent();
    agent.replay = [
      { sessionUpdate: "user_message_chunk", content: { type: "text", text: "지난 질문" } },
      { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "지난 답" } },
      { sessionUpdate: "tool_call", toolCallId: "old", name: "Read", kind: "read", status: "completed", rawInput: { file_path: "/a.ts" } },
    ];
    const live = controller(agent, { open: { kind: "resume", sessionID: "past", replay: true } });
    live.start();
    await until(() => live.snapshot.status.sessionID === "past" && live.snapshot.status.isStarting !== true);
    const model = live.snapshot;
    expect(texts(model, "user")).toEqual(["지난 질문"]);
    expect(texts(model, "assistant")).toEqual(["지난 답"]);
    expect(model.status.isTurnActive).toBe(false);
    expect(agent.opens[0]).toMatchObject({ kind: "load", sessionID: "past" });
  });

  test("앱 도구의 HTTP 호출은 흐름에 먼저 나온 호출만 받는다", async () => {
    const agent = new FakeAgent();
    agent.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "m1", name: "mcp__turn__update_plan", status: "pending" });
    };
    const live = controller(agent);
    live.start("계획");
    await until(() => !live.snapshot.status.isTurnActive);
    expect(await live.announced("mcp__turn__update_plan", 50)).toBe(true);
    expect(await live.announced("mcp__turn__update_plan", 50)).toBe(false);
  });

  test("프로세스가 나가면 끝난 세션이 되고 exited 가 풀린다", async () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    live.start();
    await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
    agent.exit(1, "boom");
    await live.exited;
    await until(() => live.snapshot.status.exitCode === 1);
    expect(live.stderrTail).toBe("boom");
  });

  test("로그인 전이면 안내 줄을 남기고 내린다", async () => {
    const agent = new FakeAgent({ newSessionError: { code: -32000, message: "Authentication required" } });
    const live = controller(agent);
    live.start();
    await live.exited;
    expect(live.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.text.includes("로그인"))).toBe(true);
  });

  test("버리며 닫는 세션은 사람 줄이 한 번도 없었을 때만 연결에 버린다고 알린다", async () => {
    const blank = new FakeAgent();
    const untouched = controller(blank);
    untouched.start();
    await booted(untouched);
    await untouched.close({ discard: true });
    expect(blank.discards).toEqual([true]);
    const kept = new FakeAgent();
    const stopped = controller(kept);
    stopped.start();
    await booted(stopped);
    await stopped.close();
    expect(kept.discards).toEqual([false]);
    const spoken = new FakeAgent();
    const talked = controller(spoken);
    talked.start("안녕");
    await until(() => spoken.prompts.length === 1 && !talked.snapshot.status.isTurnActive);
    await talked.close({ discard: true });
    expect(spoken.discards).toEqual([false]);
    const slow = new FakeAgent({ openDelayMs: 30 });
    const typed = controller(slow);
    typed.start("뜨기 전에");
    await typed.close({ discard: true });
    expect(slow.discards).toEqual([false]);
    const past = new FakeAgent();
    past.replay = [{ sessionUpdate: "user_message_chunk", content: { type: "text", text: "지난 질문" } }];
    const resumed = controller(past, { open: { kind: "resume", sessionID: "past", replay: true } });
    resumed.start();
    await until(() => resumed.snapshot.status.sessionID === "past" && resumed.snapshot.status.isStarting !== true);
    await resumed.close({ discard: true });
    expect(past.discards).toEqual([false]);
  });

  test("앱 종료의 앞 박자는 사람 줄이 한 번도 없던 세션만 버리며 닫고 프로세스는 내리지 않는다 — 내리는 것은 쥔 쪽이 모두 닫힌 뒤에 한다", async () => {
    const blank = new FakeAgent();
    const untouched = controller(blank);
    untouched.start();
    await booted(untouched);
    await untouched.closeBlank();
    expect(blank.discards).toEqual([true]);
    expect(blank.isRunning).toBe(true);
    untouched.terminateNow();
    expect(blank.isRunning).toBe(false);
    const spoken = new FakeAgent();
    const talked = controller(spoken);
    talked.start("안녕");
    await until(() => spoken.prompts.length === 1 && !talked.snapshot.status.isTurnActive);
    await talked.closeBlank();
    expect(spoken.calls).not.toContain("close");
    expect(spoken.isRunning).toBe(true);
  });
});

describe("promptInput", () => {
  test("글머리의 첨부 파일은 떼어 files 로, 그림은 그대로 싣는다", () => {
    const image = { id: "i", mediaType: "image/png", data: new Uint8Array([1, 2]) };
    expect(promptInput('@"/tmp/a.ts"\n\n봐 줘', [image])).toEqual({
      text: "봐 줘", images: [image], files: [{ path: "/tmp/a.ts", directory: false }],
    });
  });
});
