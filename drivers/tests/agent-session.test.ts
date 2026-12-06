import { describe, expect, test } from "bun:test";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { AGENT_KINDS } from "../../shared/session/agent-protocol.ts";
import { agyAgent } from "../agy/agent.ts";
import { claudeAgent } from "../claude/agent.ts";
import { AgentAuthRequired, AgentUnsupported, agentErrorCode } from "../connection/errors.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import { TESTED_VERSIONS } from "../agents/versions.ts";
import { AgentSession, type AgentSessionInit, type SessionEvent } from "../session/agent-session.ts";
import { observeSession, type SessionHooks } from "../session/hooks.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { FakeAgent, until } from "./fake-agent.ts";

const SPEC: AgentSessionSpec = { agent: "claude", cwd: "/tmp/repo", env: {}, executable: "/bin/claude", packs: [], mcpServers: [], additionalDirectories: [] };

function session(agent: FakeAgent, extra: Partial<AgentSessionInit> = {}): { session: AgentSession; events: SessionEvent[]; kinds: () => string[] } {
  if (extra.open !== undefined) agent.opening = extra.open;
  const created = new AgentSession({ id: "s1", agent: claudeAgent(), spec: SPEC, connection: agent, claims: new SessionClaims(() => false), ...extra });
  const events: SessionEvent[] = [];
  created.listen((event) => events.push(event));
  return { session: created, events, kinds: () => events.map((event) => event.kind) };
}

const input = (text: string) => ({ text, images: [], files: [] });

describe("AgentSession — 기동", () => {
  test("띄우고 열고 설정을 맞춘 뒤에야 준비가 된다 — 뜨기 전에 보낸 글은 뜬 뒤 보낸 차례대로 나간다", async () => {
    const agent = new FakeAgent({ openDelayMs: 5, agentVersion: TESTED_VERSIONS.claude });
    const { session: live, kinds } = session(agent, { preferences: { model: "haiku", mode: "plan", effort: "nope" } });
    const outcomes: string[] = [];
    live.start(() => live.dispatch(input("첫째"), (outcome) => outcomes.push(`첫째:${outcome}`)));
    live.dispatch(input("둘째"), (outcome) => outcomes.push(`둘째:${outcome}`));
    expect(live.isReady).toBe(false);
    const opened = await live.opened();
    expect(opened.sessionID).toBe("fake-session-1");
    await until(() => outcomes.length === 2);
    expect(outcomes).toEqual(["첫째:accepted", "둘째:accepted"]);
    expect(agent.prompts.map((prompt) => prompt.text)).toEqual(["첫째", "둘째"]);
    expect(agent.configChanges).toEqual([{ configId: "model", value: "haiku" }, { configId: "mode", value: "plan" }]);
    expect(live.mode).toBe("plan");
    const order = kinds();
    expect(order.indexOf("opened")).toBeLessThan(order.indexOf("ready"));
    expect(order.filter((kind) => kind === "turnOpened")).toEqual(["turnOpened"]);
    expect(order.at(-1)).toBe("turnEnded");
    expect(live.version).toEqual({ running: TESTED_VERSIONS.claude, tested: TESTED_VERSIONS.claude, drift: "same" });
  });

  test("저장해 둔 옛 모드 id 는 중립 id 로 맞춰 싣는다", async () => {
    const agent = new FakeAgent();
    const { session: live } = session(agent, { preferences: { mode: "accept-edits" } });
    live.start();
    await until(() => live.isReady);
    expect(agent.configChanges).toEqual([{ configId: "mode", value: "acceptEdits" }]);
  });

  test("로그인 전이면 그 에이전트의 로그인 안내로 실패를 알리고 기다리던 글을 버린다", async () => {
    const agent = new FakeAgent({ newSessionError: { code: -32000, message: "auth" } });
    const { session: live, events } = session(agent);
    live.start();
    const failed = live.prompt(input("안녕")).then(() => undefined, (error: unknown) => error);
    await expect(live.opened()).rejects.toBeInstanceOf(AgentAuthRequired);
    expect(await failed).toBeInstanceOf(AgentAuthRequired);
    const failure = events.find((event) => event.kind === "failed");
    expect(failure).toMatchObject({ kind: "failed", message: claudeAgent().loginHint });
    expect(agent.prompts).toEqual([]);
  });

  test("다른 세션이 쥔 세션은 이어 열지 않는다", () => {
    const claims = new SessionClaims(() => false);
    claims.claim("past", "other");
    const { session: live } = session(new FakeAgent(), { open: { kind: "resume", sessionID: "past", replay: true }, claims });
    expect(() => live.start()).toThrow("다른 곳에서 열려 있습니다");
  });

  test("명세가 청한 것을 지키지 못하는 에이전트는 띄우지 않는다 — 조용히 무시하지 않는다", () => {
    const definition = agyAgent({ workspace: "/tmp/soguem-test-agy-workspace" });
    const spec: AgentSessionSpec = { ...SPEC, agent: "agy", isolated: true };
    const live = new AgentSession({ id: "s2", agent: definition, spec, connection: new FakeAgent(), claims: new SessionClaims(() => false) });
    let thrown: unknown;
    try {
      live.start();
    } catch (error) {
      thrown = error;
    }
    expect(thrown).toBeInstanceOf(AgentUnsupported);
    expect(agentErrorCode(thrown)).toBe("unsupported");
    expect(() => definition.validate({ ...SPEC, agent: "agy", noBuiltinTools: true })).toThrow("관문");
    expect(() => definition.validate({ ...SPEC, agent: "agy", noBuiltinTools: true, gateCommand: "'soguem'" })).not.toThrow();
    expect(() => definition.validate({ ...SPEC, agent: "agy", subagents: { reviewer: { description: "d", prompt: "p" } } })).toThrow("하위 에이전트");
    expect(() => claudeAgent().validate({ ...SPEC, isolated: true, noBuiltinTools: true, thinkingOff: true })).not.toThrow();
  });

  test("명세의 모든 칸을 그 에이전트의 드라이버나 세션의 층이 읽는다", () => {
    const root = join(import.meta.dir, "..");
    const sources = (folder: string): string => readdirSync(join(root, folder))
      .filter((name) => name.endsWith(".ts")).map((name) => readFileSync(join(root, folder, name), "utf8")).join("\n");
    const declared = /export interface AgentSessionSpec \{([\s\S]*?)\n\}/.exec(readFileSync(join(root, "agents", "agent.ts"), "utf8"))?.[1] ?? "";
    const fields = [...declared.matchAll(/^ {2}(\w+)\??:/gm)].map((match) => match[1]!).filter((field) => field !== "agent");
    expect(fields.length).toBeGreaterThan(15);
    const reads = (text: string, field: string): boolean => new RegExp(`\\b(?:spec|policy)\\??\\.${field}\\b`).test(text);
    const shared = ["session", "run", "gate"].map(sources).join("\n");
    const same = (field: string): string[] => (field === "gate" || field === "gateCommand" ? ["gate", "gateCommand"] : [field]);
    const unread = AGENT_KINDS.flatMap((kind) => {
      const driver = sources(kind);
      return fields.filter((field) => !same(field).some((name) => reads(driver, name) || reads(shared, name))).map((field) => `${kind}.${field}`);
    });
    expect(unread).toEqual([]);
  });
});

describe("AgentSession — 턴", () => {
  test("열린 프롬프트가 모두 끝나야 턴이 끝난다 — 프롬프트마다 제 끝을 받는다", async () => {
    const agent = new FakeAgent();
    let release: (() => void) | undefined;
    agent.script = async (fake, { sessionID, text }) => {
      if (text === "긴 일") await new Promise<void>((resolve) => { release = resolve; });
      fake.say(sessionID, `${text} 끝`);
    };
    const { session: live, kinds } = session(agent);
    live.start();
    await until(() => live.isReady);
    const first = live.prompt(input("긴 일"));
    const second = live.prompt(input("짧은 일"));
    expect((await second).stopReason).toBe("end_turn");
    expect(live.turnActive).toBe(true);
    expect(kinds()).not.toContain("turnEnded");
    release?.();
    await first;
    expect(live.turnActive).toBe(false);
    expect(kinds().filter((kind) => kind === "turnEnded")).toEqual(["turnEnded"]);
    expect(kinds().filter((kind) => kind === "turnOpened")).toEqual(["turnOpened"]);
  });

  test("오류로 끝난 프롬프트는 던지고 턴은 실패로 닫힌다", async () => {
    const agent = new FakeAgent();
    agent.script = () => {
      throw new Error("API 오류");
    };
    const { session: live, events } = session(agent);
    live.start();
    await expect(live.prompt(input("안녕"))).rejects.toThrow("API 오류");
    expect(events.at(-1)).toEqual({ kind: "turnFailed", message: "API 오류" });
  });

  test("에이전트가 스스로 연 턴도 시작과 끝을 알린다", async () => {
    const agent = new FakeAgent();
    const { session: live, events } = session(agent);
    live.start();
    await until(() => live.isReady);
    agent.agentTurn({ kind: "began" });
    await Bun.sleep(1);
    expect(live.turnActive).toBe(true);
    agent.agentTurn({ kind: "ended", result: { stopReason: "end_turn" } });
    await Bun.sleep(1);
    expect(live.turnActive).toBe(false);
    expect(events.slice(-3).map((event) => event.kind)).toEqual(["turnStarted", "turnOpened", "turnEnded"]);
    expect(events.at(-2)).toEqual({ kind: "turnOpened", origin: "agent" });
  });

  test("프로세스가 나가면 기다리던 요청을 거두고 끝을 알린다", async () => {
    const agent = new FakeAgent();
    const { session: live, events } = session(agent);
    live.start();
    await until(() => live.isReady);
    const options = [{ optionId: "ok", name: "Allow", kind: "allow_once" }];
    const asked = agent.request("session/request_permission", { sessionId: "fake-session-1", options, toolCall: { toolCallId: "t1", name: "Bash" } });
    await until(() => events.some((event) => event.kind === "permission"));
    agent.exit(1, "죽었다");
    expect(await asked).toEqual({ outcome: { outcome: "cancelled" } });
    expect(live.hasExited).toBe(true);
    expect(events.at(-1)).toEqual({ kind: "exited", code: 1, stderrTail: "죽었다" });
    await live.exited;
    await expect(live.prompt(input("늦은 글"))).rejects.toThrow();
  });
});

describe("AgentSession — 사람에게 묻는 요청", () => {
  const options = [{ optionId: "ok", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Reject", kind: "reject_once" }];

  test("사람 없는 세션은 규칙이 답하고 사건으로 내지 않는다 — 허용한 도구는 묻지 않는다", async () => {
    const agent = new FakeAgent();
    const { session: live, kinds } = session(agent, {
      spec: { ...SPEC, allowedTools: ["mcp__result__submit_result"] },
      policy: { permission: (request) => ({ kind: "selected", optionId: request.toolName === "Read" ? "ok" : "no" }), elicitation: () => ({ action: "decline" }) },
    });
    live.start();
    await until(() => live.isReady);
    const ask = (name: string) => agent.request("session/request_permission", { sessionId: "fake-session-1", options, toolCall: { toolCallId: name, name } });
    expect(await ask("Read")).toEqual({ outcome: { outcome: "selected", optionId: "ok" } });
    expect(await ask("Bash")).toEqual({ outcome: { outcome: "selected", optionId: "no" } });
    expect(await ask("mcp__result__submit_result")).toEqual({ outcome: { outcome: "selected", optionId: "ok" } });
    expect(kinds()).not.toContain("permission");
  });

  test("사람에게 물은 요청은 답할 때까지 열려 있고, 에이전트가 거두면 거둔 답으로 닫힌다", async () => {
    const agent = new FakeAgent();
    const { session: live, events } = session(agent);
    live.start();
    await until(() => live.isReady);
    const first = agent.request("session/request_permission", { sessionId: "fake-session-1", options, toolCall: { toolCallId: "t1", name: "Bash" } });
    await until(() => events.some((event) => event.kind === "permission"));
    const asked = events.find((event) => event.kind === "permission") as Extract<SessionEvent, { kind: "permission" }>;
    expect(live.respond(asked.requestID, { kind: "selected", optionId: "ok" })).toBe(true);
    expect(await first).toEqual({ outcome: { outcome: "selected", optionId: "ok" } });
    expect(live.respond(asked.requestID, { kind: "cancelled" })).toBe(false);

    const withdrawn = new AbortController();
    const second = agent.request("session/request_permission", { sessionId: "fake-session-1", options, toolCall: { toolCallId: "t2", name: "Bash" } }, withdrawn.signal);
    await until(() => events.filter((event) => event.kind === "permission").length === 2);
    withdrawn.abort();
    expect(await second).toEqual({ outcome: { outcome: "cancelled" } });
    const answers = events.filter((event) => event.kind === "answered") as Extract<SessionEvent, { kind: "answered" }>[];
    expect(answers.map((answer) => answer.withdrawn)).toEqual([false, true]);
  });
});

describe("세션의 관찰 훅", () => {
  test("세션·턴·도구·하위 에이전트·물음의 때를 두 에이전트에 같은 모양으로 알린다", async () => {
    const agent = new FakeAgent();
    agent.script = async (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "t1", name: "Bash", kind: "execute", status: "in_progress", rawInput: { command: "ls" } });
      fake.update(sessionID, { sessionUpdate: "tool_call_update", toolCallId: "t1", status: "completed", content: [{ type: "content", content: { type: "text", text: "a.txt" } }] });
      fake.emit({ kind: "toolCall", created: true, update: { toolCallId: "s1", name: "Agent", status: "in_progress", subagent: { type: "Explore", task: "찾기" } } });
      fake.emit({ kind: "toolCall", created: false, update: { toolCallId: "s1", status: "failed" } });
      fake.emit({ kind: "notice", severity: "warning", title: "재시도" });
      fake.emit({ kind: "compaction", id: "c1", status: "completed", summary: "요약" });
      fake.say(sessionID, "끝");
    };
    const { session: live } = session(agent);
    const seen: string[] = [];
    const hooks: SessionHooks = {
      sessionStarted: (opened) => seen.push(`sessionStarted:${opened.sessionID}`),
      sessionEnded: (exit) => seen.push(`sessionEnded:${exit.code}`),
      turnStarted: (turn) => seen.push(`turnStarted:${turn.origin}`),
      turnEnded: (turn) => seen.push(`turnEnded:${turn.stopReason ?? turn.failure}`),
      toolEnded: (tool) => seen.push(`toolEnded:${tool.name}:${tool.failed}:${tool.result ?? ""}`),
      subagentStarted: (subagent) => seen.push(`subagentStarted:${subagent.launch.type}`),
      subagentEnded: (subagent) => seen.push(`subagentEnded:${subagent.launch.task}:${subagent.failed}`),
      compaction: (compaction) => seen.push(`compaction:${compaction.status}`),
      notice: (notice) => seen.push(`notice:${notice.title}`),
      configChanged: () => {
        throw new Error("훅의 오류");
      },
    };
    const stop = observeSession(live, hooks);
    live.start();
    await live.prompt(input("해 줘"));
    await live.setConfig("model", "haiku");
    agent.exit(0);
    await live.exited;
    expect(seen).toEqual([
      "sessionStarted:fake-session-1", "turnStarted:prompt",
      "toolEnded:Bash:false:a.txt", "subagentStarted:Explore", "toolEnded:Agent:true:", "subagentEnded:찾기:true",
      "notice:재시도", "compaction:completed", "turnEnded:end_turn", "sessionEnded:0",
    ]);
    stop();
  });

  test("재생한 기록의 호출은 끝을 알리지 않는다", async () => {
    const agent = new FakeAgent();
    agent.replay = [{ sessionUpdate: "tool_call", toolCallId: "old", name: "Bash", kind: "execute", status: "completed" }];
    const { session: live } = session(agent, { open: { kind: "resume", sessionID: "past", replay: true } });
    const ended: string[] = [];
    observeSession(live, { toolEnded: (tool) => ended.push(tool.toolCallId) });
    live.start();
    await until(() => live.isReady);
    expect(ended).toEqual([]);
  });
});
