import { existsSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { AgentTerminal, Agents } from "../../drivers/index.ts";
import { LEGACY_AGENT_KIND, type AgentKind } from "../../shared/session/agent-protocol.ts";
import { expandTilde } from "../core/data/home-path.ts";
import { liveSupportDirectory, serverCliPath, supportDirectory } from "../core/data/paths.ts";
import { failureReason, isExecutableFile, ShellProcessRunner, succeeded, userToolPath, type ProcessRunning } from "../core/data/process-runner.ts";
import { agentExecutableSetting, serverAgents } from "../core/engine/agents.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import { KNOWLEDGE_MCP_NAME } from "../../tools/src/commands/knowledge.ts";
import { errorMessage } from "../../shared/strings.ts";

export const TERMINAL_MCP_MODULE = "terminalMcp";

export const TERMINAL_MCP_MARK = "terminal-mcp.json";

export function terminalMcpMark(agent: AgentKind): string {
  return agent === LEGACY_AGENT_KIND ? TERMINAL_MCP_MARK : `terminal-mcp-${agent}.json`;
}

export type TerminalMcpOutcome =
  | "registered"
  | "present"
  | "done"
  | "skipped"
  | "failed";

export interface TerminalMcpInput {
  dataDirectory: string;
  home: string;
  agent: AgentKind;
  terminal: AgentTerminal;
  executable: string | undefined;
  runner: ProcessRunning;
  now?: () => Date;
}

export interface TerminalMcpResult {
  outcome: TerminalMcpOutcome;
  detail?: string;
}

export async function ensureTerminalMcp(input: TerminalMcpInput): Promise<TerminalMcpResult> {
  const mark = join(input.dataDirectory, terminalMcpMark(input.agent));
  if (existsSync(mark)) return { outcome: "done" };
  const cli = serverCliPath(input.dataDirectory);
  if (!existsSync(cli)) return { outcome: "skipped", detail: `서버가 깐 CLI 가 아직 없습니다(${cli})` };
  const present = input.terminal.hasMcpServer(input.home, KNOWLEDGE_MCP_NAME);
  if (present === undefined) return { outcome: "skipped", detail: `${input.agent} 의 사용자 설정을 읽지 못했습니다` };
  const at = (input.now ?? (() => new Date()))().toISOString();
  if (present) {
    writeFileSync(mark, `${JSON.stringify({ found: at })}\n`);
    return { outcome: "present" };
  }
  if (input.executable === undefined) return { outcome: "skipped", detail: `${input.agent} 를 찾지 못했습니다` };
  const command = [cli, "knowledge", "mcp"];
  const result = await input.runner.run(input.executable, input.terminal.addMcpServer(KNOWLEDGE_MCP_NAME, command), { environment: { PATH: userToolPath() }, timeout: 60 });
  if (!succeeded(result)) return { outcome: "failed", detail: failureReason(result) };
  writeFileSync(mark, `${JSON.stringify({ registered: at, command })}\n`);
  return { outcome: "registered" };
}

function agentExecutable(setting: string, agent: AgentKind): string | undefined {
  const written = setting.trim();
  if (written.includes("/")) {
    const path = resolve(expandTilde(written));
    return isExecutableFile(path) ? path : undefined;
  }
  return Bun.which(written === "" ? agent : written, { PATH: userToolPath() }) ?? undefined;
}

export interface TerminalMcpOptions {
  automatic?: boolean;
  dataDirectory?: string;
  runner?: ProcessRunning;
  agents?: Agents;
}

export function install(host: AppHost, options: TerminalMcpOptions = {}): AppModule {
  const data = options.dataDirectory ?? supportDirectory();
  const automatic = options.automatic ?? data === liveSupportDirectory;
  const runner = options.runner ?? new ShellProcessRunner();
  const agents = options.agents ?? serverAgents();
  let running: Promise<void> | undefined;
  const reported = new Map<AgentKind, string | undefined>();
  const sync = async (): Promise<void> => {
    for (const definition of agents.all()) {
      const { terminal, kind } = definition;
      if (terminal === undefined) continue;
      const executable = agentExecutable(agentExecutableSetting(host.settings, kind), kind);
      const result = await ensureTerminalMcp({ dataDirectory: data, home: host.home, agent: kind, terminal, executable, runner });
      if (result.outcome === "registered") console.log(`[mcp] 터미널 ${kind} 의 사용자 범위에 ${KNOWLEDGE_MCP_NAME} MCP 를 등록했습니다 — ${serverCliPath(data)} knowledge mcp`);
      const quiet = result.outcome === "skipped" && executable === undefined;
      const line = !quiet && (result.outcome === "skipped" || result.outcome === "failed")
        ? `터미널 ${kind} 에 ${KNOWLEDGE_MCP_NAME} MCP 를 등록하지 못했습니다: ${result.detail ?? result.outcome}` : undefined;
      if (line !== undefined && line !== reported.get(kind)) console.error(`[mcp] ${line}`);
      reported.set(kind, line);
    }
  };
  return {
    name: TERMINAL_MCP_MODULE,
    reload(): void {
      if (!automatic || running !== undefined) return;
      running = sync()
        .catch((error: unknown) => console.error(`[mcp] ${KNOWLEDGE_MCP_NAME} MCP 를 맞추지 못했습니다: ${errorMessage(error)}`))
        .finally(() => { running = undefined; });
    },
  };
}
