import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { BUILTIN_MODULE_IDS } from "../shared/catalog.ts";
import { AGENT_KINDS } from "../shared/session/agent-protocol.ts";
import { describeViolations, layerViolations } from "./support/layers.ts";

const repoRoot = resolve(import.meta.dir, "..");
const folders = (path: string) => readdirSync(join(repoRoot, path), { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort();

describe("층 규칙", () => {
  test("import 가 층과 도는 자리를 거스르지 않는다", () => {
    expect(describeViolations(layerViolations(repoRoot))).toBe("");
  });

  test("서버와 클라이언트의 feature 폴더가 내장 명세의 모듈 id 와 하나씩 맞는다", () => {
    expect(folders("server/feature")).toEqual([...BUILTIN_MODULE_IDS].sort());
    expect(folders("client/feature")).toEqual([...BUILTIN_MODULE_IDS].sort());
  });
});

function sources(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return entry.name === "tests" ? [] : sources(path);
    return /\.ts$/.test(entry.name) && !/\.test\./.test(entry.name) ? [path] : [];
  });
}

function codeSources(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return entry.name === "tests" || entry.name === "node_modules" ? [] : codeSources(path);
    return /\.tsx?$/.test(entry.name) && !/\.test\./.test(entry.name) ? [path] : [];
  });
}

function cliSources(): string[] {
  const addons = join(repoRoot, "addons");
  return [
    ...sources(join(repoRoot, "tools", "src")),
    ...(existsSync(join(addons, "tools.ts")) ? [join(addons, "tools.ts")] : []),
    ...(existsSync(join(addons, "tools")) ? sources(join(addons, "tools")) : []),
  ];
}

describe("하나의 길", () => {
  test("CLI 는 서버를 부르는 입구 밖에서 바깥에 닿지 않는다", () => {
    const reach = /\bfetch\(|\bBun\.spawn|\bspawnSync\b|\bexecFile|node:child_process|\bBun\.serve\(/;
    const offenders = cliSources()
      .map((path) => path.slice(repoRoot.length + 1))
      .filter((path) => path !== "tools/src/app/client.ts")
      .filter((path) => readFileSync(join(repoRoot, path), "utf8").split("\n").some((line) => !/^\s*(\/\/|\*)/.test(line) && reach.test(line)));
    expect(offenders).toEqual([]);
  });

  test("게이트웨이와 바깥 서비스의 코드는 프로세스 전체를 바꾸지 않는다", () => {
    const rules: [RegExp, string, string[]][] = [
      [/\bprocess\.chdir\(/, "process.chdir", []],
      [/\bprocess\.env(\.\w+|\[[^\]]+\])\s*=(?!=)|\bdelete process\.env\b/, "env 쓰기", []],
      [/\bprocess\.exit\b/, "process.exit", []],
      [/\bprocess\.(stdout|stderr)\.write\b|\bconsole\.(log|info|warn|error)\(/, "프로세스 출력", ["server/core/data/integrations/core/io.ts"]],
      [/\bprocess\.cwd\(\)/, "process.cwd", ["server/core/data/integrations/core/call.ts"]],
    ];
    const offenders = ["server/core/gateway", "server/core/data/integrations"]
      .flatMap((folder) => sources(join(repoRoot, folder)))
      .map((path) => path.slice(repoRoot.length + 1))
      .flatMap((path) => {
        const lines = readFileSync(join(repoRoot, path), "utf8").split("\n").filter((line) => !/^\s*(\/\/|\*)/.test(line));
        return rules.filter(([pattern, , allowed]) => !allowed.includes(path) && lines.some((line) => pattern.test(line))).map(([, what]) => `${path}: ${what}`);
      });
    expect(offenders).toEqual([]);
  });
});

function screenSources(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return ["node_modules", "dist", "vendor"].includes(entry.name) ? [] : screenSources(path);
    return /\.tsx?$/.test(entry.name) ? [path] : [];
  });
}

describe("디자인 시스템", () => {
  const files = [...screenSources(join(repoRoot, "client")), ...(existsSync(join(repoRoot, "addons")) ? screenSources(join(repoRoot, "addons")) : [])];
  const code = (path: string) => readFileSync(path, "utf8").split("\n").filter((line) => !/^\s*(\/\/|\*|\/\*)/.test(line)).join("\n");

  test("걷어낸 디자인 시스템과 그 짝(StyleX·motion)을 가져오지 않는다", () => {
    const found = files.filter((path) => /from\s+["'](@astryxdesign\/|@stylexjs\/|motion(\/react)?["'])/.test(code(path)));
    expect(found.map((path) => path.slice(repoRoot.length + 1))).toEqual([]);
  });

  test("네이티브 <select> 를 쓰지 않는다 — 고르기는 kit 의 Select 다", () => {
    const found = files.filter((path) => path.endsWith(".tsx") && /<select[\s>]/.test(code(path)));
    expect(found.map((path) => path.slice(repoRoot.length + 1))).toEqual([]);
  });
});

describe("에이전트를 띄우는 길", () => {
  test("앱의 코드는 Agent SDK 를 가져오지 않고 claude -p 를 띄우지 않는다", () => {
    const sdk = /(?:\bfrom|\bimport|\brequire)\s*\(?\s*["']@anthropic-ai\/claude-agent-sdk["']/;
    const printMode = /["']-p["']|["']--print["']/;
    const roots = ["server", "client", "shared", "tools/src", "addons", "drivers"].map((path) => join(repoRoot, path)).filter((path) => existsSync(path));
    const offenders = roots.flatMap((root) => sources(root).filter((path) => !path.includes("/node_modules/")))
      .filter((path) => {
        const lines = readFileSync(path, "utf8").split("\n").filter((line) => !/^\s*(\/\/|\*)/.test(line));
        return lines.some((line) => sdk.test(line) || (/claude/.test(line) && printMode.test(line)));
      })
      .map((path) => path.slice(repoRoot.length + 1));
    expect(offenders).toEqual([]);
  });

  test("에이전트의 통신은 그 에이전트의 드라이버 폴더 밖으로 나오지 않는다", () => {
    const root = join(repoRoot, "drivers");
    const drivers = ["claude", "agy"];
    const offenders = sources(root).filter((path) => !path.includes("/node_modules/")).flatMap((path) => {
      const relative = path.slice(root.length + 1);
      const own = drivers.find((driver) => relative.startsWith(`${driver}/`));
      const imports = [...readFileSync(path, "utf8").matchAll(/from "(\.{1,2}\/[^"]+)"/g)].map((match) => join(path, "..", match[1]!).slice(root.length + 1));
      return imports.filter((target) => {
        const driver = drivers.find((name) => target.startsWith(`${name}/`));
        if (driver === undefined || driver === own) return false;
        if (target === `${driver}/agent.ts` && own === undefined) return false;
        return !relative.startsWith("tests/") && relative !== "index.ts";
      }).map((target) => `${relative} → ${target}`);
    });
    expect(offenders).toEqual([]);
  });

  test("드라이버 밖의 코드는 에이전트를 이름으로 가르지 않는다", () => {
    const literal = `["'\`](?:${AGENT_KINDS.join("|")})["'\`]`;
    const operand = "[\\w.?!]*(?:[aA]gent|[kK]ind)\\w*";
    const compared = new RegExp(`${operand}\\s*[!=]==?\\s*${literal}|${literal}\\s*[!=]==?\\s*${operand}|\\bcase\\s+${literal}\\s*:`);
    const drivers = AGENT_KINDS.map((kind) => join(repoRoot, "drivers", kind) + "/");
    const roots = ["server/core", "server/feature", "server/app", "client", "shared", "tools/src", "addons", "drivers"]
      .map((path) => join(repoRoot, path)).filter((path) => existsSync(path));
    const offenders = roots.flatMap((root) => codeSources(root))
      .filter((path) => !path.includes("/node_modules/") && !drivers.some((driver) => path.startsWith(driver)))
      .flatMap((path) => readFileSync(path, "utf8").split("\n").flatMap((line, index) => (
        !/^\s*(\/\/|\*|\/\*)/.test(line) && compared.test(line) ? [`${path.slice(repoRoot.length + 1)}:${index + 1}`] : []
      )));
    expect(offenders).toEqual([]);
  });
  test("이 묶음 밖의 코드는 연결의 능력으로 가르지 않는다", () => {
    const reads = /\.abilities\b|\bNO_SESSION_ABILITIES\b|\bSessionAbilities\b/;
    const roots = ["server/core", "server/feature", "server/app", "client", "shared", "tools/src", "addons"]
      .map((path) => join(repoRoot, path)).filter((path) => existsSync(path));
    const offenders = roots.flatMap((root) => codeSources(root))
      .filter((path) => !path.includes("/node_modules/"))
      .flatMap((path) => readFileSync(path, "utf8").split("\n").flatMap((line, index) => (
        !/^\s*(\/\/|\*|\/\*)/.test(line) && reads.test(line) ? [`${path.slice(repoRoot.length + 1)}:${index + 1}`] : []
      )));
    expect(offenders).toEqual([]);
  });
  test("에이전트의 연결은 세션의 코어만 짓는다 — 다른 코드는 정의의 connect 를 부르지 않는다", () => {
    const connects = /\.connect\(\s*[\w.]*[sS]pec\b|\.connect\([^)]*\bkind:\s*["'](?:new|resume|fork)["']/;
    const owner = join(repoRoot, "drivers", "session", "agent-session.ts");
    const roots = ["server", "client", "shared", "tools/src", "addons", "drivers"].map((path) => join(repoRoot, path)).filter((path) => existsSync(path));
    const offenders = roots.flatMap((root) => codeSources(root))
      .filter((path) => !path.includes("/node_modules/") && path !== owner)
      .flatMap((path) => readFileSync(path, "utf8").split("\n").flatMap((line, index) => (
        !/^\s*(\/\/|\*|\/\*)/.test(line) && connects.test(line) ? [`${path.slice(repoRoot.length + 1)}:${index + 1}`] : []
      )));
    expect(offenders).toEqual([]);
    expect(connects.test(readFileSync(owner, "utf8"))).toBe(true);
  });
  test("드라이버 밖의 코드는 런의 결과 봉투를 짓지도 풀지도 않는다", () => {
    const envelope = /\b(?:is_error|structured_output)\b/;
    const drivers = AGENT_KINDS.map((kind) => join(repoRoot, "drivers", kind) + "/");
    const roots = ["server", "client", "shared", "tools/src", "addons", "drivers"].map((path) => join(repoRoot, path)).filter((path) => existsSync(path));
    const offenders = roots.flatMap((root) => codeSources(root))
      .filter((path) => !path.includes("/node_modules/") && !drivers.some((driver) => path.startsWith(driver)))
      .flatMap((path) => readFileSync(path, "utf8").split("\n").flatMap((line, index) => (
        !/^\s*(\/\/|\*|\/\*)/.test(line) && envelope.test(line) ? [`${path.slice(repoRoot.length + 1)}:${index + 1}`] : []
      )));
    expect(offenders).toEqual([]);
    const result = /export interface AgentRunResult \{([\s\S]*?)\n\}/.exec(readFileSync(join(repoRoot, "drivers", "run", "agent-runner.ts"), "utf8"))?.[1] ?? "";
    expect([...result.matchAll(/^ {2}readonly (\w+)\??:/gm)].map((match) => match[1])).toEqual(["text", "structured", "failure", "exitCode", "stderr"]);
  });
  test("드라이버 밖의 코드는 한 에이전트의 도구 이름과 입력의 칸 이름을 모른다", () => {
    const words = /\b(?:invoke_subagent|run_command|send_command_input|browser_subagent|subagent_type|CommandLine|AbsolutePath|TargetFile|SearchPath|toolSummary)\b/;
    const drivers = AGENT_KINDS.map((kind) => join(repoRoot, "drivers", kind) + "/");
    const roots = ["server/core", "server/feature", "server/app", "client", "shared", "tools/src", "addons", "drivers"]
      .map((path) => join(repoRoot, path)).filter((path) => existsSync(path));
    const offenders = roots.flatMap((root) => codeSources(root))
      .filter((path) => !path.includes("/node_modules/") && !drivers.some((driver) => path.startsWith(driver)))
      .flatMap((path) => readFileSync(path, "utf8").split("\n").flatMap((line, index) => (
        !/^\s*(\/\/|\*|\/\*)/.test(line) && words.test(line) ? [`${path.slice(repoRoot.length + 1)}:${index + 1}`] : []
      )));
    expect(offenders).toEqual([]);
  });
});
