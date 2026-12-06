import type { CommandDef, NamespaceDef } from "../core/command.ts";
import { callApp } from "../app/client.ts";
import { APP_OPERATIONS, SESSION_GATE_AGENTS, SESSION_GATE_ENV, type AppSessionGate, type SessionGateAgent } from "../app/protocol.ts";

const GATE_DEADLINE_MS = 20_000;

const ASK_OUTPUTS: Record<SessionGateAgent, (reason: string) => unknown> = {
  claude: (reason) => ({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "ask", permissionDecisionReason: reason } }),
  agy: (reason) => ({ decision: "force_ask", reason }),
};

export function askOutput(agent: SessionGateAgent, reason: string): unknown {
  return ASK_OUTPUTS[agent](reason);
}

function isAgent(value: string | undefined): value is SessionGateAgent {
  return (SESSION_GATE_AGENTS as readonly string[]).includes(value ?? "");
}

const hook: CommandDef = {
  name: "hook",
  summary: "에이전트의 PreToolUse 훅 — 앱 세션의 관문에 묻고 답을 그대로 쓴다",
  usage: "soguem session hook pre-tool-use --agent <claude|agy>",
  details: `앱이 띄운 세션의 에이전트가 도구를 부르기 전에 부른다. 세션은 env ${SESSION_GATE_ENV} 로 가른다. 판정하지 못하면 묻는 답을 낸다.`,
  flags: [{ name: "agent", type: "string", description: "훅을 부른 에이전트", choices: SESSION_GATE_AGENTS, required: true }],
  examples: ["soguem session hook pre-tool-use --agent claude < hook-input.json"],
  async run(ctx) {
    const agent = ctx.flags.str("agent");
    if (!isAgent(agent) || ctx.positional[0] !== "pre-tool-use") {
      ctx.io.stdout(`${JSON.stringify(askOutput(SESSION_GATE_AGENTS[0], "알 수 없는 훅입니다."))}\n`);
      return;
    }
    const key = process.env[SESSION_GATE_ENV] ?? "";
    let output: unknown;
    try {
      const raw = await ctx.io.stdin();
      const payload: unknown = JSON.parse(raw);
      if (key === "") throw new Error("앱 세션이 아닙니다");
      const reply = await callApp<AppSessionGate>(APP_OPERATIONS.sessionGate, { key, agent, payload }, undefined, GATE_DEADLINE_MS);
      output = reply.output;
    } catch {
      output = askOutput(agent, "발신 관문이 이 호출을 판정하지 못해 묻습니다.");
    }
    if (output === null) return;
    ctx.io.stdout(`${JSON.stringify(output ?? {})}\n`);
  },
};

export const sessionNamespace: NamespaceDef = {
  name: "session",
  summary: "앱이 띄운 세션의 에이전트가 부르는 것 — 관문 훅",
  commands: [hook],
};
