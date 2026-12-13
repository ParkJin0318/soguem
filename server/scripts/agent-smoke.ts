import { createAgents, SessionClaims } from "@parkjin/agent-drivers";
import { type AgentKind, isAgentKind } from "../../shared/session/agent-protocol.ts";
import { LiveSessionController } from "../core/session/live-session-controller.ts";

const [agentArg, cwd, ...rest] = process.argv.slice(2);
if (!isAgentKind(agentArg) || cwd === undefined) {
  console.error("사용법: agent-smoke.ts <claude|agy|local> <cwd> [프롬프트]");
  process.exit(2);
}
const prompt = rest.join(" ") || "Reply with exactly: SMOKE-OK";
const env = Object.fromEntries(Object.entries(process.env).filter(([key, value]) => value !== undefined && !key.startsWith("CLAUDE") && !key.startsWith("SOGUEM_"))) as Record<string, string>;
const EXECUTABLES: Record<AgentKind, () => string> = {
  claude: () => process.env.AGENT_SMOKE_CLAUDE ?? Bun.which("claude") ?? "claude",
  agy: () => Bun.which("agy") ?? "agy",
  local: () => process.env.AGENT_SMOKE_LOCAL ?? Bun.which("qwen4") ?? "",
};
const executable = EXECUTABLES[agentArg]();
const definition = createAgents({
  agy: { workspace: `${cwd}/.agy-app` },
  local: { dataDirectory: `${cwd}/.local-app`, ...(process.env.AGENT_SMOKE_LOCAL_URL !== undefined ? { endpoint: () => process.env.AGENT_SMOKE_LOCAL_URL } : {}) },
}).get(agentArg);
const controller = new LiveSessionController({
  id: "smoke",
  claims: new SessionClaims(() => false),
  start: {
    agent: definition,
    spec: { agent: agentArg, cwd, env, executable, packs: [], mcpServers: [], additionalDirectories: [], systemPromptAppend: "Answer tersely." },
    preferences: {
      ...(process.env.AGENT_SMOKE_MODEL !== undefined ? { model: process.env.AGENT_SMOKE_MODEL } : {}),
      ...(process.env.AGENT_SMOKE_MODE !== undefined ? { mode: process.env.AGENT_SMOKE_MODE } : {}),
    },
  },
});
controller.setObservers((pending) => {
  for (const item of pending) {
    console.log("PENDING", item.kind, item.kind === "permission" ? item.request.toolName : "");
    if (item.kind === "permission") {
      const option = item.request.options.find((candidate) => candidate.kind === "allow_once");
      if (option !== undefined) controller.respond(item.requestID, { kind: "selected", optionId: option.optionId });
    }
  }
}, undefined);
const t0 = Date.now();
controller.start(prompt);
for await (const snapshot of controller.snapshots()) {
  if (!snapshot.status.isTurnActive && snapshot.items.some((item) => item.content.kind === "notice" && (item.content.notice.kind === "turnStats" || item.content.notice.kind === "error"))) {
    const status = snapshot.status;
    console.log(JSON.stringify({ secs: (Date.now() - t0) / 1000, sessionID: status.sessionID, model: status.model, effort: status.effort, mode: status.permissionMode, modes: status.modes.map((mode) => mode.id), config: status.configOptions.map((option) => `${option.id}:${option.category}`), commands: status.commands.length, usage: status.contextUsage, title: status.sessionTitle }));
    for (const item of snapshot.items) {
      const content = item.content;
      console.log("ITEM", content.kind, content.kind === "tool" ? `${content.call.name} kind=${content.call.kind} state=${content.call.state} title=${content.call.title}` : JSON.stringify("text" in content ? content.text : content.kind === "notice" ? content.notice : "").slice(0, 200));
    }
    break;
  }
}
await controller.close();
console.log("closed");
