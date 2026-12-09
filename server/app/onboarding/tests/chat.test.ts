import { describe, expect, test } from "bun:test";
import { GateHooks, McpHttpEndpoints, type AgentSessionSpec, type SessionListener } from "../../../../drivers/index.ts";
import type { AgentKind } from "../../../../shared/session/agent-protocol.ts";
import { FakeAgent, until, type FakeAgentInit } from "../../../../drivers/tests/fake-agent.ts";
import { TEST_MCP_BASE, callHttpTool } from "../../../../drivers/tests/mcp-call.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { ONBOARDING_CATALOG_ID } from "../../../../shared/onboarding/catalog.ts";
import type { OnboardingChatStreamEvent, OnboardingChatValue } from "../../../../shared/protocol/onboarding.ts";
import type { SettingsSuggestValue } from "../../../../shared/protocol/app.ts";
import type { JSONObject } from "../../../../shared/session/json-value.ts";
import { SESSION_GATE_ENV } from "../../../../tools/src/app/protocol.ts";
import { setLocale } from "../../../../shared/i18n.ts";
import { ONBOARDING_MCP_SERVER, OnboardingChat, secretLike } from "../chat.ts";
import { OnboardingDraft, type DraftSuggestions } from "../draft.ts";
import type { OnboardingScan } from "../scan.ts";

const NO_SUGGEST: SettingsSuggestValue = { skills: [], claudeExecutable: [], agyExecutable: [] };

function suggestions(patch: Partial<SettingsSuggestValue> = {}): DraftSuggestions {
  return {
    suggest: async () => ({ ...NO_SUGGEST, ...patch }),
  };
}

const SCAN: OnboardingScan = {
  claude: "/bin/claude", agy: null, soguemRepo: "/repo/soguem",
  machine: [{ label: "baguette", ok: true, detail: "/opt/homebrew/bin/baguette" }],
};

interface Launched {
  agent: FakeAgent;
  spec: AgentSessionSpec;
  open: { resolve: (stop: string) => void; reject: (error: Error) => void }[];
  startedBy?: string;
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

function setup(options: {
  agent?: FakeAgentInit; launch?: "missing"; model?: string; observe?: SessionListener; runWith?: AgentKind;
  installed?: readonly AgentKind[];
} = {}) {
  McpHttpEndpoints.shared.configure(() => TEST_MCP_BASE);
  const launched: Launched[] = [];
  const published: OnboardingChatValue[] = [];
  const streamed: OnboardingChatStreamEvent[] = [];
  const draft = new OnboardingDraft(newIntegrationSettings({ modules: [], soguemRepoPath: "/repo/soguem" }), suggestions(), () => chat.refresh(), () => true);
  const chat: OnboardingChat = new OnboardingChat({
    draft,
    scan: async () => SCAN,
    readiness: () => [],
    launch: async (agent) => (options.launch === "missing" || (options.installed !== undefined && !options.installed.includes(agent))
      ? { problem: `${agent} 를 찾지 못했습니다.`, missing: true }
      : { executable: `/bin/${agent}`, environment: { PATH: "/bin" } }),
    publish: (value) => published.push(value),
    emit: (value) => streamed.push(value),
    connection: (spec) => {
      const agent = new FakeAgent({ spec, ...options.agent });
      const entry: Launched = { agent, spec, open: [] };
      agent.script = () => new Promise<string>((resolve, reject) => entry.open.push({ resolve, reject }));
      const start = agent.start.bind(agent);
      agent.start = (events) => {
        entry.startedBy = (new Error().stack ?? "").split("\n")[2]?.trim() ?? "";
        return start(events);
      };
      launched.push(entry);
      return agent;
    },
    ...(options.model !== undefined ? { model: options.model } : {}),
    ...(options.observe !== undefined ? { observe: options.observe } : {}),
    ...(options.runWith !== undefined ? { agent: options.runWith } : {}),
    now: () => new Date("2026-11-10T03:00:00.123Z"),
  });
  const session = () => launched.at(-1)!;
  const agent = () => session().agent;
  const sessionID = () => agent().sessionID;
  const last = () => published.at(-1)!;
  const turns = () => agent().prompts.map((prompt) => prompt.text);
  const server = () => session().spec.mcpServers.find((entry) => entry.name === ONBOARDING_MCP_SERVER);
  const render = (messages: unknown[]) => callHttpTool(server(), "render", { messages });
  const finish = async (stop = "end_turn") => {
    await until(() => session().open.length > 0);
    session().open.shift()!.resolve(stop);
    await tick();
    await tick();
  };
  const failTurn = async (message: string) => {
    await until(() => session().open.length > 0);
    session().open.shift()!.reject(new Error(message));
    await tick();
    await tick();
  };
  const say = (text: string) => agent().say(sessionID(), text);
  return { chat, draft, launched, published, streamed, session, agent, sessionID, last, turns, server, render, finish, failTurn, say };
}

const workSurface = (surfaceId = "work") => [
  { createSurface: { surfaceId, catalogId: ONBOARDING_CATALOG_ID } },
  { updateComponents: { surfaceId, components: [
    { id: "root", component: "Column", children: ["pick", "next"] },
    { id: "pick", component: "ChoicePicker", selection: "multiple", value: { path: "/work" }, options: [{ value: "review", label: "코드·PR 리뷰" }] },
    { id: "next", component: "Button", label: "다음", action: { event: { name: "answer", context: { work: { path: "/work" } } } } },
  ] } },
];

const moduleSurface = [
  { createSurface: { surfaceId: "modules", catalogId: ONBOARDING_CATALOG_ID } },
  { updateDataModel: { surfaceId: "modules", path: "/modules", value: ["sessions", "calendar"] } },
  { updateComponents: { surfaceId: "modules", components: [
    { id: "root", component: "Column", children: ["picker", "ics", "next"] },
    { id: "picker", component: "ModulePicker", value: { path: "/modules" }, reasons: { calendar: "ICS 주소를 받아 두었음" } },
    { id: "ics", component: "SecretField", field: "calendarICSURL", value: { path: "/ics" } },
    { id: "next", component: "Button", label: "이대로 갑니다", action: { event: { name: "modules_done", context: { modules: { path: "/modules" }, ics: { path: "/ics" } } } } },
  ] } },
];

describe("쓸 수 있는가", () => {
  test("모델 턴 없이 세션 하나를 열어 보고 닫는다 — 사람의 설정·내장 도구는 싣지 않는다", async () => {
    const { chat, launched, last } = setup();
    await chat.checkAvailability();
    expect(last().availability).toEqual({ state: "ready", account: "로그인됨", agent: "Claude Code" });
    const probe = launched[0]!;
    expect(probe.agent.prompts).toEqual([]);
    expect(probe.agent.opens.map((entry) => entry.kind)).toEqual(["new"]);
    expect(probe.spec).toMatchObject({ isolated: true, noBuiltinTools: true });
    expect(probe.agent.calls).toEqual(["open", "close"]);
    await until(() => !probe.agent.isRunning);
  });

  test("로그인 표시는 낼 때의 언어로 쓴다 — 확인한 뒤 첫 설정에서 언어를 바꿔도 앞 언어로 남지 않는다", async () => {
    const { chat, last } = setup();
    await chat.checkAvailability();
    expect(last().availability).toMatchObject({ state: "ready", account: "로그인됨" });
    setLocale("en");
    try {
      chat.refresh();
      expect(last().availability).toMatchObject({ state: "ready", account: "Signed in" });
    } finally {
      setLocale("ko");
    }
  });

  test("로그인이 없거나 에이전트가 하나도 없으면 까닭을 낸다", async () => {
    const out = setup({ agent: { newSessionError: { code: -32000, message: "Authentication required" } } });
    await out.chat.checkAvailability();
    expect(out.last().availability).toMatchObject({ state: "unavailable" });
    expect((out.last().availability as { reason: string }).reason).toContain("로그인");
    const missing = setup({ launch: "missing" });
    await missing.chat.checkAvailability();
    expect(missing.last().availability).toEqual({ state: "unavailable", reason: "Claude Code 나 Antigravity 를 찾지 못했습니다. 하나를 설치하고 로그인하면 대화로 설정할 수 있습니다." });
    expect(missing.launched).toEqual([]);
    await expect(missing.chat.start()).rejects.toThrow("양식");
  });

  test("다른 오류면 띄우지 못한 까닭을 낸다 — 깔려 있는 에이전트의 까닭만", async () => {
    const out = setup({ agent: { newSessionError: { code: -32603, message: "boom" } }, installed: ["claude"] });
    await out.chat.checkAvailability();
    expect(out.last().availability).toEqual({ state: "unavailable", reason: "Claude Code 를 띄우지 못했습니다: boom" });
    const both = setup({ agent: { newSessionError: { code: -32603, message: "boom" } } });
    await both.chat.checkAvailability();
    expect(both.last().availability).toEqual({ state: "unavailable", reason: "Claude Code 를 띄우지 못했습니다: boom Antigravity 를 띄우지 못했습니다: boom" });
  });
});

describe("에이전트 고르기", () => {
  test("로그인돼 있는 첫 에이전트가 대화를 돌린다 — 앞의 에이전트가 없으면 다음 것이다", async () => {
    const { chat, session, last, say, finish } = setup({ installed: ["agy"] });
    await chat.checkAvailability();
    expect(last().availability).toEqual({ state: "ready", account: "로그인됨", agent: "Antigravity" });
    await chat.start();
    await tick();
    const { spec } = session();
    expect(spec).toMatchObject({ agent: "agy", executable: "/bin/agy", isolated: true, noBuiltinTools: true });
    expect(spec.thinkingOff).toBeUndefined();
    expect(spec.gateCommand).toBeDefined();
    expect(spec.gate?.({ toolName: "Bash", input: { command: "ls" } })).toMatchObject({ kind: "deny" });
    say("무엇을 하시는지 여쭙니다");
    await finish();
    expect(last().items.map((item) => (item.kind === "agent" ? item.text : item.kind))).toEqual(["무엇을 하시는지 여쭙니다"]);
  });

  test("둘 다 있으면 앞의 에이전트다 — 뒤의 것은 열어 보지 않는다", async () => {
    const { chat, session, launched } = setup();
    await chat.checkAvailability();
    expect(launched.map((entry) => entry.spec.agent)).toEqual(["claude"]);
    await chat.start();
    await tick();
    expect(session().spec).toMatchObject({ agent: "claude", isolated: true, noBuiltinTools: true, thinkingOff: true });
  });

  test("하나로 못 박으면 그 에이전트만 본다", async () => {
    const { chat, launched, last } = setup({ runWith: "agy", installed: ["claude"] });
    await chat.checkAvailability();
    expect(last().availability).toEqual({ state: "unavailable", reason: "agy 를 찾지 못했습니다." });
    expect(launched).toEqual([]);
    await expect(chat.start()).rejects.toThrow("대화로 설정할 수 없습니다");
  });
});

describe("대화", () => {
  async function opened(options: Parameters<typeof setup>[0] = {}) {
    const out = setup(options);
    await out.chat.checkAvailability();
    await out.chat.start();
    await tick();
    return out;
  }

  test("온보딩의 두 기동(쓸 수 있는가·대화)도 세션의 코어가 띄운다 — 연결을 띄운 자리가 그 한 곳이다", async () => {
    const { launched } = await opened();
    expect(launched).toHaveLength(2);
    for (const entry of launched) expect(entry.startedBy).toMatch(/\blaunch\b.*session\/agent-session\.ts/);
  });

  test("사람의 설정을 싣지 않고 첫 턴에 이 맥의 점검을 싣는다", async () => {
    const { session, agent, sessionID, turns } = await opened();
    const { spec } = session();
    expect(spec).toMatchObject({ agent: "claude", isolated: true, noBuiltinTools: true, thinkingOff: true });
    expect(spec.env.ENABLE_CLAUDEAI_MCP_SERVERS).toBe("false");
    expect(spec.systemPromptAppend).toContain(ONBOARDING_CATALOG_ID);
    expect(spec.mcpServers).toEqual([{ name: ONBOARDING_MCP_SERVER, url: expect.stringContaining(TEST_MCP_BASE), headers: expect.any(Array) }]);
    expect(spec.gate?.({ toolName: "Bash", input: { command: "ls" } })).toMatchObject({ kind: "deny" });
    expect(agent().spec).toBe(spec);
    expect(turns()[0]).toContain("/opt/homebrew/bin/baguette");

    const options = [{ optionId: "ok", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Reject", kind: "reject_once" }];
    const ask = (name: string) => agent().request("session/request_permission", { sessionId: sessionID(), toolCall: { toolCallId: name, name, rawInput: {} }, options });
    expect(await ask("mcp__onboarding__render")).toEqual({ outcome: { outcome: "selected", optionId: "ok" } });
    expect(await ask("mcp_onboarding_inspect")).toEqual({ outcome: { outcome: "selected", optionId: "ok" } });
    expect(await ask("Bash")).toEqual({ outcome: { outcome: "selected", optionId: "no" } });
    const key = spec.env[SESSION_GATE_ENV]!;
    expect(GateHooks.shared.answer(key, "claude", { tool_name: "Bash", tool_input: { command: "ls" } })).toMatchObject({ hookSpecificOutput: { permissionDecision: "deny" } });
    expect(GateHooks.shared.answer(key, "claude", { tool_name: "mcp__onboarding__render", tool_input: {} })).toEqual({});
  });

  test("모델은 Sonnet 이 아니면 고른 모델로 바꾼다", async () => {
    expect((await opened()).agent().configChanges).toEqual([]);
    const other = await opened({ model: "haiku" });
    expect(other.agent().configChanges).toEqual([{ configId: "model", value: "haiku" }]);
  });

  test("이 맥 다시 보기는 초안과 남은 것을 돌려준다", async () => {
    const { server } = await opened();
    const inspected = await callHttpTool(server(), "inspect", {});
    expect(inspected.isError).toBe(false);
    expect(JSON.parse(inspected.text)).toMatchObject({ scan: { soguemRepo: "/repo/soguem" }, remaining: expect.any(Array) });
  });

  test("받은 화면만 항목이 되고 틀린 화면은 고칠 말을 돌려준다", async () => {
    const { render, last } = await opened();
    const bad = await render([{ createSurface: { surfaceId: "x", catalogId: "other" } }]);
    expect(bad.isError).toBe(true);
    expect(bad.text).toContain(`catalogId 는 "${ONBOARDING_CATALOG_ID}"`);
    expect(last().items.filter((item) => item.kind === "surface")).toHaveLength(0);
    const good = await render(workSurface());
    expect(good.isError).toBe(false);
    expect(last().items.at(-1)).toMatchObject({ kind: "surface", state: "open" });
    expect(last().status).toBe("thinking");
  });

  test("새 화면이 열리면 답하지 않은 앞 화면은 닫힌다", async () => {
    const { render, last } = await opened();
    await render(workSurface("one"));
    await render(workSurface("two"));
    const surfaces = last().items.filter((item) => item.kind === "surface");
    expect(surfaces.map((item) => item.kind === "surface" && item.state)).toEqual(["closed", "open"]);
  });

  test("단추를 눌러야 초안이 바뀌고 비밀은 에이전트에게 가지 않는다", async () => {
    const { chat, draft, render, last, finish, turns } = await opened();
    await render(moduleSurface);
    await finish();
    expect(draft.draft.modules).toEqual(["sessions", "meetings", "wiki"]);
    const ics = "https://calendar.google.com/calendar/ical/me/private-abc123/basic.ics";
    await chat.action({ surfaceId: "modules", componentId: "next", dataModel: { modules: ["sessions", "calendar"], ics } });
    await tick();
    expect(draft.draft.modules).toEqual(["sessions", "calendar"]);
    expect(draft.draft.calendarICSURL).toBe(ics);
    const items = last().items;
    expect(items.find((item) => item.kind === "surface")).toMatchObject({ state: "answered" });
    expect(items.at(-1)).toMatchObject({ kind: "action", label: "이대로 갑니다" });
    const turn = turns().at(-1)!;
    expect(turn).toContain('"name":"modules_done"');
    expect(turn).toContain("켤 기능: 세션, 캘린더");
    expect(turn).not.toContain("private-abc123");
    await expect(chat.action({ surfaceId: "modules", componentId: "next", dataModel: {} })).rejects.toThrow("이미 답했거나");
  });

  test("답한 화면은 고치지 못한다", async () => {
    const { chat, render, finish } = await opened();
    await render(workSurface());
    await finish();
    await chat.action({ surfaceId: "work", componentId: "next", dataModel: { work: ["review"] } });
    const result = await render([{ updateDataModel: { surfaceId: "work", path: "/work", value: [] } }]);
    expect(result.isError).toBe(true);
    expect(result.text).toContain("이미 답했거나 닫혔습니다");
  });

  test("화면 뒤에 쓴 말은 그 턴의 화면 앞에 서고 앞의 말에 이어진다", async () => {
    const { render, last, say, finish } = await opened();
    say("먼저 하는 일을 골라 주십시오.");
    await tick();
    await render(workSurface());
    say("\n\n고른 뒤 [다음]을 눌러 주십시오.");
    await finish();
    expect(last().items.map((item) => (item.kind === "agent" ? item.text : item.kind))).toEqual(["먼저 하는 일을 골라 주십시오.\n\n고른 뒤 [다음]을 눌러 주십시오.", "surface"]);
  });

  test("도구 호출을 사이에 둔 두 말은 문단을 나눠 잇는다 — 앞 말의 마침표에 뒤 말이 붙지 않는다", async () => {
    const { render, last, say, agent, finish } = await opened();
    say("먼저 하는 일을 골라 주십시오.");
    await tick();
    agent().emit({ kind: "toolCall", created: true, update: { toolCallId: "r1", name: "mcp__onboarding__render", status: "in_progress", rawInput: {} } });
    await render(workSurface());
    say("고른 뒤 [다음]을 눌러 주십시오.");
    await finish();
    expect(last().items.map((item) => (item.kind === "agent" ? item.text : item.kind))).toEqual(["먼저 하는 일을 골라 주십시오.\n\n고른 뒤 [다음]을 눌러 주십시오.", "surface"]);
  });

  test("도는 턴 사이에 누른 단추는 줄을 섰다가 턴이 끝나면 간다", async () => {
    const { chat, render, last, finish, turns } = await opened();
    await render(workSurface());
    await chat.action({ surfaceId: "work", componentId: "next", dataModel: { work: ["review"] } });
    await tick();
    expect(turns()).toHaveLength(1);
    await finish();
    expect(turns()).toHaveLength(2);
    expect(turns()[1]).toContain('"name":"answer"');
    expect(last().status).toBe("thinking");
    await finish();
    expect(last().status).toBe("waiting");
  });

  test("토큰처럼 생긴 글은 보내지 않는다", async () => {
    const { chat, last, finish, turns } = await opened();
    await finish();
    expect(secretLike("ATATT3xFfGF0aaaaaaaaaaaaaaaaaaaaaaaaaaaa")).toBe(true);
    expect(() => chat.send("토큰은 ATATT3xFfGF0aaaaaaaaaaaaaaaaaaaaaaaaaaaa 입니다")).toThrow("보내지 않습니다");
    chat.send("회의록 정리를 주로 합니다");
    await tick();
    expect(turns().at(-1)).toBe("회의록 정리를 주로 합니다");
    expect(last().items.at(-1)).toMatchObject({ kind: "human", text: "회의록 정리를 주로 합니다" });
    expect(last().status).toBe("thinking");
  });

  test("흘러오는 글과 화면을 사건으로 보내고 다 오면 거둔다", async () => {
    const { agent, sessionID, say, streamed, last, finish } = await opened();
    say("무슨 일을");
    const [create, components] = workSurface();
    const partial = [create, { updateComponents: { ...components!.updateComponents!, components: components!.updateComponents!.components.slice(0, 2) } }];
    agent().update(sessionID(), { sessionUpdate: "tool_call", toolCallId: "t1", name: "mcp__onboarding__render", status: "pending", rawInput: JSON.parse(JSON.stringify({ messages: partial })) });
    await new Promise((resolve) => setTimeout(resolve, 80));
    const preview = streamed.at(-1)!;
    expect(preview.text?.text).toBe("무슨 일을");
    expect(preview.surface?.id).toBe("t1");
    expect(Object.keys(preview.surface!.surface.components)).toContain("pick");
    expect(Object.keys(preview.surface!.surface.components)).not.toContain("next");
    say(" 하십니까?");
    await finish();
    expect(last().items.at(-1)).toMatchObject({ kind: "agent", text: "무슨 일을 하십니까?" });
    expect(streamed.at(-1)).toEqual({});
    expect(last().status).toBe("waiting");
  });

  test("거절로 끝난 턴은 실패다", async () => {
    const { last, finish } = await opened();
    await finish("refusal");
    expect(last()).toMatchObject({ status: "failed", failure: "응답하지 못했습니다." });
  });

  test("실패하면 까닭을 남기고 다시 열면 새 대화다", async () => {
    const { chat, last, launched, render, failTurn } = await opened();
    await render(workSurface());
    await failTurn("API 오류");
    expect(last().status).toBe("failed");
    expect(last().failure).toBe("API 오류");
    expect(() => chat.send("다시")).toThrow("다시 시도");
    const first = launched.at(-1)!;
    await chat.start();
    expect(launched.length).toBe(3);
    await until(() => !first.agent.isRunning);
    expect(last().items.at(-1)).toMatchObject({ kind: "notice", text: "대화를 새로 엽니다." });
    expect(last().items[0]).toMatchObject({ kind: "surface", state: "closed" });
    expect((await render(workSurface())).isError).toBe(false);
    expect((await callHttpTool(first.spec.mcpServers[0], "inspect", {}).catch((error: Error) => error.message))).toContain("오류");
  });

  test("에이전트가 나가면 실패로 남는다", async () => {
    const { agent, last } = await opened();
    agent().exit(1, "fatal: 끊겼습니다");
    await until(() => last().status === "failed");
    expect(last().failure).toBe("대화가 끝났습니다: fatal: 끊겼습니다");
  });

  test("겹쳐 열어도 대화는 하나다 — 환영 화면이 미리 열고 대화 화면이 또 부른다", async () => {
    const { chat, launched } = setup();
    await chat.checkAvailability();
    await Promise.all([chat.start(), chat.start()]);
    await chat.start();
    expect(launched.length).toBe(2);
  });

  test("첫 턴과 단추 턴 끝에 남은 것을 싣는다", async () => {
    const out = await opened();
    const kickoff = out.turns()[0]!;
    expect(kickoff).toContain("남은 것\n- 칸 claudeExecutable(claude 경로 · 쓰는 기능 세션·미팅 · PathField): claude — 이름만 적으면");
    expect(kickoff).toContain("- 칸 vaultPath(vault 폴더 · 쓰는 기능 위키 · PathField): 비워 두면 /repo/soguem/llm-wiki 를 씁니다");
    await out.render(moduleSurface);
    await out.finish();
    await out.chat.action({ surfaceId: "modules", componentId: "next", dataModel: { modules: ["sessions", "calendar"] } });
    await tick();
    const turn = out.turns().at(-1)!;
    expect(turn).toContain("- 칸 calendarICSURL(캘린더 ICS 주소 · 쓰는 기능 캘린더 · SecretField): 비어 있음");
    expect(turn).not.toContain("- 칸 vaultPath");
  });

  test("에이전트가 미리 채우지 않은 칸은 지금 초안의 값으로 채운다 — 비밀 칸은 비운다", async () => {
    const { render, last } = await opened();
    const bare = moduleSurface.filter((message) => !("updateDataModel" in message));
    expect((await render(bare)).isError).toBe(false);
    const item = last().items.at(-1)!;
    expect(item.kind === "surface" && item.surface.dataModel).toEqual({ modules: ["sessions", "meetings", "wiki"] });
    expect((await render([{ updateDataModel: { surfaceId: "modules", path: "/modules", value: ["sessions"] } }])).isError).toBe(false);
  });

  test("단계는 마지막 화면이 정한다", async () => {
    const { render, last } = await opened();
    expect(last().progress.steps.find((step) => step.state === "current")?.id).toBe("work");
    await render(workSurface());
    await render(moduleSurface);
    expect(last().progress.steps.map((step) => step.state)).toEqual(["done", "done", "current", "todo", "todo"]);
  });

  test("멈추기는 도는 턴을 끊는다", async () => {
    const { chat, agent } = await opened();
    await chat.stop();
    await tick();
    expect(agent().cancelled).toBe(1);
  });

  test("곁에서 듣는 쪽은 세션의 사건을 그대로 받는다 — 평가가 연결을 따로 짓지 않고 갱신과 턴의 끝을 센다", async () => {
    const seen: string[] = [];
    let turns = 0;
    const { say, finish, last } = await opened({
      observe: (event) => {
        if (event.kind === "update" && event.update.kind === "agentText") seen.push(event.update.text);
        else if (event.kind === "turnEnded") turns += 1;
      },
    });
    say("무엇을 하시는지 여쭙니다");
    await finish();
    expect(seen).toEqual(["무엇을 하시는지 여쭙니다"]);
    expect(turns).toBe(1);
    expect(last().items.map((item) => (item.kind === "agent" ? item.text : item.kind))).toEqual(["무엇을 하시는지 여쭙니다"]);
  });
});

describe("초안", () => {
  test("권하는 값은 빈 칸에 한 번만 채운다", async () => {
    const draft = new OnboardingDraft(
      newIntegrationSettings({ claudeExecutable: "claude" }),
      suggestions({ claudeExecutable: [{ value: "/Users/dev/.local/bin/claude", recommended: true }] }),
      () => undefined,
    );
    await draft.start();
    expect(draft.draft.claudeExecutable).toBe("/Users/dev/.local/bin/claude");
    draft.patch({ claudeExecutable: "" });
    await tick();
    expect(draft.draft.claudeExecutable).toBe("");
  });
});
