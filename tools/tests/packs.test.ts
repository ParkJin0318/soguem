import { describe, expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { aliasesOf, booleansOf, flagsOf, parseArgv, type CommandDef } from "../src/core/command.ts";
import { GLOBAL_FLAGS } from "../src/core/globals.ts";
import { allNamespaces, findCommand, NAMESPACES } from "../src/registry.ts";
import { APP_ONLY_PACKS, SOGUEM_PACKS } from "../../server/core/data/pack-links.ts";
import { soguemArgv } from "./support/shell.ts";

const PACKS = join(import.meta.dir, "..", "..", "server", "packs");

const PACK_NAMESPACES: Record<string, readonly string[]> = {
  soguem: ["", "server", "remote", "packs", "session"],
  "soguem-calendar": ["calendar"],
  "soguem-meeting": ["meeting"],
  "soguem-knowledge": ["knowledge", "wiki"],
};

const packNames = readdirSync(PACKS, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort();

function documents(pack: string): { path: string; text: string }[] {
  const out: { path: string; text: string }[] = [];
  const skills = join(PACKS, pack, "skills");
  if (existsSync(skills)) {
    for (const skill of readdirSync(skills)) out.push({ path: `${pack}/skills/${skill}/SKILL.md`, text: readFileSync(join(skills, skill, "SKILL.md"), "utf8") });
  }
  const commands = join(PACKS, pack, "commands");
  if (existsSync(commands)) {
    for (const file of readdirSync(commands)) out.push({ path: `${pack}/commands/${file}`, text: readFileSync(join(commands, file), "utf8") });
  }
  return out;
}

const allDocuments = packNames.flatMap(documents);

function frontmatter(text: string): Record<string, string> {
  const match = /^---\n([\s\S]*?)\n---\n/.exec(text);
  if (!match) return {};
  const fields: Record<string, string> = {};
  let key: string | undefined;
  for (const line of match[1]!.split("\n")) {
    const head = /^([a-z-]+):\s*(.*)$/.exec(line);
    if (head) {
      key = head[1]!;
      fields[key] = head[2] === ">-" ? "" : head[2]!;
    } else if (key !== undefined) {
      fields[key] = `${fields[key]} ${line.trim()}`.trim();
    }
  }
  return fields;
}

function invocations(text: string): string[] {
  const spans = [...text.matchAll(/`([^`\n]+)`/g)].map((match) => match[1]!);
  const blocks = [...text.matchAll(/```[a-z]*\n([\s\S]*?)```/g)].flatMap((match) => match[1]!.split("\n"));
  return [...spans, ...blocks].filter((line) => /(^|[\s(])soguem [a-z]/.test(line));
}

function commandOf(argv: string[]): { cmd: CommandDef; path: string; depth: number } | undefined {
  const [head = "", second = ""] = argv;
  const top = findCommand("", head);
  if (top) return { cmd: top, path: head, depth: 1 };
  const cmd = findCommand(head, second);
  return cmd ? { cmd, path: `${head} ${second}`, depth: 2 } : undefined;
}

describe("팩의 모양", () => {
  test("팩마다 플러그인 이름이 폴더 이름과 같다 — 스킬 접두가 곧 폴더다", () => {
    for (const pack of packNames) {
      const manifest = JSON.parse(readFileSync(join(PACKS, pack, ".claude-plugin", "plugin.json"), "utf8")) as { name: string };
      expect(manifest.name, pack).toBe(pack);
    }
  });

  test("터미널 링크가 아는 팩이 레포의 팩과 같다 — 앱 세션의 플래그 층이 링크로 실린 사본을 빠짐없이 끈다", () => {
    expect(([...SOGUEM_PACKS] as string[]).sort()).toEqual(packNames);
    for (const pack of APP_ONLY_PACKS) expect(packNames, pack).toContain(pack);
  });

  test("CLI 네임스페이스마다 정확히 한 도메인 팩이 있고, 그 팩은 `cli` 스킬을 낸다", () => {
    const covered = Object.values(PACK_NAMESPACES).flat();
    expect([...covered].sort()).toEqual(["", ...NAMESPACES.map((ns) => ns.name)].sort());
    for (const pack of Object.keys(PACK_NAMESPACES)) {
      expect(packNames, pack).toContain(pack);
      const skill = join(PACKS, pack, "skills", "cli", "SKILL.md");
      expect(existsSync(skill), `${pack}:cli`).toBe(true);
      expect(frontmatter(readFileSync(skill, "utf8")).name, `${pack}:cli`).toBe("cli");
    }
  });

  test("도메인 팩의 `cli` 스킬은 제 네임스페이스의 커맨드를 하나도 빠뜨리지 않고 적는다", () => {
    const missing: string[] = [];
    for (const [pack, namespaces] of Object.entries(PACK_NAMESPACES)) {
      const text = readFileSync(join(PACKS, pack, "skills", "cli", "SKILL.md"), "utf8");
      for (const ns of allNamespaces().filter((candidate) => namespaces.includes(candidate.name))) {
        for (const cmd of ns.commands) {
          const named = new RegExp(`(^|[\\s\`/(|])${cmd.name}([\\s\`/|\\\\\\]]|$)`, "m").test(text);
          if (!named) missing.push(`${pack}:cli — ${ns.name ? `${ns.name} ` : ""}${cmd.name}`);
        }
      }
    }
    expect(missing).toEqual([]);
  });

  test("스킬 설명은 1024자, 본문은 500줄 이하다", () => {
    for (const doc of allDocuments.filter((candidate) => candidate.path.includes("/skills/"))) {
      expect((frontmatter(doc.text).description ?? "").length, doc.path).toBeLessThanOrEqual(1024);
      expect(doc.text.split("\n").length, doc.path).toBeLessThanOrEqual(500);
    }
  });
});

describe("팩 ↔ 레지스트리", () => {
  test("allowed-tools 의 soguem 커맨드는 있고, 바깥을 바꾸지 않는다", () => {
    const failures: string[] = [];
    for (const doc of allDocuments) {
      const allowed = frontmatter(doc.text)["allowed-tools"] ?? "";
      for (const match of allowed.matchAll(/Bash\(soguem ([a-z-]+)(?: ([a-z-]+))?:\*\)/g)) {
        const cmd = match[2] === undefined ? findCommand("", match[1]!) : findCommand(match[1]!, match[2]);
        const name = [match[1], match[2]].filter(Boolean).join(" ");
        if (cmd === undefined) failures.push(`${doc.path}: 없는 커맨드 ${name}`);
        else if (cmd.mutating) failures.push(`${doc.path}: 바깥을 바꾸는 커맨드를 허용 목록에 둠 ${name}`);
      }
    }
    expect(failures).toEqual([]);
  });

  test("문서에 적힌 soguem 호출은 있는 커맨드이고, 플래그는 그 커맨드가 받는 것이다", () => {
    const failures: string[] = [];
    for (const doc of allDocuments) {
      for (const line of invocations(doc.text)) {
        const argv = soguemArgv(line)?.map((word) => word.replace(/^\[+|\]+$/g, ""));
        if (argv === undefined || argv.length === 0) continue;
        if (/^[<…$]/.test(argv[0]!) || /^[<…$]/.test(argv[1] ?? "")) continue;
        if (argv.length === 1 && NAMESPACES.some((ns) => ns.name === argv[0])) continue;
        if (argv[1]?.includes("|")) argv[1] = argv[1].split("|")[0]!;
        const found = commandOf(argv);
        if (found === undefined) {
          failures.push(`${doc.path}: 없는 커맨드 — ${line}`);
          continue;
        }
        if (found.cmd.passthrough) continue;
        const specs = flagsOf(found.cmd, GLOBAL_FLAGS);
        const known = new Set(specs.flatMap((flag) => (flag.name.startsWith("no-") ? [flag.name, flag.name.slice(3)] : [flag.name])));
        const { flags } = parseArgv(argv, aliasesOf(specs), booleansOf(specs));
        const unknown = flags.keys().filter((key) => !known.has(key));
        if (unknown.length > 0) failures.push(`${doc.path}: soguem ${found.path} 에 없는 플래그 ${unknown.map((key) => `--${key}`).join(" ")} — ${line}`);
      }
    }
    expect(failures).toEqual([]);
  });
});
