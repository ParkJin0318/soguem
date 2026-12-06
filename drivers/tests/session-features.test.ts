import { describe, expect, test } from "bun:test";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { claudeAgent } from "../claude/agent.ts";
import { AgentError, AgentUnsupported } from "../connection/errors.ts";
import type { SessionAbilities } from "../connection/connection.ts";
import type { AgentRunRequest, AgentRunResult, AgentRunner } from "../run/agent-runner.ts";
import { FEATURE_EMULATIONS, SESSION_FEATURES, TASK_OUTPUT_TAIL, branchCarry, branchPlan, featureFidelity, humanTurnPoint } from "../session/features.ts";
import { LiveSessionController, type LiveSessionControllerInit } from "../session/live-session-controller.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { newConversationItem, newConversationModel } from "../../shared/session/conversation-model.ts";
import { NO_SESSION_ABILITIES } from "../connection/connection.ts";
import { FakeAgent, until } from "./fake-agent.ts";

function controller(agent: FakeAgent, extra: Partial<LiveSessionControllerInit> = {}): LiveSessionController {
  return new LiveSessionController({
    id: "c1", claims: new SessionClaims(() => false),
    start: {
      agent: claudeAgent(),
      spec: { agent: "claude", cwd: "/tmp/repo", env: {}, executable: "/bin/claude", packs: [], mcpServers: [], additionalDirectories: [] },
      connection: agent,
    },
    ...extra,
  });
}

async function booted(live: LiveSessionController): Promise<void> {
  live.start();
  await until(() => live.snapshot.status.sessionID !== undefined && live.snapshot.status.isStarting !== true);
  await Bun.sleep(1);
}

const able = (abilities: Partial<SessionAbilities>): FakeAgent => new FakeAgent({ abilities });
const userTexts = (live: LiveSessionController): string[] => live.snapshot.items.flatMap((item) => (item.content.kind === "user" ? [item.content.text] : []));

class FakeRunner implements AgentRunner {
  readonly requests: AgentRunRequest[] = [];
  constructor(private readonly result: Partial<AgentRunResult> = { text: "런의 답" }) {}
  async run(request: AgentRunRequest): Promise<AgentRunResult> {
    this.requests.push(request);
    return { text: "", exitCode: 0, stderr: "", ...this.result };
  }
}

describe("기능의 길", () => {
  test("연결이 알린 능력은 native, 대체 길이 있으면 emulated, 어느 길도 없으면 unavailable 이다", () => {
    const none = { running: true, abilities: NO_SESSION_ABILITIES, runner: false, cli: false };
    expect(featureFidelity("sideQuestion", { ...none, abilities: { ...NO_SESSION_ABILITIES, sideQuestion: true } })).toBe("native");
    expect(featureFidelity("sideQuestion", none)).toBe("unavailable");
    expect(featureFidelity("sideQuestion", { ...none, runner: true })).toBe("emulated");
    expect(featureFidelity("branch", { ...none, running: false, abilities: { ...NO_SESSION_ABILITIES, fork: true } })).toBe("emulated");
    expect(featureFidelity("inspect", none)).toBe("unavailable");
    expect(featureFidelity("background", none)).toBe("unavailable");
    expect(featureFidelity("mcp", none)).toBe("unavailable");
    expect(featureFidelity("mcp", { ...none, cli: true })).toBe("emulated");
    for (const feature of SESSION_FEATURES) expect(feature in FEATURE_EMULATIONS).toBe(true);
  });

  test("갈래의 길 — 사람 턴이 없으면 빈 세션, 원본으로 가를 수 있으면 그 지점, 아니면 앞 대화를 글로", () => {
    const model = newConversationModel();
    expect(branchPlan(model, true)).toEqual({ kind: "empty" });
    model.items.push(
      newConversationItem({ id: "u1", content: { kind: "user", text: "첫 질문" }, messageID: "rec-1" }),
      newConversationItem({ id: "a1", content: { kind: "assistant", text: "첫 답", isStreaming: false } }),
      newConversationItem({ id: "u2", content: { kind: "user", text: "둘째 질문" } }),
    );
    expect(branchPlan(model, true)).toEqual({ kind: "native" });
    expect(branchPlan(model, true, "u2")).toEqual({ kind: "native", point: { turn: 1 } });
    expect(branchPlan(model, true, "u1")).toEqual({ kind: "empty" });
    const handoff = branchPlan(model, false, "u2");
    expect(handoff.kind).toBe("handoff");
    expect(handoff.kind === "handoff" && handoff.handoff.prompt).toContain("첫 질문");
    expect(() => branchPlan(model, true, "a1")).toThrow("가를 지점");
  });

  test("넘겨받은 앞 대화는 이 세션의 에이전트 기록이 아니다 — 제 사람 턴이 앞에 없으면 글로 넘겨주고, 갈래가 화면에 이을 몫을 가린다", () => {
    const model = newConversationModel();
    model.items.push(
      newConversationItem({ id: "c1", content: { kind: "user", text: "앞 질문" }, messageID: "old-1", carried: true }),
      newConversationItem({ id: "c2", content: { kind: "assistant", text: "앞 답", isStreaming: false }, carried: true }),
      newConversationItem({ id: "c3", content: { kind: "user", text: "앞 둘째 질문" }, carried: true }),
      newConversationItem({ id: "u1", content: { kind: "user", text: "갈아탄 뒤 첫 질문" } }),
      newConversationItem({ id: "a1", content: { kind: "assistant", text: "답", isStreaming: false } }),
      newConversationItem({ id: "u2", content: { kind: "user", text: "둘째 질문" } }),
    );
    const native = branchPlan(model, true, "u2");
    expect(native).toEqual({ kind: "native", point: { turn: 1 } });
    expect(humanTurnPoint(model, "u2")).toEqual({ turn: 1 });
    expect(branchCarry(model, native, "u2")).toMatchObject({ span: "earlier", items: [{ id: "c1" }, { id: "c2" }, { id: "c3" }] });
    expect(branchCarry(model, branchPlan(model, true))).toMatchObject({ span: "earlier", items: [{ id: "c1" }, { id: "c2" }, { id: "c3" }] });
    const first = branchPlan(model, true, "u1");
    expect(first.kind === "handoff" && first.handoff.prompt).toContain("앞 둘째 질문");
    expect(branchCarry(model, first, "u1")).toMatchObject({ span: "earlier", items: [{ id: "c1" }, { id: "c2" }, { id: "c3" }] });
    const earlier = branchPlan(model, true, "c3");
    expect(earlier.kind === "handoff" && earlier.handoff.prompt).toContain("앞 질문");
    expect(earlier.kind === "handoff" && earlier.handoff.prompt).not.toContain("앞 둘째 질문");
    expect(branchCarry(model, earlier, "c3")).toMatchObject({ span: "part", items: [{ id: "c1" }, { id: "c2" }] });
    expect(humanTurnPoint(model, "c1")).toBeUndefined();
    const whole = branchPlan(model, false);
    expect(branchCarry(model, whole)).toMatchObject({ span: "all" });
    expect(branchCarry(model, branchPlan(model, false, "u2"), "u2")).toMatchObject({ span: "part" });
  });
});

describe("곁가지 질문", () => {
  test("그 길을 가진 연결이면 그 세션에 묻고, 없으면 대화를 글로 실은 사람 없는 런에 묻는다 — 어느 길이든 답만 돌려준다", async () => {
    const native = able({ sideQuestion: true });
    const nativeRunner = new FakeRunner();
    const first = controller(native, { runner: nativeRunner });
    await booted(first);
    expect(first.fidelity("sideQuestion")).toBe("native");
    expect(await first.sideQuestion("왜?")).toBe("곁가지 답");
    expect(native.asked).toEqual(["왜?"]);
    expect(nativeRunner.requests).toEqual([]);

    const plain = new FakeAgent();
    plain.script = (fake, { sessionID }) => fake.say(sessionID, "본 대화의 답");
    const runner = new FakeRunner();
    const second = controller(plain, { runner });
    await booted(second);
    second.send("본 대화의 질문");
    await until(() => !second.snapshot.status.isTurnActive && second.snapshot.items.length >= 2);
    expect(second.fidelity("sideQuestion")).toBe("emulated");
    expect(await second.sideQuestion("왜?")).toBe("런의 답");
    const request = runner.requests[0]!;
    expect(request.plan).toMatchObject({ agent: "claude", model: "sonnet", builtinTools: [], pluginDirs: [], addDirs: [] });
    expect(request.plan.prompt).toContain("본 대화의 질문");
    expect(request.plan.prompt).toContain("<side-question>");
    expect(request).toMatchObject({ executable: "/bin/claude", cwd: "/tmp/repo" });
    expect(userTexts(second)).toEqual(["본 대화의 질문"]);
    expect(plain.asked).toEqual([]);
  });

  test("런이 실패하면 그 까닭으로 던지고, 어느 길도 없으면 받지 못한다고 던진다", async () => {
    const failing = controller(new FakeAgent(), { runner: new FakeRunner({ failure: "Not logged in" }) });
    await booted(failing);
    await expect(failing.sideQuestion("왜?")).rejects.toThrow("Not logged in");
    const none = controller(new FakeAgent());
    await booted(none);
    expect(none.fidelity("sideQuestion")).toBe("unavailable");
    await expect(none.sideQuestion("왜?")).rejects.toBeInstanceOf(AgentUnsupported);
  });
});

describe("백그라운드 작업", () => {
  const task = { id: "task-1", title: "bun run dev", state: "running" as const };

  test("멈추기 — 그 길을 가진 연결은 바로 멈추고, 없으면 에이전트에게 제 도구로 멈추라고 시킨다", async () => {
    const native = able({ stopTask: true });
    const first = controller(native);
    await booted(first);
    native.backgroundTask(task);
    await until(() => first.snapshot.background.length === 1);
    first.stopBackground("task-1");
    await until(() => native.stoppedTasks.length === 1);
    expect(native.stoppedTasks).toEqual(["task-1"]);
    expect(native.prompts).toEqual([]);

    const plain = new FakeAgent();
    let sends = 0;
    const second = controller(plain, { beforeSend: () => { sends += 1; } });
    await booted(second);
    plain.backgroundTask(task);
    await until(() => second.snapshot.background.length === 1);
    second.stopBackground("task-1");
    await until(() => plain.prompts.length === 1);
    expect(plain.prompts[0]!.text).toContain("Stop the background task you started earlier: `bun run dev` (task id task-1)");
    expect(userTexts(second)).toEqual(["백그라운드 작업을 멈춰 주십시오 · bun run dev"]);
    expect(sends).toBe(1);
    second.stopBackground("없는 작업");
    expect(plain.prompts.length).toBe(1);
  });

  test("연결이 그 작업을 모르면 에이전트에게 시키는 길로 넘어간다", async () => {
    const native = able({ stopTask: true });
    native.stopTaskError = new AgentError("not-found", "에이전트가 알린 작업이 아닙니다.");
    const live = controller(native);
    await booted(live);
    native.backgroundTask({ ...task, id: "tool:call-1" });
    await until(() => live.snapshot.background.length === 1);
    live.stopBackground("tool:call-1");
    await until(() => native.prompts.length === 1);
    expect(native.prompts[0]!.text).toContain("Stop the background task you started earlier: `bun run dev`.");
  });

  test("출력 꼬리 — 에이전트에게 묻고, 없으면 알려 준 출력 파일, 그것도 없으면 그 작업을 띄운 호출의 결과", async () => {
    const native = able({ taskOutput: true });
    native.taskOutputs = { "task-1": "에이전트가 준 출력" };
    native.taskOutputTruncated = true;
    const first = controller(native);
    await booted(first);
    native.backgroundTask(task);
    await until(() => first.snapshot.background.length === 1);
    expect(await first.backgroundOutput("task-1")).toEqual({ text: "에이전트가 준 출력", truncated: true });

    const file = join(mkdtempSync(join(tmpdir(), "soguem-task-output-")), "task.log");
    writeFileSync(file, `${"x".repeat(TASK_OUTPUT_TAIL)}꼬리`);
    const plain = new FakeAgent();
    plain.script = (fake, { sessionID }) => {
      fake.update(sessionID, { sessionUpdate: "tool_call", toolCallId: "call-2", name: "Bash", kind: "execute", status: "completed", content: [{ type: "content", content: { type: "text", text: "호출의 결과" } }] });
    };
    const second = controller(plain);
    await booted(second);
    second.send("돌려 줘");
    await until(() => !second.snapshot.status.isTurnActive && second.snapshot.items.some((item) => item.content.kind === "tool"));
    plain.backgroundTask({ ...task, outputFile: file });
    plain.backgroundTask({ id: "task-2", title: "파일 없는 작업", state: "running", toolUseID: "call-2" });
    await until(() => second.snapshot.background.length === 2);
    const tail = await second.backgroundOutput("task-1");
    expect(tail.truncated).toBe(true);
    expect(tail.text.endsWith("꼬리")).toBe(true);
    expect(await second.backgroundOutput("task-2")).toEqual({ text: "호출의 결과", truncated: false });
    expect(await second.backgroundOutput("없는 작업")).toEqual({ text: "", truncated: false });
  });

  test("뒤로 보내기는 그 길을 가진 연결만 한다 — 대체 길이 없다", async () => {
    const native = able({ background: true });
    const first = controller(native);
    await booted(first);
    await first.sendToBackground("call-1");
    await first.sendToBackground();
    expect(native.backgrounded).toEqual(["call-1", undefined]);
    const second = controller(new FakeAgent());
    await booted(second);
    expect(second.fidelity("background")).toBe("unavailable");
    await expect(second.sendToBackground("call-1")).rejects.toBeInstanceOf(AgentUnsupported);
  });
});

describe("권한의 답", () => {
  const options = [{ optionId: "ok", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Reject", kind: "reject_once" }];
  const ask = (agent: FakeAgent) => agent.request("session/request_permission", { sessionId: "fake-session-1", options, toolCall: { toolCallId: "t1", name: "Bash", rawInput: { command: "rm -rf build" } } });

  test("거부 사유 — 실을 수 있는 연결은 그 답에 싣고, 없으면 거부한 뒤 도는 턴에 바로 보낸다", async () => {
    const native = able({ denyFeedback: true });
    const first = controller(native);
    await booted(first);
    const asked = ask(native);
    await until(() => first.snapshot.pending.length === 1);
    first.respond(first.snapshot.pending[0]!.requestID, { kind: "selected", optionId: "no", feedback: "dist 만 지워 주세요" });
    await asked;
    expect(native.decisions).toEqual([{ kind: "selected", optionId: "no", feedback: "dist 만 지워 주세요" }]);
    expect(native.prompts).toEqual([]);

    const plain = new FakeAgent();
    const second = controller(plain);
    await booted(second);
    const again = ask(plain);
    await until(() => second.snapshot.pending.length === 1);
    second.respond(second.snapshot.pending[0]!.requestID, { kind: "selected", optionId: "no", feedback: "dist 만 지워 주세요" });
    await again;
    expect(plain.decisions).toEqual([{ kind: "selected", optionId: "no" }]);
    await until(() => plain.prompts.length === 1);
    expect(plain.prompts[0]!.text).toContain("dist 만 지워 주세요");
    expect(userTexts(second)).toEqual(["dist 만 지워 주세요"]);
  });
});

describe("갈래·다시 읽기·제목·모드", () => {
  test("갈래 — 원본으로 가르는 연결은 갈래를 여는 길을, 아니면 앞 대화를 글로 묶은 것을 돌려준다", async () => {
    const turn = async (agent: FakeAgent, live: LiveSessionController): Promise<void> => {
      agent.script = (fake, { sessionID }) => fake.say(sessionID, "답");
      live.send("질문");
      await until(() => !live.snapshot.status.isTurnActive && live.snapshot.items.length >= 2);
    };
    const native = new FakeAgent({ fork: true });
    const first = controller(native);
    await booted(first);
    await turn(native, first);
    expect(await first.branch()).toEqual({ kind: "native", open: { kind: "resume", sessionID: "fork-1", replay: true }, carried: { items: [], span: "earlier" } });
    expect(native.forks).toEqual([undefined]);

    const plain = new FakeAgent();
    const second = controller(plain);
    await booted(second);
    await turn(plain, second);
    const branch = await second.branch();
    expect(branch.kind).toBe("handoff");
    expect(branch.kind === "handoff" && branch.handoff.prompt).toContain("질문");
    expect(branch.kind === "handoff" && branch.carried.span).toBe("all");
    expect(branch.kind === "handoff" && branch.carried.items.map((item) => item.content.kind).slice(0, 2)).toEqual(["user", "assistant"]);
    expect(plain.forks).toEqual([]);
  });

  test("넘겨받은 앞 대화 — 띄우기 전에 싣고, 넘겨받은 것으로 표시하며, 이 세션의 대화로 세지 않는다", async () => {
    const earlier = new FakeAgent();
    const before = controller(earlier);
    await booted(before);
    earlier.script = (fake, { sessionID }) => fake.say(sessionID, "앞 답");
    before.send("앞 질문");
    await until(() => !before.snapshot.status.isTurnActive && before.snapshot.items.length >= 2);
    before.sendFrom("앱이 넣은 줄", "auto-continuation", "이어 갑니다");
    await until(() => !before.snapshot.status.isTurnActive && before.snapshot.items.filter((item) => item.content.kind === "user").length === 2);
    await before.close();
    await until(() => before.snapshot.status.exitCode !== undefined);
    const carried = before.conversation;

    const agent = new FakeAgent({ fork: true });
    const live = controller(agent);
    live.carry(carried);
    expect(live.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.kind === "ended")).toBe(false);
    expect(live.snapshot.items.every((item) => item.carried === true)).toBe(true);
    expect(userTexts(live)).toEqual(["앞 질문", "이어 갑니다"]);
    const appLine = live.snapshot.items.find((item) => item.content.kind === "user" && item.content.text === "이어 갑니다")!;
    expect(live.isAppTurn(appLine.id)).toBe(true);
    await booted(live);
    expect(live.branchPlan().kind).toBe("handoff");
    agent.script = (fake, { sessionID }) => fake.say(sessionID, "새 답");
    live.send("새 질문");
    await until(() => !live.snapshot.status.isTurnActive && userTexts(live).length === 3);
    expect(userTexts(live)).toEqual(["앞 질문", "이어 갑니다", "새 질문"]);
    expect(live.snapshot.items.filter((item) => item.carried !== true).map((item) => item.content.kind).slice(0, 2)).toEqual(["user", "assistant"]);
    const branch = await live.branch();
    expect(branch.kind === "native" && branch.carried.span).toBe("earlier");
    expect(branch.kind === "native" && branch.carried.items.length).toBe(carried.items.length - 1);
    live.carry({ items: [newConversationItem({ id: "late", content: { kind: "user", text: "늦은 줄" } })] });
    expect(userTexts(live)).not.toContain("늦은 줄");
  });

  test("넘겨받은 앞 세션의 기록 — 따로 재생해 싣는다. 세션마다 지은 id 가 겹쳐도 항목을 잃지 않는다", () => {
    const live = controller(new FakeAgent());
    const recorded = (text: string) => [
      { kind: "userText" as const, text },
      { kind: "agentText" as const, text: `${text}의 답` },
    ];
    live.carryRecorded(recorded("첫 세션"));
    live.carryRecorded(recorded("둘째 세션"));
    const items = live.snapshot.items;
    expect(items.flatMap((item) => (item.content.kind === "user" || item.content.kind === "assistant" ? [item.content.text] : [])))
      .toEqual(["첫 세션", "첫 세션의 답", "둘째 세션", "둘째 세션의 답"]);
    expect(new Set(items.map((item) => item.id)).size).toBe(items.length);
    expect(items.every((item) => item.carried === true)).toBe(true);
    expect(live.snapshot.status.isTurnActive).toBe(false);
  });

  test("다시 읽기 — 그 자리에서 읽는 연결은 결과를, 아니면 없음을 돌려준다(부르는 쪽이 다시 띄운다)", async () => {
    const native = able({ reload: true });
    const first = controller(native);
    await booted(first);
    expect(await first.reload()).toEqual({ summary: "플러그인 1개를 다시 읽었습니다" });
    const plain = new FakeAgent();
    const second = controller(plain);
    await booted(second);
    expect(await second.reload()).toBeUndefined();
    expect(plain.reloads).toBe(0);
  });

  test("제목 — 에이전트의 기록에 거는 길이 있으면 걸고, 없으면 호스트의 제목만 남는다", async () => {
    const native = able({ rename: true });
    const first = controller(native);
    await booted(first);
    expect(await first.rename("결제 리팩터링")).toBe(true);
    expect(native.renamed).toEqual(["결제 리팩터링"]);
    const second = controller(new FakeAgent());
    await booted(second);
    expect(await second.rename("결제 리팩터링")).toBe(false);
  });

  test("모드를 바꾸지 못하면 그 까닭을 안내로 남긴다", async () => {
    const agent = new FakeAgent();
    agent.configError = { configID: "mode", error: new AgentError("rejected", "에이전트가 거절했습니다.") };
    const live = controller(agent);
    await booted(live);
    live.setPermissionMode("bypassPermissions");
    await until(() => live.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.text.includes("에이전트가 거절했습니다")));
  });

  test("MCP — 떠 있는 연결이 그 자리에서 하고, 없으면 그 에이전트의 CLI 로 설정을 고친다", async () => {
    const native = able({ mcpControl: true });
    native.mcpServerStates = [{ name: "linear", status: "connected" }];
    const first = controller(native);
    await booted(first);
    expect(await first.mcpServers()).toEqual([{ name: "linear", status: "connected" }]);
    expect(first.mcpReach("disable", "linear")).toBe("live");
    expect(await first.mcpAct("disable", "linear")).toBe("live");
    expect(native.mcpActions).toEqual([{ action: "disable", server: "linear" }]);

    const plain = new FakeAgent();
    const calls: string[][] = [];
    const second = controller(plain, { cli: async (argv) => { calls.push(argv); return { exitCode: 0, stdout: "", stderr: "" }; } });
    await booted(second);
    expect(await second.mcpServers()).toBeUndefined();
    expect(second.mcpReach("disable", "linear")).toBe("none");
    expect(await second.mcpAct("disable", "linear", { liveOnly: true })).toBe("none");
    await expect(second.mcpAct("disable", "linear")).rejects.toBeInstanceOf(AgentUnsupported);
    expect(calls).toEqual([]);
  });

  test("MCP 로그인 — 연결이 연 주소를 돌려주고, 로그인이 끝나 서버가 붙을 때까지 지켜보다가 목록과 안내를 낸다", async () => {
    const native = able({ mcpControl: true });
    native.mcpServerStates = [{ name: "cloudflare", status: "needs-auth" }];
    native.mcpSignIn = { url: "https://mcp.example.com/authorize", reconnects: true };
    const live = controller(native);
    await booted(live);
    const noticed = (text: string): boolean => live.snapshot.items.some((item) => item.content.kind === "notice" && item.content.notice.text.includes(text));
    expect(live.mcpCanSignIn).toBe(true);
    expect(await live.mcpSignIn("cloudflare", { pollMs: 5, watchMs: 2_000 })).toEqual({ url: "https://mcp.example.com/authorize", reconnects: true });
    expect(native.mcpSignIns).toEqual(["cloudflare"]);
    await Bun.sleep(30);
    native.mcpServerStates = [{ name: "cloudflare", status: "pending" }];
    await Bun.sleep(30);
    expect(noticed("로그인을 마쳐")).toBe(false);
    native.mcpServerStates = [{ name: "cloudflare", status: "connected" }];
    await until(() => noticed("MCP 서버 cloudflare · 로그인을 마쳐 이 세션에 붙었습니다."));
    expect(live.snapshot.status.mcpServers).toEqual([{ name: "cloudflare", status: "connected" }]);

    native.mcpServerStates = [{ name: "cloudflare", status: "needs-auth" }];
    await live.mcpSignIn("cloudflare", { pollMs: 5, watchMs: 2_000 });
    native.mcpServerStates = [{ name: "cloudflare", status: "failed" }];
    await until(() => noticed("로그인은 마쳤지만 붙지 못했습니다"));

    native.mcpSignIn = { url: "https://claude.ai/settings/connectors", reconnects: false };
    native.mcpServerStates = [{ name: "linear", status: "needs-auth" }];
    await live.mcpSignIn("linear", { pollMs: 5, watchMs: 2_000 });
    native.mcpServerStates = [{ name: "linear", status: "connected" }];
    await Bun.sleep(40);
    expect(noticed("MCP 서버 linear")).toBe(false);

    const plain = controller(able({ mcpControl: true }));
    await booted(plain);
    expect(plain.mcpCanSignIn).toBe(false);
    await expect(plain.mcpSignIn("cloudflare")).rejects.toBeInstanceOf(AgentUnsupported);
  });

  test("MCP — 세션에 실은 앱 서버를 연결이 켜고 끄지 못하면 스위치로 끈다(관문이 그 호출을 막는다). 목록에는 꺼진 서버로 보인다", async () => {
    const off = new Set<string>();
    const reached = new Set<string>();
    const sessionServers = {
      names: ["turn"],
      enabled: (name: string) => !off.has(name),
      reached: (name: string) => reached.has(name),
      set(name: string, enabled: boolean) {
        if (name !== "turn") return false;
        if (enabled) off.delete(name);
        else off.add(name);
        return true;
      },
    };
    const native = able({ mcpControl: true });
    native.mcpServerStates = [{ name: "turn", status: "connected" }, { name: "linear", status: "connected" }];
    native.mcpFailing = "turn";
    const live = controller(native, { sessionServers });
    await booted(live);
    expect(await live.mcpAct("disable", "turn")).toBe("live");
    expect(off.has("turn")).toBe(true);
    expect(await live.mcpServers()).toEqual([{ name: "turn", status: "disabled" }, { name: "linear", status: "connected" }]);
    expect(await live.mcpAct("enable", "turn")).toBe("live");
    expect(await live.mcpServers()).toEqual([{ name: "turn", status: "connected" }, { name: "linear", status: "connected" }]);
    await expect(live.mcpAct("reconnect", "turn")).rejects.toThrow("Server not found");
    native.mcpFailing = "linear";
    await expect(live.mcpAct("disable", "linear")).rejects.toThrow("Server not found");

    native.mcpServerStates = [{ name: "linear", status: "connected" }];
    expect(await live.mcpServers()).toEqual([{ name: "linear", status: "connected" }, { name: "turn", status: "pending" }]);
    reached.add("turn");
    expect(await live.mcpServers()).toEqual([{ name: "linear", status: "connected" }, { name: "turn", status: "connected" }]);
    native.mcpFailing = "turn";
    expect(await live.mcpAct("disable", "turn")).toBe("live");
    expect(await live.mcpServers()).toEqual([{ name: "linear", status: "connected" }, { name: "turn", status: "disabled" }]);
    expect(await live.mcpAct("enable", "turn")).toBe("live");

    const second = controller(new FakeAgent(), { sessionServers });
    await booted(second);
    expect(second.mcpReach("disable", "turn")).toBe("live");
    expect(second.mcpReach("disable", "linear")).toBe("none");
    expect(await second.mcpAct("disable", "turn", { liveOnly: true })).toBe("live");
    expect(off.has("turn")).toBe(true);
  });

  test("지난 대화를 프로세스 없이 채운다 — 재생과 같은 길로 서고 세션은 띄우지 않는다", () => {
    const agent = new FakeAgent();
    const live = controller(agent);
    live.replayRecorded([
      { kind: "userText", text: "지난 질문", messageID: "rec-1" },
      { kind: "agentText", text: "지난 답" },
      { kind: "toolCall", created: true, update: { toolCallId: "t1", name: "Bash", kind: "execute", status: "in_progress" } },
    ]);
    const model = live.snapshot;
    expect(model.replaying).toBeUndefined();
    expect(model.status.isTurnActive).toBe(false);
    expect(model.items.map((item) => item.content.kind)).toEqual(["user", "assistant", "tool"]);
    expect(model.items[2]!.content.kind === "tool" && model.items[2]!.content.call.state).toBe("failed");
    expect(agent.calls).toEqual([]);
  });
});
