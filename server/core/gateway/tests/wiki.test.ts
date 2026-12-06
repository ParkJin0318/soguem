import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { runCli } from "../../../../tools/tests/support/cli.ts";
import { WIKI_OPERATIONS, WIKI_VAULT_FILE } from "../../../../tools/src/app/gateway/wiki.ts";
import { VAULT_RULES_FILE } from "../../../../shared/wiki/vault-rules.ts";
import { cleanupVaults, makeVault } from "../../data/integrations/tests/support/vault.ts";
import type { AppHost, AppModule } from "../../host/host.ts";
import { register } from "../wiki.ts";
import { inProcessGateway, type InProcessGateway } from "./support.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders();
let gateway: InProcessGateway;
let modules = new Map<string, AppModule>();

beforeAll(() => {
  gateway = inProcessGateway({ namespaces: [register], host: { module: ((name: string) => modules.get(name)) as AppHost["module"] } });
});

afterAll(() => gateway.restore());

afterEach(() => {
  cleanupVaults();
  gateway.calls.length = 0;
  modules = new Map();
});

describe("계약", () => {
  test("CLI 가 따로 든 값은 서버의 것과 같다", () => {
    expect(WIKI_VAULT_FILE).toBe(VAULT_RULES_FILE);
  });
});

describe("hook", () => {
  test("쪽 훅은 vault 의 쪽만 서버에 넘긴다 — 새 규칙 위반은 2, 같은 결과는 말없이", async () => {
    const vault = makeVault();
    const path = join(vault.root, "wiki", "concepts", "hybrid-search.html");
    writeFileSync(path, readFileSync(path, "utf8").replace("<p>", "<p><span>강조</span> "));
    const stdin = JSON.stringify({ session_id: `t-${Date.now()}`, tool_input: { file_path: path } });
    const first = await runCli(["wiki", "hook", "page", "--stdin"], { stdin });
    expect(first.code).toBe(2);
    expect(first.stdout).toBe("");
    expect(first.stderr).toContain("wiki/concepts/hybrid-search.html verify: 새 결과 error");
    expect(first.stderr).toContain("허용하지 않는 태그 <span>");
    expect(gateway.calls.map((call) => [call.operation, call.args])).toEqual([
      [WIKI_OPERATIONS.hookPage, { event: { session_id: JSON.parse(stdin).session_id, tool_input: { file_path: path } } }],
    ]);
    expect(await runCli(["wiki", "hook", "page", "--stdin"], { stdin })).toEqual({ code: 0, stdout: "", stderr: "" });
  });

  test("vault 밖의 파일·없는 파일이면 서버에 묻지 않고 0 이다", async () => {
    const outside = join(temp("wiki-gw-out-"), "a.html");
    writeFileSync(outside, "<p>x</p>");
    for (const file of [outside, join(tmpdir(), "nonexistent-wiki-gw", "a.html")]) {
      expect(await runCli(["wiki", "hook", "page", "--stdin"], { stdin: JSON.stringify({ tool_input: { file_path: file } }) })).toEqual({ code: 0, stdout: "", stderr: "" });
    }
    expect(await runCli(["wiki", "hook", "git", "--stdin"], { stdin: JSON.stringify({ cwd: temp("wiki-gw-plain-") }) })).toEqual({ code: 0, stdout: "", stderr: "" });
    expect(gateway.calls).toEqual([]);
  });
});

describe("에이전트를 밝힌 훅", () => {
  const REPORT = resolve(import.meta.dir, "..", "..", "..", "packs", "soguem-knowledge", "hooks", "agy-report.sh");
  let cache: string | undefined;
  const isolateCache = (): string => {
    cache = process.env.SOGUEM_CLI_CACHE_DIR;
    const dir = temp("wiki-gw-cache-");
    process.env.SOGUEM_CLI_CACHE_DIR = dir;
    return dir;
  };
  afterEach(() => {
    if (cache === undefined) delete process.env.SOGUEM_CLI_CACHE_DIR;
    else process.env.SOGUEM_CLI_CACHE_DIR = cache;
    cache = undefined;
  });

  test("고친 직후에 글을 싣지 못하는 에이전트 — 빈 답을 내고 글을 미뤘다가 다음 훅이 싣는다", async () => {
    const dir = isolateCache();
    const vault = makeVault();
    const path = join(vault.root, "wiki", "concepts", "hybrid-search.html");
    writeFileSync(path, readFileSync(path, "utf8").replace("<p>", "<p><span>강조</span> "));
    const conversation = `c-${Date.now()}`;
    const stdin = JSON.stringify({ conversationId: conversation, hookEventName: "PostToolUse", toolCall: { name: "write_file", args: { Path: path, Content: "…" } } });
    expect(await runCli(["wiki", "hook", "page", "--stdin", "--agent", "agy"], { stdin })).toEqual({ code: 0, stdout: "{}\n", stderr: "" });
    expect(gateway.calls.map((call) => call.operation)).toEqual([WIKI_OPERATIONS.hookAgent]);
    const pending = join(dir, "wiki-hook", `${conversation}.txt`);
    expect(readFileSync(pending, "utf8")).toContain("허용하지 않는 태그 <span>");

    const report = await runCli(["wiki", "hook", "report", "--stdin", "--agent", "agy", "--key", conversation], { stdin: JSON.stringify({ conversationId: conversation }) });
    expect(report.code).toBe(0);
    const injected = (JSON.parse(report.stdout) as { injectSteps: { systemMessage: { systemMessage: string } }[] }).injectSteps[0]!.systemMessage.systemMessage;
    expect(injected).toContain("wiki/concepts/hybrid-search.html verify: 새 결과 error");
    expect(existsSync(pending)).toBe(false);
    expect((await runCli(["wiki", "hook", "report", "--stdin", "--agent", "agy", "--key", conversation], { stdin: "{}" })).stdout).toBe("{}\n");
  });

  test("그 자리에서 싣는 에이전트는 미루지 않는다 — 에이전트를 밝혀도 같은 답이다", async () => {
    const dir = isolateCache();
    const vault = makeVault();
    const path = join(vault.root, "wiki", "concepts", "hybrid-search.html");
    writeFileSync(path, readFileSync(path, "utf8").replace("<p>", "<p><span>강조</span> "));
    const reply = await runCli(["wiki", "hook", "page", "--stdin", "--agent", "claude"], { stdin: JSON.stringify({ session_id: `t-${Date.now()}`, tool_input: { file_path: path } }) });
    expect(reply.code).toBe(2);
    expect(reply.stderr).toContain("허용하지 않는 태그 <span>");
    expect(existsSync(join(dir, "wiki-hook"))).toBe(false);
  });

  test("파일을 쓴 호출이 아니거나 vault 밖이면 서버에 묻지 않는다", async () => {
    isolateCache();
    const outside = join(temp("wiki-gw-out-"), "a.html");
    writeFileSync(outside, "<p>x</p>");
    const stdin = JSON.stringify({ conversationId: "c", toolCall: { name: "write_file", args: { Path: outside } }, cwd: temp("wiki-gw-cwd-") });
    expect(await runCli(["wiki", "hook", "page", "--stdin", "--agent", "agy"], { stdin })).toEqual({ code: 0, stdout: "", stderr: "" });
    expect(gateway.calls).toEqual([]);
  });

  test("팩의 PostInvocation 훅 스크립트 — 미뤄 둔 글이 없으면 CLI 를 부르지 않고 빈 답을 낸다", async () => {
    const dir = isolateCache();
    const bin = join(temp("wiki-gw-bin-"), "soguem");
    writeFileSync(bin, "#!/bin/sh\ncat >/dev/null\nprintf 'CALLED %s\\n' \"$*\"\n");
    chmodSync(bin, 0o755);
    const run = async (input: string): Promise<string> => {
      const child = Bun.spawn(["sh", REPORT], { stdin: new Blob([input]), stdout: "pipe", env: { ...process.env, SOGUEM_CLI_CACHE_DIR: dir, SOGUEM_CLI_BIN: bin } });
      return (await new Response(child.stdout).text()).trim();
    };
    const input = JSON.stringify({ artifactDirectoryPath: "/x", conversationId: "2b2a297c-c402-4342-b584-d5c43a6e2741", hookEventName: "PostInvocation" });
    expect(await run(input)).toBe("{}");
    expect(await run("{}")).toBe("{}");
    mkdirSync(join(dir, "wiki-hook"), { recursive: true });
    writeFileSync(join(dir, "wiki-hook", "2b2a297c-c402-4342-b584-d5c43a6e2741.txt"), "고칠 것\n");
    expect(await run(input)).toBe("CALLED wiki hook report --stdin --agent agy --key 2b2a297c-c402-4342-b584-d5c43a6e2741");
  });
});

describe("파이썬 도구", () => {
  const saved = { UV: process.env.UV, cache: process.env.SOGUEM_CLI_CACHE_DIR };
  beforeAll(() => {
    const bin = temp("wiki-gw-uv-");
    writeFileSync(join(bin, "uv"), [
      "#!/bin/sh",
      "shift 6",
      'if [ "$1" = "--help" ]; then echo usage; exit 0; fi',
      'printf "cwd=%s\\nargs=%s\\n" "$PWD" "$*"',
      "printf '  쪽 1/2\\r  쪽 2/2\\r\\n' >&2",
      "printf '끝\\n' >&2",
      "exit 3",
      "",
    ].join("\n"), { mode: 0o755 });
    process.env.UV = join(bin, "uv");
    process.env.SOGUEM_CLI_CACHE_DIR = temp("wiki-gw-cache-");
  });

  afterAll(() => {
    for (const [key, value] of [["UV", saved.UV], ["SOGUEM_CLI_CACHE_DIR", saved.cache]] as const) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  });

  test("extract 는 인자를 그대로 넘겨 CLI 의 작업 폴더에서 돌리고, stderr 는 진행 줄로·stdout 과 종료 코드는 그대로 낸다", async () => {
    const out = await runCli(["wiki", "extract", "slides.pptx", "--out-dir", "./out", "--pages", "1-3"]);
    expect(out.code).toBe(3);
    expect(out.stdout).toBe(`cwd=${process.cwd()}\nargs=slides.pptx --out-dir ./out --pages 1-3\n`);
    expect(out.stderr).toBe("  쪽 1/2\n  쪽 2/2\n끝\n");
    expect(gateway.calls.map((call) => [call.operation, call.args])).toEqual([[WIKI_OPERATIONS.extract, { args: ["slides.pptx", "--out-dir", "./out", "--pages", "1-3"] }]]);
    expect((await runCli(["wiki", "transcribe", "-q", "a.m4a", "--out-dir", "w01"])).stderr).toBe("");
  });

  test("setup 은 고른 도구의 환경을 갖추며 진행 줄을 흘리고, 바깥 명령이 있는지 적는다", async () => {
    const out = await runCli(["wiki", "setup", "--only", "web"]);
    expect(out.code).toBe(0);
    expect(out.stderr).toBe("▸ 웹 원본 넣기 환경\n");
    const lines = out.stdout.trimEnd().split("\n");
    expect(lines[0]).toStartWith(`스크립트 ${join(process.env.SOGUEM_CLI_CACHE_DIR!, "wiki-tools")}`);
    expect(lines[1]).toBe("ingest_helper  웹 원본 넣기 환경 갖춤");
    expect(lines.slice(2).map((line) => line.replace(/^(있음|없음) {2}/, "")).map((line) => line.split(" — ")[0])).toEqual(["LibreOffice", "pandoc", "poppler", "ffmpeg"]);
  });
});
