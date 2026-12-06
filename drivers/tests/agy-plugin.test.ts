import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { agyAgent, agyHooks, agyTerminal, prepareAgyWorkspace } from "../agy/agent.ts";
import { AGY_PLUGIN_MARK, agyPluginState, syncAgyPlugins, writeAgyPlugin } from "../agy/plugin.ts";
import { claudeHooks, claudeTerminal } from "../claude/agent.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import { AgentUnsupported } from "../connection/errors.ts";

const roots: string[] = [];
afterEach(() => { for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true }); });

function temporary(): string {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "agy-plugin-")));
  roots.push(dir);
  return dir;
}

function pack(root: string, name: string, options: { hooks?: boolean; bin?: boolean } = {}): string {
  const dir = join(root, "packs", name);
  mkdirSync(join(dir, ".claude-plugin"), { recursive: true });
  writeFileSync(join(dir, ".claude-plugin", "plugin.json"), JSON.stringify({ name, version: "0.1.0", description: `${name} 팩`, author: { name: "soguem" } }));
  for (const skill of ["cli", "vault"]) {
    mkdirSync(join(dir, "skills", skill), { recursive: true });
    writeFileSync(join(dir, "skills", skill, "SKILL.md"), `---\nname: ${skill}\ndescription: ${name} ${skill}\n---\n본문\n`);
  }
  mkdirSync(join(dir, "agents"), { recursive: true });
  writeFileSync(join(dir, "agents", "writer.md"), "---\nname: writer\ndescription: >-\n  위키 쪽을 쓴다: 지시문대로\ntools: Read, Edit, Write, Bash, mcp__knowledge__search, Task\nmodel: opus\neffort: high\n---\n\n너는 쓰는 에이전트다.\n");
  writeFileSync(join(dir, "agents", "reviewer.md"), "---\nname: reviewer\ndescription: 읽고 대조한다\n---\n읽는다\n");
  if (options.hooks === true) {
    mkdirSync(join(dir, "hooks"), { recursive: true });
    writeFileSync(join(dir, "hooks", "hooks.json"), JSON.stringify({ hooks: { PostToolUse: [] } }));
    writeFileSync(join(dir, "hooks", "agy-hooks.json"), JSON.stringify({ [name]: { PostInvocation: [{ type: "command", command: "./hooks/report.sh" }] } }));
    writeFileSync(join(dir, "hooks", "report.sh"), "#!/bin/sh\n");
  }
  if (options.bin === true) {
    mkdirSync(join(dir, "bin"), { recursive: true });
    writeFileSync(join(dir, "bin", "soguem"), "#!/bin/sh\n");
  }
  return dir;
}

const spec = (patch: Partial<AgentSessionSpec> = {}): AgentSessionSpec => ({
  agent: "agy", cwd: "/work", env: { HOME: "/home/me", PATH: "/usr/bin" }, executable: "/bin/agy", packs: [], mcpServers: [], additionalDirectories: [], ...patch,
});

describe("팩 → agy 플러그인", () => {
  test("복사해 짓는다 — 표식·매니페스트·agy 의 훅, 팩 이름을 붙인 스킬과 하위 에이전트", () => {
    const root = temporary();
    const source = pack(root, "soguem-knowledge", { hooks: true });
    const target = join(root, "ws", "soguem-knowledge");
    expect(writeAgyPlugin(target, source)).toBe(true);
    expect(JSON.parse(readFileSync(join(target, "plugin.json"), "utf8"))).toEqual({ name: "soguem-knowledge", version: "0.1.0", description: "soguem-knowledge 팩" });
    expect(JSON.parse(readFileSync(join(target, "hooks.json"), "utf8"))).toHaveProperty("soguem-knowledge.PostInvocation");
    expect(existsSync(join(target, "hooks", "report.sh"))).toBe(true);
    expect(readdirSync(join(target, "skills"))).toEqual(["soguem-knowledge-cli", "soguem-knowledge-vault"]);
    const skill = readFileSync(join(target, "skills", "soguem-knowledge-cli", "SKILL.md"), "utf8");
    expect(skill).toBe("---\nname: soguem-knowledge-cli\ndescription: soguem-knowledge cli\n---\n본문\n");
    expect(lstatSync(join(target, "skills")).isSymbolicLink()).toBe(false);
    expect(agyPluginState(target, source)).toBe("ours");
    expect(agyPluginState(target, "/elsewhere/packs/soguem-knowledge")).toBe("stale");
  });

  test("하위 에이전트의 정의는 agy 의 칸으로 다시 적는다 — 도구는 agy 의 이름 목록, 모델은 뺀다", () => {
    const root = temporary();
    const source = pack(root, "soguem-knowledge");
    const target = join(root, "ws", "soguem-knowledge");
    writeAgyPlugin(target, source);
    expect(readdirSync(join(target, "agents"))).toEqual(["soguem-knowledge-reviewer.md", "soguem-knowledge-writer.md"]);
    expect(readFileSync(join(target, "agents", "soguem-knowledge-writer.md"), "utf8")).toBe([
      "---", "name: soguem-knowledge-writer", "description: >-", "  위키 쪽을 쓴다: 지시문대로", "subagent: true", "mainAgent: false",
      "tools: [read_file, edit_file, write_file, run_command, manage_task, mcp_knowledge_search]", "---", "", "너는 쓰는 에이전트다.", "",
    ].join("\n"));
    expect(readFileSync(join(target, "agents", "soguem-knowledge-reviewer.md"), "utf8")).toContain("tools: [read_file, edit_file, write_file, run_command, manage_task, search_web]");
  });

  test("지문이 같으면 다시 짓지 않고, 팩이 바뀌면 다시 짓는다 — 없어진 스킬이 남지 않는다", () => {
    const root = temporary();
    const source = pack(root, "soguem");
    const target = join(root, "ws", "soguem");
    expect(writeAgyPlugin(target, source)).toBe(true);
    const built = statSync(join(target, AGY_PLUGIN_MARK)).mtimeMs;
    expect(writeAgyPlugin(target, source)).toBe(false);
    expect(statSync(join(target, AGY_PLUGIN_MARK)).mtimeMs).toBe(built);
    rmSync(join(source, "skills", "vault"), { recursive: true });
    writeFileSync(join(source, "skills", "cli", "SKILL.md"), "---\nname: cli\ndescription: 바뀐 설명입니다\n---\n");
    utimesSync(join(source, "skills", "cli", "SKILL.md"), new Date(), new Date(Date.now() + 5_000));
    expect(writeAgyPlugin(target, source)).toBe(true);
    expect(readdirSync(join(target, "skills"))).toEqual(["soguem-cli"]);
    expect(readFileSync(join(target, "skills", "soguem-cli", "SKILL.md"), "utf8")).toContain("바뀐 설명");
  });

  test("맞추기 — 우리 것만 쓰고 지운다. 표식 없는 폴더는 막힘으로 알리고, 싣지 않는 팩은 빈 플러그인으로 가린다", () => {
    const root = temporary();
    const directory = join(root, "plugins");
    const knowledge = pack(root, "soguem-knowledge");
    const meeting = pack(root, "soguem-meeting");
    mkdirSync(join(directory, "soguem-meeting", "skills"), { recursive: true });
    writeFileSync(join(directory, "soguem-meeting", "plugin.json"), "{}");
    mkdirSync(join(directory, "swarm"), { recursive: true });

    const first = syncAgyPlugins({ directory, packs: [knowledge, meeting], shadow: ["soguem-knowledge", "soguem-calendar"] });
    expect(first).toEqual({ written: ["soguem-knowledge"], removed: [], blocked: ["soguem-meeting"] });
    expect(readFileSync(join(directory, "soguem-meeting", "plugin.json"), "utf8")).toBe("{}");
    expect(readdirSync(join(directory, "soguem-calendar")).sort()).toEqual([AGY_PLUGIN_MARK, "plugin.json"]);
    expect(JSON.parse(readFileSync(join(directory, "soguem-calendar", "plugin.json"), "utf8")).name).toBe("soguem-calendar");

    const calendar = pack(root, "soguem-calendar");
    const second = syncAgyPlugins({ directory, packs: [calendar] });
    expect(second.written).toEqual(["soguem-calendar"]);
    expect(second.removed).toEqual(["soguem-knowledge"]);
    expect(existsSync(join(directory, "soguem-calendar", "skills", "soguem-calendar-cli", "SKILL.md"))).toBe(true);
    expect(readdirSync(directory).sort()).toEqual(["soguem-calendar", "soguem-meeting", "swarm"]);
  });
});

describe("앱 폴더", () => {
  test("관문 훅과 팩의 플러그인을 쓰고, 전에 두던 스킬 링크는 거둔다 — 사람이 둔 진짜 폴더는 둔다", () => {
    const root = temporary();
    const workspace = join(root, "workspace");
    const source = pack(root, "soguem");
    mkdirSync(join(workspace, ".agents", "skills", "mine"), { recursive: true });
    symlinkSync(join(source, "skills", "cli"), join(workspace, ".agents", "skills", "soguem-cli"));

    prepareAgyWorkspace(workspace, "/bin/soguem session hook pre-tool-use --agent agy", [source], ["soguem-meeting"]);
    const hooks = JSON.parse(readFileSync(join(workspace, ".agents", "hooks.json"), "utf8")) as { soguem: { PreToolUse: { matcher: string; hooks: { command: string }[] }[] } };
    expect(hooks.soguem.PreToolUse[0]).toMatchObject({ matcher: "*", hooks: [{ command: "/bin/soguem session hook pre-tool-use --agent agy" }] });
    expect(readdirSync(join(workspace, ".agents", "plugins")).sort()).toEqual(["soguem", "soguem-meeting"]);
    expect(existsSync(join(workspace, ".agents", "plugins", "soguem", "skills", "soguem-cli", "SKILL.md"))).toBe(true);
    expect(readdirSync(join(workspace, ".agents", "skills"))).toEqual(["mine"]);

    prepareAgyWorkspace(workspace, undefined, [], []);
    expect(JSON.parse(readFileSync(join(workspace, ".agents", "hooks.json"), "utf8"))).toEqual({});
    expect(readdirSync(join(workspace, ".agents", "plugins"))).toEqual([]);
  });
});

describe("실행 인자", () => {
  test("팩의 bin 을 PATH 앞에 얹고, 싣지 않는 아는 팩을 가린다", () => {
    const root = temporary();
    const source = pack(root, "soguem", { bin: true });
    const definition = agyAgent({ workspace: join(root, "ws"), knownPacks: ["soguem", "soguem-meeting"] });
    const command = definition.command(spec({ packs: [source] }));
    expect(command.argv).toEqual(["/bin/agy", "acp", "--add-dir", join(root, "ws")]);
    expect(command.env.PATH).toBe([join(source, "bin"), "/usr/bin"].join(delimiter));
    expect(readdirSync(join(root, "ws", ".agents", "plugins")).sort()).toEqual(["soguem", "soguem-meeting"]);
    expect(readdirSync(join(root, "ws", ".agents", "plugins", "soguem-meeting")).sort()).toEqual([AGY_PLUGIN_MARK, "plugin.json"]);
  });

  test("사람의 설정과 떨어진 세션은 앱의 데이터 폴더와 제 앱 폴더로 뜬다 — 자리를 받지 못했으면 거절한다", () => {
    const root = temporary();
    const isolatedHome = join(root, "agy-isolated");
    const definition = agyAgent({ workspace: join(root, "ws"), isolatedHome });
    const isolated = spec({ isolated: true, gateCommand: "/bin/soguem", noBuiltinTools: true });
    expect(() => definition.validate(isolated)).not.toThrow();
    const command = definition.command(isolated);
    expect(command.argv).toEqual(["/bin/agy", "acp", "--gemini-dir", isolatedHome, "--add-dir", join(isolatedHome, "workspace")]);
    expect(existsSync(join(root, "ws"))).toBe(false);
    expect(existsSync(join(isolatedHome, "workspace", ".agents", "hooks.json"))).toBe(true);

    expect(() => agyAgent({ workspace: join(root, "ws") }).validate(isolated)).toThrow(AgentUnsupported);
    expect(() => definition.validate(spec({ thinkingOff: true }))).toThrow(AgentUnsupported);
  });
});

describe("팩의 훅이 쓰는 말씨", () => {
  test("agy — 파일을 쓴 호출만 읽고, 고친 직후에는 글을 미루고 다음 훅이 싣는다", () => {
    const payload = { conversationId: "c-1", hookEventName: "PostToolUse", toolCall: { name: "write_file", args: { Path: "/vault/wiki/a.html", Content: "x" } } };
    expect(agyHooks.edit(payload)).toEqual({ path: "/vault/wiki/a.html", conversation: "c-1" });
    expect(agyHooks.edit({ ...payload, toolCall: { name: "replace_file_content", args: { TargetFile: "/vault/wiki/b.html" } } })?.path).toBe("/vault/wiki/b.html");
    expect(agyHooks.edit({ ...payload, toolCall: { name: "view_file", args: { AbsolutePath: "/vault/wiki/a.html" } } })).toBeUndefined();
    expect(agyHooks.conversation(payload)).toBe("c-1");
    expect(agyHooks.afterEdit(undefined)).toEqual({ code: 0, stdout: "{}\n" });
    expect(agyHooks.afterEdit({ text: "고칠 것", blocking: true })).toEqual({ code: 0, stdout: "{}\n", deferred: true });
    expect(JSON.parse(agyHooks.inject("고칠 것").stdout!)).toEqual({ injectSteps: [{ systemMessage: { systemMessage: "고칠 것" } }] });
    expect(agyHooks.inject(undefined)).toEqual({ code: 0, stdout: "{}\n" });
  });

  test("Claude — 그 자리에서 싣는다: 알릴 것은 additionalContext, 고칠 것은 stderr 와 종료 코드 2", () => {
    expect(claudeHooks.edit({ session_id: "s", agent_id: "a", tool_input: { file_path: "/vault/wiki/a.html" } })).toEqual({ path: "/vault/wiki/a.html", conversation: "s", subagent: "a" });
    expect(claudeHooks.edit({ tool_input: {} })).toBeUndefined();
    expect(claudeHooks.afterEdit(undefined)).toEqual({ code: 0 });
    expect(claudeHooks.afterEdit({ text: "위반", blocking: true })).toEqual({ code: 2, stderr: "위반\n" });
    const context = claudeHooks.afterEdit({ text: "알림", blocking: false });
    expect(JSON.parse(context.stdout!)).toEqual({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: "알림" } });
    expect(context.deferred).toBeUndefined();
  });
});

describe("터미널에 싣는 길", () => {
  test("사용자 범위의 MCP 서버 — 설정 파일을 읽어 보고, 등록은 그 에이전트의 명령이다", () => {
    const home = temporary();
    expect(agyTerminal.hasMcpServer(home, "knowledge")).toBe(false);
    mkdirSync(join(home, ".gemini", "config"), { recursive: true });
    writeFileSync(join(home, ".gemini", "config", "mcp_config.json"), JSON.stringify({ mcpServers: { knowledge: { command: "soguem" } } }));
    expect(agyTerminal.hasMcpServer(home, "knowledge")).toBe(true);
    expect(agyTerminal.hasMcpServer(home, "other")).toBe(false);
    writeFileSync(join(home, ".gemini", "config", "mcp_config.json"), "{\"mcpServers\": {");
    expect(agyTerminal.hasMcpServer(home, "knowledge")).toBeUndefined();
    expect(agyTerminal.addMcpServer("knowledge", ["/bin/soguem", "knowledge", "mcp"])).toEqual(["mcp", "add", "knowledge", "--", "/bin/soguem", "knowledge", "mcp"]);

    writeFileSync(join(home, ".claude.json"), JSON.stringify({ mcpServers: { knowledge: {} } }));
    expect(claudeTerminal.hasMcpServer(home, "knowledge")).toBe(true);
    expect(claudeTerminal.addMcpServer("knowledge", ["/bin/soguem"])).toEqual(["mcp", "add", "--scope", "user", "knowledge", "--", "/bin/soguem"]);
    expect(claudeTerminal.packs).toBeUndefined();
  });

  test("agy 의 팩 — 쓰는 맥에서만, 사용자 범위에 지어 놓고 남의 폴더는 막힘으로 알린다", () => {
    const home = temporary();
    const root = temporary();
    const packs = agyTerminal.packs!;
    expect(packs.present(home)).toBe(false);
    mkdirSync(join(home, ".gemini"), { recursive: true });
    expect(packs.present(home)).toBe(true);
    const knowledge = pack(root, "soguem-knowledge", { hooks: true });
    const meeting = pack(root, "soguem-meeting");
    const directory = packs.directory(home);
    expect(directory).toBe(join(home, ".gemini", "config", "plugins"));
    mkdirSync(join(directory, "soguem-meeting"), { recursive: true });

    expect(packs.status(home, [knowledge, meeting], []).map((row) => [row.name, row.state])).toEqual([["soguem-knowledge", "missing"], ["soguem-meeting", "blocked"]]);
    const synced = packs.sync(home, [knowledge, meeting], []);
    expect(synced.created).toEqual(["soguem-knowledge"]);
    expect(synced.rows.map((row) => [row.name, row.state])).toEqual([["soguem-knowledge", "linked"], ["soguem-meeting", "blocked"]]);
    expect(existsSync(join(directory, "soguem-knowledge", "skills", "soguem-knowledge-cli", "SKILL.md"))).toBe(true);
    expect(existsSync(join(directory, "soguem-knowledge", "agents", "soguem-knowledge-writer.md"))).toBe(true);
    expect(packs.sync(home, [meeting], []).removed).toEqual(["soguem-knowledge"]);
    expect(existsSync(join(directory, "soguem-knowledge"))).toBe(false);
  });
});
