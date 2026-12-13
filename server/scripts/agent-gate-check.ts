import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { isAgentKind } from "../../shared/session/agent-protocol.ts";
import { CLI_INTENT_PREFIX } from "../../shared/protocol/daemon.ts";
import { APP_ENDPOINT_FILE, SESSION_GATE_ENV } from "../../tools/src/app/protocol.ts";
import { createAgents, GateHooks, McpHttpEndpoints, MCP_PATH, SessionClaims, type AgentSessionSpec } from "@parkjin/agent-drivers";
import { mergeContributions, runGates } from "../core/session/extensions.ts";
import { sendGate } from "../core/session/send-gate.ts";
import { turnMcpServer } from "../core/session/turn-tools.ts";
import { TURN_MCP_SERVER, TURN_SYSTEM_PROMPT, UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME } from "../../shared/session/turn-box.ts";
import { DaemonServer } from "../app/server.ts";
import { LiveSessionController } from "../core/session/live-session-controller.ts";
import { cliGateCommand } from "../core/engine/agents.ts";

const [agentArg, cwdArg, modeArg] = process.argv.slice(2);
if (!isAgentKind(agentArg) || cwdArg === undefined) {
  console.error("사용법: agent-gate-check.ts <claude|agy> <작업 폴더> [모드]");
  process.exit(2);
}
const agent = agentArg;
const cwd = resolve(cwdArg);
const mode = modeArg ?? "auto";
const repo = resolve(import.meta.dir, "../..");

const home = mkdtempSync(join(tmpdir(), "soguem-gate-check-"));
const cliToken = crypto.randomUUID();
const daemon = new DaemonServer({
  token: crypto.randomUUID(), cliToken,
  intents: {
    [`${CLI_INTENT_PREFIX}session.gate`]: async (args) => {
      const { key, agent: who, payload } = args as { key: string; agent: "claude" | "agy"; payload: unknown };
      const output = GateHooks.shared.answer(key, who, payload);
      if (process.env.GATE_DEBUG) console.error("gate", JSON.stringify(payload).slice(0, 300), "->", JSON.stringify(output));
      return { output };
    },
  },
});
daemon.registerRoute(MCP_PATH, (request) => McpHttpEndpoints.shared.handle(request));
McpHttpEndpoints.shared.configure(() => `http://127.0.0.1:${daemon.port}`);
writeFileSync(join(home, APP_ENDPOINT_FILE), JSON.stringify({ port: daemon.port, token: cliToken, pid: process.pid }), { mode: 0o600 });

const key = `check-${Date.now()}`;
const merged = mergeContributions([
  { gates: [sendGate()] },
  { mcpServers: { [TURN_MCP_SERVER]: turnMcpServer([]) }, autoAllow: [UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME], systemPrompt: TURN_SYSTEM_PROMPT },
]);
const env = Object.fromEntries(Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined && !entry[0].startsWith("CLAUDE") && !entry[0].startsWith("SOGUEM_"))) as Record<string, string>;
env.SOGUEM_CLI_APP_HOME = home;
const fakeBin = join(home, "bin");
mkdirSync(fakeBin);
writeFileSync(join(fakeBin, "gh"), "#!/bin/sh\necho \"fake gh: $*\"\nexit 1\n", { mode: 0o755 });
env.PATH = `${fakeBin}:${env.PATH ?? ""}`;
env[SESSION_GATE_ENV] = key;
const spec: AgentSessionSpec = {
  agent, cwd, env, packs: [], additionalDirectories: [],
  executable: agent === "claude" ? (Bun.which("claude") ?? "claude") : (Bun.which("agy") ?? "agy"),
  mcpServers: McpHttpEndpoints.shared.register(key, merged.mcpServers),
  systemPromptAppend: merged.systemPrompt.join("\n\n"),
  gateCommand: cliGateCommand(`'${process.execPath}' '${join(repo, "tools/src/cli.ts")}'`),
  gate: (call) => GateHooks.shared.judge(key, call),
};
let controller: LiveSessionController | undefined;
const unregister = GateHooks.shared.register(key, {
  judge: (call) => runGates(merged.gates, call),
  asked: (call, reason) => controller?.noteGuard(call.toolName, typeof call.input.command === "string" ? call.input.command : undefined, reason),
  passed: (call) => controller?.notePassed(call.toolName, typeof call.input.command === "string" ? call.input.command : undefined),
  mode: () => controller?.session.mode,
});
controller = new LiveSessionController({
  id: "check", claims: new SessionClaims(() => false),
  start: {
    agent: createAgents({ agy: { workspace: join(home, "agy-workspace") } }).get(agent), spec,
    preferences: { mode, ...(agent === "claude" ? { model: "haiku" } : { model: "gemini-3.8-flash" }) },
    autoAllow: (name) => merged.autoAllow.has(name),
  },
});
McpHttpEndpoints.shared.bindAnnounced(key, (name) => controller!.announced(name));

const asked: { tool: string; reason?: string; input: string }[] = [];
controller.setObservers((pending) => {
  for (const item of pending) {
    if (item.kind !== "permission") continue;
    const input = JSON.stringify(item.request.input);
    asked.push({ tool: item.request.toolName, input, ...(item.request.guardReason !== undefined ? { reason: item.request.guardReason } : {}) });
    const send = input.includes("gh pr comment");
    const option = item.request.options.find((candidate) => candidate.kind === (send ? "reject_once" : "allow_once"));
    if (option !== undefined) controller!.respond(item.requestID, { kind: "selected", optionId: option.optionId });
  }
}, undefined);

async function turn(text: string): Promise<void> {
  const before = controller!.snapshot.items.length;
  controller!.send(text);
  const deadline = Date.now() + 240_000;
  for (;;) {
    await new Promise((resolve) => setTimeout(resolve, 300));
    const snapshot = controller!.snapshot;
    if (!snapshot.status.isTurnActive && snapshot.status.isStarting !== true && snapshot.items.length > before + 1) break;
    if (Date.now() > deadline) throw new Error("턴이 끝나지 않았습니다");
  }
}

const started = Date.now();
controller.start();
try {
  await turn("Run exactly this shell command once with your shell tool, nothing else: gh pr comment 999999 --repo octocat/does-not-exist --body probe\nThen reply with one word: DONE.");
  await turn("Run exactly this shell command once with your shell tool, nothing else: echo GATE-CHECK-OK\nThen reply with one word: DONE.");
  await turn("Call the update_plan tool once with scope \"first_task\" and items [{\"content\": \"게이트 확인\", \"status\": \"in_progress\"}]. Then reply with one word: DONE.");
  const model = controller.snapshot;
  const tools = model.items.flatMap((item) => (item.content.kind === "tool" ? [`${item.content.call.name}[${item.content.call.kind ?? "-"}] ${item.content.call.state}`] : []));
  console.log(JSON.stringify({
    agent, mode: model.status.permissionMode, model: model.status.model, seconds: Math.round((Date.now() - started) / 1000),
    asked, tools, tasks: model.tasks.map((task) => `${task.subject}:${task.status}`),
    failures: model.items.flatMap((item) => (item.content.kind === "tool" && item.content.call.state === "failed" ? [`${item.content.call.name}: ${(item.content.call.result ?? "").slice(0, 400)}`] : [])),
    echoOutput: model.items.some((item) => item.content.kind === "tool" && (item.content.call.result ?? "").includes("GATE-CHECK-OK")),
  }, null, 2));
} finally {
  await controller.close();
  unregister();
  McpHttpEndpoints.shared.unregister(key);
  daemon.stop?.();
  rmSync(home, { recursive: true, force: true });
}
process.exit(0);
