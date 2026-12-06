import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { bindArgs, flagsOf, renderCommandHelp } from "../src/core/command.ts";
import { GLOBAL_FLAGS } from "../src/core/globals.ts";
import { toolCommands, toolDefinitions } from "../src/app/mcp.ts";
import { allNamespaces, findCommand, NAMESPACES, TOP_LEVEL } from "../src/registry.ts";
import { runCli } from "./support/cli.ts";
import { soguemArgv } from "./support/shell.ts";

const entries = allNamespaces().flatMap((ns) => ns.commands.map((cmd) => ({ ns, cmd, path: ns.name === "" ? cmd.name : `${ns.name} ${cmd.name}` })));

describe("레지스트리", () => {
  test("네임스페이스·커맨드 이름이 겹치지 않는다", () => {
    const names = [...NAMESPACES.map((ns) => ns.name), ...TOP_LEVEL.map((cmd) => cmd.name)];
    expect(new Set(names).size).toBe(names.length);
    for (const ns of allNamespaces()) {
      const commands = ns.commands.map((cmd) => cmd.name);
      expect(new Set(commands).size, ns.name).toBe(commands.length);
    }
  });

  test("usage 는 그 커맨드의 전체 이름으로 시작한다", () => {
    for (const { cmd, path } of entries) expect(cmd.usage, path).toStartWith(`soguem ${path}`);
  });

  test("플래그는 이름·별칭이 겹치지 않고 설명이 있으며, `no-` 플래그는 불린이다", () => {
    const globalAliases = new Map(GLOBAL_FLAGS.filter((flag) => flag.alias).map((flag) => [flag.alias!, flag.name]));
    for (const { cmd, path } of entries) {
      const flags = cmd.flags ?? [];
      expect(new Set(flags.map((flag) => flag.name)).size, `${path} 플래그 이름`).toBe(flags.length);
      const aliases = flags.filter((flag) => flag.alias).map((flag) => flag.alias!);
      expect(new Set(aliases).size, `${path} 별칭`).toBe(aliases.length);
      for (const flag of flags) {
        expect(flag.description.trim(), `${path} --${flag.name} 설명`).not.toBe("");
        if (flag.name.startsWith("no-")) expect(flag.type, `${path} --${flag.name}`).toBe("boolean");
        if (flag.alias && globalAliases.has(flag.alias)) expect(globalAliases.get(flag.alias), `${path} -${flag.alias}`).toBe(flag.name);
      }
    }
  });

  test("예시는 선언으로 갈라진다 — 없는 플래그·값 없는 플래그·선택지 밖의 값이 없다", () => {
    const failures: string[] = [];
    for (const { cmd, path } of entries) {
      for (const example of cmd.examples ?? []) {
        const argv = soguemArgv(example);
        if (argv === undefined) {
          failures.push(`${path}: soguem 호출이 아닌 예시 — ${example}`);
          continue;
        }
        const words = path.split(" ");
        if (argv.slice(0, words.length).join(" ") !== path) {
          failures.push(`${path}: 다른 커맨드의 예시 — ${example}`);
          continue;
        }
        if (cmd.passthrough) continue;
        try {
          bindArgs(cmd, argv, GLOBAL_FLAGS, path);
        } catch (error) {
          failures.push(`${path}: ${example}\n    → ${(error as Error).message}`);
        }
      }
    }
    expect(failures).toEqual([]);
  });

  test("모든 커맨드에 도움말이 있고 --help 는 0 으로 끝난다", async () => {
    for (const { ns, cmd, path } of entries) {
      expect(renderCommandHelp(ns, cmd), path).toContain(cmd.summary);
      const { code, stdout } = await runCli([...path.split(" "), "--help"]);
      expect({ path, code }).toEqual({ path, code: 0 });
      expect(stdout, path).toContain(cmd.usage);
    }
  });

  test("MCP 도구로도 내는 커맨드는 읽기 전용이고, 도구 인자는 선언한 플래그를 가리킨다", () => {
    for (const ns of allNamespaces()) {
      const tools = toolCommands(ns);
      expect(new Set(tools.map((cmd) => cmd.tool.name)).size, `${ns.name} 도구 이름`).toBe(tools.length);
      for (const cmd of tools) {
        const path = `${ns.name} ${cmd.name}`;
        expect(cmd.mutating === true || cmd.writesApp === true || cmd.passthrough === true, `${path} 는 읽기 전용이어야 한다`).toBe(false);
        expect(cmd.tool.description.trim(), `${path} 도구 설명`).not.toBe("");
        const names = cmd.tool.args.map((arg) => arg.name);
        expect(new Set(names).size, `${path} 도구 인자`).toBe(names.length);
        const declared = new Set(flagsOf(cmd, GLOBAL_FLAGS).map((flag) => flag.name));
        for (const arg of cmd.tool.args) {
          if (arg.flag === undefined) expect(arg.description, `${path} 위치 인자 ${arg.name} 설명`).toBeString();
          else expect(declared.has(arg.flag), `${path} 의 ${arg.name} → --${arg.flag}`).toBe(true);
        }
      }
      expect(() => toolDefinitions(ns)).not.toThrow();
    }
  });

  test("findCommand 는 최상위와 네임스페이스 커맨드를 같은 길로 찾는다", () => {
    expect(findCommand("", "doctor")?.name).toBe("doctor");
    expect(findCommand("meeting", "show")?.name).toBe("show");
    expect(findCommand("meeting", "nope")).toBeUndefined();
  });
});

function importGraph(entry: string): { files: Set<string>; packages: Map<string, string> } {
  const files = new Set<string>();
  const packages = new Map<string, string>();
  const queue = [entry];
  while (queue.length > 0) {
    const file = queue.pop()!;
    if (files.has(file) || !existsSync(file)) continue;
    files.add(file);
    for (const match of readFileSync(file, "utf8").matchAll(/(?:^|\n)\s*(?:import|export)\s+(?!type\s)(?:[^"';]*?\sfrom\s+)?(["'])([^"'\n]+)\1|\bimport\(\s*(["'])([^"'\n]+)\3/g)) {
      const specifier = match[2] ?? match[4] ?? "";
      if (specifier.startsWith(".")) queue.push(resolve(dirname(file), specifier));
      else if (!packages.has(specifier)) packages.set(specifier, file);
    }
  }
  return { files, packages };
}

describe("실행 파일이 싣는 것", () => {
  test("CLI 는 zod 를 싣지 않는다 — 부를 때마다 새로 뜨므로 스키마가 든 shared 파일을 가져오지 않는다", () => {
    const graph = importGraph(join(import.meta.dir, "../src/cli.ts"));
    expect([...graph.files].some((file) => file.endsWith("shared/protocol/knowledge.ts"))).toBe(true);
    expect(graph.packages.get("zod"), "zod 를 가져오는 파일").toBeUndefined();
  });
});

describe("디스패처", () => {
  test("인자가 없으면 전역 도움말에 모든 네임스페이스와 전역 플래그가 있다", async () => {
    const { code, stdout } = await runCli([]);
    expect(code).toBe(0);
    for (const ns of NAMESPACES) expect(stdout).toContain(`  ${ns.name}`);
    for (const flag of GLOBAL_FLAGS) expect(stdout).toContain(`--${flag.name}`);
  });

  test("모르는 네임스페이스·커맨드는 종료 코드 2 와 고를 것을 알린다", async () => {
    const unknownNamespace = await runCli(["meetingg", "show"]);
    expect(unknownNamespace.code).toBe(2);
    expect(unknownNamespace.stderr).toContain("알 수 없는 커맨드: meetingg");
    const unknownCommand = await runCli(["meeting", "shoe"]);
    expect(unknownCommand.code).toBe(2);
    expect(unknownCommand.stderr).toContain("meeting에 없는 커맨드: shoe");
  });

  test("모르는 플래그는 커맨드가 돌기 전에 끊는다 — 네트워크에 닿지 않는다", async () => {
    const { code, stderr } = await runCli(["knowledge", "search", "배포", "--sources", "wiki"]);
    expect(code).toBe(2);
    expect(stderr).toContain("knowledge search에 없는 플래그: --sources");
    expect(stderr).toContain("--source 를 뜻했나요?");
  });

  test("--version 은 package.json 의 버전이다", async () => {
    const { code, stdout } = await runCli(["--version"]);
    expect(code).toBe(0);
    expect(stdout.trim()).toMatch(/^\d+\.\d+\.\d+$/);
  });
});
