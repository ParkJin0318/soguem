import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { z } from "zod";
import { isAgentKind } from "../../shared/session/agent-protocol.ts";
import { createAgents, createToolServer, McpHttpEndpoints, MCP_PATH, SessionClaims, tool, toolText, type AgentSessionSpec } from "@parkjin/agent-drivers";
import { DaemonServer } from "../app/server.ts";
import { LiveSessionController } from "../core/session/live-session-controller.ts";

const [agentArg, cwdArg, secondsArg] = process.argv.slice(2);
const seconds = Number(secondsArg);
if (!isAgentKind(agentArg) || cwdArg === undefined || !Number.isFinite(seconds) || seconds <= 0) {
  console.error("사용법: agent-mcp-wait-check.ts <claude|agy> <작업 폴더> <초>");
  process.exit(2);
}
const agent = agentArg;
const cwd = resolve(cwdArg);

const home = mkdtempSync(join(tmpdir(), "soguem-wait-check-"));
const daemon = new DaemonServer({ token: crypto.randomUUID(), cliToken: crypto.randomUUID(), intents: {} });
daemon.registerRoute(MCP_PATH, (request) => McpHttpEndpoints.shared.handle(request));
McpHttpEndpoints.shared.configure(() => `http://127.0.0.1:${daemon.port}`);

let calledAt: number | undefined;
let answeredAt: number | undefined;
const server = createToolServer({
  name: "probe", version: "1.0.0",
  tools: [tool("wait", "Wait for the given number of seconds, then return a marker. Call it exactly once.", {
    seconds: z.number().describe("How long to wait."),
  }, async () => {
    calledAt = Date.now();
    await new Promise((done) => setTimeout(done, seconds * 1000));
    answeredAt = Date.now();
    return toolText(`WAITED-${seconds}`);
  }, { longRunning: process.env.WAIT_STREAM === "1" })],
});

const key = `wait-${Date.now()}`;
const env = Object.fromEntries(Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined && !entry[0].startsWith("CLAUDE") && !entry[0].startsWith("SOGUEM_"))) as Record<string, string>;
const spec: AgentSessionSpec = {
  agent, cwd, env, packs: [], additionalDirectories: [],
  executable: agent === "claude" ? (Bun.which("claude") ?? "claude") : (Bun.which("agy") ?? "agy"),
  mcpServers: McpHttpEndpoints.shared.register(key, [server]),
};
const controller = new LiveSessionController({
  id: "wait-check", claims: new SessionClaims(() => false),
  start: {
    agent: createAgents({ agy: { workspace: join(home, "agy-workspace") } }).get(agent), spec,
    preferences: agent === "claude" ? { model: "haiku" } : { model: "gemini-3.8-flash" },
    autoAllow: (name) => name === "mcp__probe__wait",
  },
});
controller.setObservers((pending) => {
  for (const item of pending) {
    if (item.kind !== "permission") continue;
    const option = item.request.options.find((candidate) => candidate.kind === "allow_once");
    if (option !== undefined) controller.respond(item.requestID, { kind: "selected", optionId: option.optionId });
  }
}, undefined);

const started = Date.now();
controller.start(`Call the wait tool of the probe MCP server exactly once with seconds ${seconds}. Do not call anything else. When it returns, reply with the exact text it returned and nothing else. If it fails, reply with the error text.`);
const deadline = Date.now() + (seconds + 240) * 1000;
try {
  for (;;) {
    await new Promise((done) => setTimeout(done, 500));
    const snapshot = controller.snapshot;
    const ended = !snapshot.status.isTurnActive && snapshot.status.isStarting !== true && snapshot.items.some((item) => item.content.kind === "assistant");
    if (ended || snapshot.status.exitCode !== undefined || Date.now() > deadline) {
      const call = snapshot.items.flatMap((item) => (item.content.kind === "tool" && item.content.call.name.includes("wait") ? [item] : [])).at(-1);
      const content = call?.content.kind === "tool" ? call.content.call : undefined;
      console.log(JSON.stringify({
        agent, seconds, stream: process.env.WAIT_STREAM === "1", timedOut: Date.now() > deadline, exitCode: snapshot.status.exitCode,
        toolState: content?.state, toolResult: (content?.result ?? "").slice(0, 300),
        toolSeconds: call?.startedAt !== undefined && call.finishedAt !== undefined ? Math.round((call.finishedAt - call.startedAt) / 1000) : undefined,
        serverCalledAfter: calledAt === undefined ? undefined : Math.round((calledAt - started) / 1000),
        serverAnsweredAfter: answeredAt === undefined ? undefined : Math.round((answeredAt - started) / 1000),
        totalSeconds: Math.round((Date.now() - started) / 1000),
        reply: snapshot.items.flatMap((item) => (item.content.kind === "assistant" ? [item.content.text] : [])).join(" | ").slice(0, 300),
        notices: snapshot.items.flatMap((item) => (item.content.kind === "notice" && (item.content.notice.kind === "error" || item.content.notice.kind === "warning") ? [item.content.notice.text] : [])),
      }, null, 2));
      break;
    }
  }
} finally {
  await controller.close();
  McpHttpEndpoints.shared.unregister(key);
  daemon.stop?.();
  rmSync(home, { recursive: true, force: true });
}
process.exit(0);
