import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import type { ProcessResult, ProcessRunning } from "../../core/data/process-runner.ts";
import { serverCliPath } from "../../core/data/paths.ts";
import type { AppHost } from "../../core/host/host.ts";
import { newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { ensureTerminalMcp, install, TERMINAL_MCP_MARK, terminalMcpMark, type TerminalMcpInput } from "../terminal-mcp.ts";
import { serverAgents } from "../../core/engine/agents.ts";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";

const roots: string[] = [];
afterEach(() => { for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true }); });

function temporary(): string {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "terminal-mcp-")));
  roots.push(dir);
  expect(dir.startsWith(realpathSync(homedir()))).toBe(false);
  return dir;
}

class Claude implements ProcessRunning {
  readonly calls: string[][] = [];
  constructor(private readonly result: ProcessResult = { exitCode: 0, stdout: "Added stdio MCP server knowledge to user config\n", stderr: "" }) {}
  async run(executable: string, args: string[]): Promise<ProcessResult> {
    this.calls.push([executable, ...args]);
    return this.result;
  }
}

function place(options: { cli?: boolean; config?: string } = {}): { data: string; config: string } {
  const at = temporary();
  const data = join(at, "data");
  mkdirSync(data, { recursive: true });
  if (options.cli !== false) {
    const cli = serverCliPath(data);
    mkdirSync(join(cli, ".."), { recursive: true });
    writeFileSync(cli, "#!/bin/sh\n");
    chmodSync(cli, 0o755);
  }
  const config = join(at, "home", ".claude.json");
  if (options.config !== undefined) {
    mkdirSync(join(config, ".."), { recursive: true });
    writeFileSync(config, options.config);
  }
  return { data, config };
}

function input(at: { data: string; config: string }, runner: ProcessRunning, claude: string | null = "/bin/claude", agent: AgentKind = "claude"): TerminalMcpInput {
  return {
    dataDirectory: at.data, home: join(at.config, ".."), agent, terminal: serverAgents(join(at.data, "agy-workspace")).get(agent).terminal!,
    executable: claude ?? undefined, runner, now: () => new Date("2026-11-24T01:02:03Z"),
  };
}

describe("지식 검색 MCP 등록", () => {
  test("없으면 서버가 깐 CLI 로 사용자 범위에 등록하고 표식을 남긴다 — 그 뒤로는 claude 를 부르지 않는다", async () => {
    const at = place({ config: JSON.stringify({ mcpServers: { other: { command: "x" } } }) });
    const claude = new Claude();
    expect(await ensureTerminalMcp(input(at, claude))).toEqual({ outcome: "registered" });
    expect(claude.calls).toEqual([["/bin/claude", "mcp", "add", "--scope", "user", "knowledge", "--", serverCliPath(at.data), "knowledge", "mcp"]]);
    expect(JSON.parse(readFileSync(join(at.data, TERMINAL_MCP_MARK), "utf8"))).toEqual({
      registered: "2026-11-24T01:02:03.000Z", command: [serverCliPath(at.data), "knowledge", "mcp"],
    });
    expect(await ensureTerminalMcp(input(at, claude))).toEqual({ outcome: "done" });
    expect(claude.calls).toHaveLength(1);
  });

  test("설정 파일이 없어도(claude 를 처음 쓴다) 등록한다", async () => {
    const at = place();
    const claude = new Claude();
    expect((await ensureTerminalMcp(input(at, claude))).outcome).toBe("registered");
    expect(claude.calls).toHaveLength(1);
  });

  test("같은 이름이 이미 있으면 무엇을 가리키든 건드리지 않고 표식만 남긴다", async () => {
    const at = place({ config: JSON.stringify({ mcpServers: { knowledge: { command: "/Users/me/.local/bin/soguem", args: ["knowledge", "mcp"] } } }) });
    const claude = new Claude();
    expect(await ensureTerminalMcp(input(at, claude))).toEqual({ outcome: "present" });
    expect(claude.calls).toEqual([]);
    expect(JSON.parse(readFileSync(join(at.data, TERMINAL_MCP_MARK), "utf8"))).toEqual({ found: "2026-11-24T01:02:03.000Z" });
  });

  test("할 수 없을 때는 표식 없이 넘긴다 — CLI·claude 가 아직 없거나 설정 파일을 읽지 못했거나 명령이 실패했다", async () => {
    const noCli = place({ cli: false });
    expect((await ensureTerminalMcp(input(noCli, new Claude()))).outcome).toBe("skipped");

    const noClaude = place();
    expect(await ensureTerminalMcp(input(noClaude, new Claude(), null))).toEqual({ outcome: "skipped", detail: "claude 를 찾지 못했습니다" });

    const torn = place({ config: "{\"mcpServers\": {" });
    const untouched = new Claude();
    expect((await ensureTerminalMcp(input(torn, untouched))).outcome).toBe("skipped");
    expect(untouched.calls).toEqual([]);

    const failing = place();
    const result = await ensureTerminalMcp(input(failing, new Claude({ exitCode: 1, stdout: "", stderr: "MCP server knowledge already exists in user config\n" })));
    expect(result.outcome).toBe("failed");
    expect(result.detail).toContain("already exists");

    for (const at of [noCli, noClaude, torn, failing]) expect(existsSync(join(at.data, TERMINAL_MCP_MARK))).toBe(false);
  });
});

describe("다른 에이전트", () => {
  test("agy 는 제 명령과 제 설정 파일로 맞추고 표식을 따로 둔다 — claude 의 표식과 섞이지 않는다", async () => {
    const at = place();
    const agy = new Claude();
    expect(await ensureTerminalMcp(input(at, agy, "/bin/agy", "agy"))).toEqual({ outcome: "registered" });
    expect(agy.calls).toEqual([["/bin/agy", "mcp", "add", "knowledge", "--", serverCliPath(at.data), "knowledge", "mcp"]]);
    expect(existsSync(join(at.data, terminalMcpMark("agy")))).toBe(true);
    expect(existsSync(join(at.data, TERMINAL_MCP_MARK))).toBe(false);
    expect((await ensureTerminalMcp(input(at, new Claude()))).outcome).toBe("registered");
  });

  test("agy 의 사용자 범위에 이미 있으면 표식만 남긴다", async () => {
    const at = place();
    const config = join(at.config, "..", ".gemini", "config", "mcp_config.json");
    mkdirSync(join(config, ".."), { recursive: true });
    writeFileSync(config, JSON.stringify({ mcpServers: { knowledge: { command: "soguem", args: ["knowledge", "mcp"] } } }));
    const agy = new Claude();
    expect(await ensureTerminalMcp(input(at, agy, "/bin/agy", "agy"))).toEqual({ outcome: "present" });
    expect(agy.calls).toEqual([]);
  });
});

describe("모듈", () => {
  test("실데이터 폴더의 서버가 아니면 맞추지 않고, 맞출 때는 설정의 claude 로 한 번만 한다 — 겹친 reload 는 하나로 묶는다", async () => {
    const at = place();
    const executable = join(at.data, "claude");
    writeFileSync(executable, "#!/bin/sh\n");
    chmodSync(executable, 0o755);
    const host = { home: join(at.config, ".."), settings: newIntegrationSettings({ claudeExecutable: executable, agyExecutable: join(at.data, "no-agy") }) } as unknown as AppHost;

    const idle = new Claude();
    install(host, { automatic: false, dataDirectory: at.data, runner: idle }).reload?.();
    await Bun.sleep(20);
    expect(idle.calls).toEqual([]);

    const claude = new Claude();
    const module = install(host, { automatic: true, dataDirectory: at.data, runner: claude });
    module.reload?.();
    module.reload?.();
    const mark = join(at.data, TERMINAL_MCP_MARK);
    for (let waited = 0; waited < 100 && !existsSync(mark); waited += 1) await Bun.sleep(10);
    expect(claude.calls.map((call) => call[0])).toEqual([executable]);
    module.reload?.();
    await Bun.sleep(20);
    expect(claude.calls).toHaveLength(1);
  });
});
