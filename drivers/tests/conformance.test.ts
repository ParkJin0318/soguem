import { describe, expect, test } from "bun:test";
import { SESSION_MODE, type AgentKind, type PermissionRequest } from "../../shared/session/agent-protocol.ts";
import type { JSONObject } from "../../shared/session/json-value.ts";
import type { AgentDefinition, AgentSessionSpec } from "../agents/agent.ts";
import { agyAgent } from "../agy/agent.ts";
import { AgyConnection } from "../agy/connection.ts";
import { claudeAgent } from "../claude/agent.ts";
import { localAgent } from "../local/agent.ts";
import { LocalModelServers } from "../local/server.ts";
import type { AgentConnection } from "../connection/connection.ts";
import { AgentSession } from "../session/agent-session.ts";
import { observeSession } from "../session/hooks.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { FakeAgy } from "./fake-agy.ts";
import { until } from "./fake-agent.ts";
import { FakeClaude, streamText, streamTool, toolResult } from "./fake-claude.ts";
import { FakeOpenAI } from "./fake-openai.ts";
import { ToolPresentation } from "../../shared/session/tool-presentation.ts";

type Step =
  | { kind: "say"; text: string }
  | { kind: "shell"; id: string; command: string; result: string; ask?: boolean }
  | { kind: "subagent"; id: string; type: string; task: string };

interface Rig {
  agent: AgentKind;
  definition: AgentDefinition;
  connection?: AgentConnection;
  script(steps: Step[]): void;
}

const spec = (agent: AgentKind): AgentSessionSpec =>
  ({ agent, cwd: "/tmp/repo", env: { HOME: "/tmp/no-home" }, executable: `/bin/${agent}`, packs: [], mcpServers: [], additionalDirectories: [] });

function claudeRig(): Rig {
  const fake = new FakeClaude();
  const definition = claudeAgent();
  return {
    agent: "claude", definition, connection: definition.connect(spec("claude"), { kind: "new" }, fake),
    script(steps) {
      fake.script = async (claude) => {
        for (const [index, step] of steps.entries()) {
          if (step.kind === "say") streamText(claude, `msg_${index}`, step.text);
          else if (step.kind === "shell") {
            streamTool(claude, `msg_${index}`, step.id, "Bash", { command: step.command });
            if (step.ask === true) await claude.ask({ subtype: "can_use_tool", tool_name: "Bash", tool_use_id: step.id, input: { command: step.command } });
            toolResult(claude, step.id, step.result);
          } else {
            claude.emit({
              type: "assistant", parent_tool_use_id: null,
              message: { id: `msg_${index}`, content: [{ type: "tool_use", id: step.id, name: "Agent", input: { subagent_type: step.type, description: step.task, prompt: step.task } }] },
            });
            toolResult(claude, step.id, "끝");
          }
        }
        claude.result();
      };
    },
  };
}

function agyRig(): Rig {
  const fake = new FakeAgy({ modes: { current: "default", ids: ["default", "accept-edits", "auto", "plan"] } });
  const definition = agyAgent({ workspace: "/tmp/soguem-conformance-agy" });
  const options = [{ optionId: "allow", name: "Allow", kind: "allow_once" }, { optionId: "deny", name: "Deny", kind: "reject_once" }];
  return {
    agent: "agy", definition,
    connection: new AgyConnection({
      spec: spec("agy"), open: { kind: "new" }, command: { argv: ["/bin/agy", "acp"], cwd: "/tmp/repo", env: {} }, sessionParams: {},
      subagentSessions: () => [], transport: fake,
    }),
    script(steps) {
      fake.script = async (wire, { sessionID }) => {
        for (const step of steps) {
          if (step.kind === "say") wire.say(sessionID, step.text);
          else if (step.kind === "shell") {
            const call: JSONObject = { toolCallId: step.id, name: "run_command", kind: "execute", rawInput: { CommandLine: step.command } };
            wire.update(sessionID, { sessionUpdate: "tool_call", status: "in_progress", ...call });
            if (step.ask === true) await wire.request("session/request_permission", { sessionId: sessionID, options, toolCall: call });
            wire.update(sessionID, { sessionUpdate: "tool_call_update", toolCallId: step.id, status: "completed", content: [{ type: "content", content: { type: "text", text: step.result } }] });
          } else {
            wire.update(sessionID, { sessionUpdate: "tool_call", toolCallId: step.id, name: "invoke_subagent", kind: "other", status: "in_progress", rawInput: { TypeName: step.type, Role: step.task, Prompt: step.task } });
            wire.update(sessionID, { sessionUpdate: "tool_call_update", toolCallId: step.id, status: "completed" });
          }
        }
      };
    },
  };
}

function localRig(): Rig {
  const fake = new FakeOpenAI();
  const definition = localAgent({ dataDirectory: "/tmp/soguem-conformance-local", endpoint: () => fake.base, fetcher: fake.fetcher, servers: new LocalModelServers() });
  return {
    agent: "local", definition,
    script(steps) {
      if (steps.some((step) => step.kind !== "say")) throw new Error("로컬 드라이버는 도구를 정말로 실행하므로 이 대본은 local-connection.test.ts 에서 본다");
      fake.turns = [{ text: steps.map((step) => (step.kind === "say" ? step.text : "")).join("") }];
    },
  };
}

const RIGS: readonly (() => Rig)[] = [claudeRig, agyRig, localRig];

async function trace(rig: Rig, steps: Step[], decide: (request: PermissionRequest) => "allow" | "reject" = () => "allow"): Promise<{ lines: string[]; text: string; stopReason: string }> {
  const session = new AgentSession({
    id: `conformance-${rig.agent}`, agent: rig.definition, spec: spec(rig.agent), claims: new SessionClaims(() => false),
    ...(rig.connection !== undefined ? { connection: rig.connection } : {}),
  });
  const lines: string[] = [];
  let text = "";
  session.listen((event) => {
    if (event.kind === "update" && event.update.kind === "agentText" && event.update.parentToolUseID === undefined) text += event.update.text;
    if (event.kind === "update" && event.update.kind === "toolCall" && event.update.update.rawInput !== undefined) {
      const shown = ToolPresentation.command(event.update.update.rawInput, event.update.update.facts);
      if (shown !== undefined && !lines.includes(`shown:${shown}`)) lines.push(`shown:${shown}`);
    }
    if (event.kind === "permission") {
      const { request, requestID } = event;
      expect(ToolPresentation.command(request.input, request.facts)).toBe(rig.definition.gate.command(request.input));
      lines.push(`asked:${request.kind}:${rig.definition.gate.command(request.input)}:${request.options.map((option) => option.kind).sort().join("+")}`);
      const want = decide(request) === "allow" ? "allow_once" : "reject_once";
      session.respond(requestID, { kind: "selected", optionId: request.options.find((option) => option.kind === want)!.optionId });
    }
  });
  observeSession(session, {
    sessionStarted: () => lines.push("sessionStarted"),
    turnStarted: (turn) => lines.push(`turnStarted:${turn.origin}`),
    turnEnded: (turn) => lines.push(`turnEnded:${turn.stopReason ?? turn.failure}`),
    toolEnded: (tool) => lines.push(`toolEnded:${tool.kind}:${tool.failed}:${tool.result ?? ""}`),
    subagentStarted: (subagent) => lines.push(`subagentStarted:${subagent.launch.type}:${subagent.launch.task}`),
    subagentEnded: (subagent) => lines.push(`subagentEnded:${subagent.failed}`),
    answered: (answer) => lines.push(`answered:${answer.kind}:${answer.withdrawn}`),
  });
  rig.script(steps);
  session.start();
  const result = await session.prompt({ text: "해 줘", images: [], files: [] });
  await until(() => !session.turnActive);
  session.terminateNow();
  return { lines, text, stopReason: result.stopReason };
}

async function both(steps: Step[]): Promise<{ claude: Awaited<ReturnType<typeof trace>>; agy: Awaited<ReturnType<typeof trace>> }> {
  const [claude, agy] = await Promise.all([trace(claudeRig(), steps), trace(agyRig(), steps)]);
  return { claude, agy };
}

describe("적합성 — 드라이버들이 같은 면을 낸다", () => {
  test("글로만 답하는 턴", async () => {
    const steps: Step[] = [{ kind: "say", text: "안녕" }, { kind: "say", text: "하세요" }];
    const { claude, agy } = await both(steps);
    expect(claude).toEqual({ lines: ["sessionStarted", "turnStarted:prompt", "turnEnded:end_turn"], text: "안녕하세요", stopReason: "end_turn" });
    expect(agy).toEqual(claude);
    expect(await trace(localRig(), steps)).toEqual(claude);
  });

  test("권한을 묻는 셸 명령 — 묻는 모양과 답, 도구의 끝이 같다", async () => {
    const steps: Step[] = [{ kind: "shell", id: "call-1", command: "npm test", result: "3 passed", ask: true }, { kind: "say", text: "통과했습니다" }];
    const { claude, agy } = await both(steps);
    expect(claude.lines).toEqual([
      "sessionStarted", "turnStarted:prompt", "shown:npm test",
      "asked:execute:npm test:allow_once+reject_once", "answered:permission:false",
      "toolEnded:execute:false:3 passed", "turnEnded:end_turn",
    ]);
    expect(agy.lines).toEqual(claude.lines);
    expect(agy.text).toBe(claude.text);
  });

  test("하위 에이전트를 띄우는 호출 — 도구의 이름이 달라도 같은 표식으로 선다", async () => {
    const steps: Step[] = [{ kind: "subagent", id: "call-2", type: "Explore", task: "정렬이 정해지는 곳 찾기" }, { kind: "say", text: "찾았습니다" }];
    const { claude, agy } = await both(steps);
    expect(claude.lines.filter((line) => line.startsWith("subagent"))).toEqual(["subagentStarted:Explore:정렬이 정해지는 곳 찾기", "subagentEnded:false"]);
    expect(agy.lines.filter((line) => line.startsWith("subagent"))).toEqual(claude.lines.filter((line) => line.startsWith("subagent")));
  });

  test("모드의 어휘 — 같은 뜻의 모드는 같은 id 로 서고 같은 id 로 바꾼다", async () => {
    for (const make of RIGS) {
      const rig = make();
      const session = new AgentSession({
        id: `modes-${rig.agent}`, agent: rig.definition, spec: spec(rig.agent), claims: new SessionClaims(() => false),
        ...(rig.connection !== undefined ? { connection: rig.connection } : {}),
      });
      session.start();
      await session.opened();
      await until(() => session.isReady);
      const ids = session.modes.map((mode) => mode.id);
      for (const mode of [SESSION_MODE.default, SESSION_MODE.acceptEdits, SESSION_MODE.plan, SESSION_MODE.bypass]) expect(ids).toContain(mode);
      expect(session.mode).toBe(SESSION_MODE.default);
      await session.setConfig("mode", SESSION_MODE.acceptEdits);
      expect(session.mode).toBe(SESSION_MODE.acceptEdits);
      session.terminateNow();
    }
  });
});
