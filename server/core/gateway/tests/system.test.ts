import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { supportDirectory } from "../../data/paths.ts";
import { allNamespaces } from "../../../../tools/src/registry.ts";
import { setAppTransport } from "../../../../tools/src/app/client.ts";
import { runCli } from "../../../../tools/tests/support/cli.ts";
import { sandbox, withEnv, type Sandbox } from "../../../../tools/tests/support/sandbox.ts";
import { AppUnavailableError } from "../../../../shared/protocol/cli-errors.ts";
import { CLI_PROTOCOL } from "../../../../shared/protocol/daemon.ts";
import { doctorEnvSnapshot, type DoctorCheck } from "../../../../tools/src/app/gateway/system.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import type { AppHost } from "../../host/host.ts";
import { register, shellCheck, voiceSkillPath } from "../system.ts";
import { serverPacksRoot } from "../../session/packs.ts";
import { inProcessGateway, type InProcessGateway } from "./support.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders();

let box: Sandbox;
let gateway: InProcessGateway;

beforeAll(() => {
  gateway = inProcessGateway({ namespaces: [register] });
});
afterAll(() => gateway.restore());
beforeEach(() => {
  box = sandbox();
});
afterEach(() => {
  box.restore();
  gateway.calls.length = 0;
});

const entries = allNamespaces().flatMap((ns) => ns.commands.map((cmd) => ({ ns, cmd, path: ns.name === "" ? cmd.name : `${ns.name} ${cmd.name}` })));

describe("doctor", () => {
  test("env 는 실패가 없으면 0 으로 끝나고, --format json 은 항목 배열이다. 맨 앞은 진단한 서버다", async () => {
    const text = await runCli(["doctor", "env"]);
    expect(text.code).toBe(0);
    expect(text.stdout).toContain(`cache=${box.cacheDir}`);
    expect(text.stdout).toMatch(new RegExp(`✔ server +pid ${process.pid} · ${supportDirectory()}\n`));
    expect(text.stdout).toEndWith("모든 검사 통과 (건너뜀 0)\n");
    const json = await runCli(["doctor", "env", "--format", "json"]);
    expect(json.code).toBe(0);
    const rows = JSON.parse(json.stdout) as DoctorCheck[];
    expect(rows.map((r) => r.name)).toEqual(["server", "protocol", "env.shell", "runtime", "proxy", "tls", "paths", "tools"]);
    expect(rows[1]).toEqual({ name: "protocol", status: "ok", detail: `계약 판 ${CLI_PROTOCOL} (서버·CLI 같음)` });
    expect(rows[2]?.status).toBe("ok");
    expect(gateway.calls.map((call) => [call.operation, call.args])).toEqual([
      ["system.doctor", { group: "env", shell: doctorEnvSnapshot(process.env) }], ["system.doctor", { group: "env", shell: doctorEnvSnapshot(process.env) }],
    ]);
  });

  test("실패한 항목이 있으면 종료 코드 1 이다", async () => {
    writeFileSync(join(box.cacheDir, "..", "file"), "");
    await withEnv({ SOGUEM_CLI_CACHE_DIR: join(box.cacheDir, "..", "file", "cache") }, async () => {
      const { code, stdout } = await runCli(["doctor", "env"]);
      expect(code).toBe(1);
      expect(stdout).toEndWith("실패 1건 · 건너뜀 0\n");
    });
  });

  test("모르는 그룹은 검사하지 않고 고를 수 있는 그룹을 알린다", async () => {
    const { code, stdout, stderr } = await runCli(["doctor", "모르는그룹"]);
    expect([code, stdout]).toEqual([1, ""]);
    expect(stderr).toBe("error: 알 수 없는 검사 그룹: 모르는그룹\nhint:  env 중 하나입니다.\n");
  });

  test("서버에 닿지 않으면 그것을 검사 한 줄로 그리고 그 오류의 종료 코드(4)로 끝난다", async () => {
    setAppTransport(async () => {
      throw new AppUnavailableError("soguem 서버가 떠 있지 않습니다 (/tmp/x)", "soguem server start 를 실행하세요.");
    });
    try {
      const text = await runCli(["doctor"]);
      expect(text).toEqual({
        code: 4,
        stdout: "✖ server  soguem 서버가 떠 있지 않습니다 (/tmp/x)\n          → soguem server start 를 실행하세요.\n\n실패 1건 · 건너뜀 0\n",
        stderr: "",
      });
      const json = await runCli(["doctor", "--format", "json"]);
      expect(json.code).toBe(4);
      expect(JSON.parse(json.stdout)).toEqual([
        { name: "server", status: "fail", detail: "soguem 서버가 떠 있지 않습니다 (/tmp/x)", hint: "soguem server start 를 실행하세요." },
      ]);
    } finally {
      gateway = inProcessGateway({ namespaces: [register] });
    }
  });
});

describe("doctor 의 셸 비교", () => {
  test("셸에만 있거나 값이 다른 이름을 알리고 프록시의 계정은 가린다", () => {
    const shell = doctorEnvSnapshot({ https_proxy: "http://me:secret@proxy.test:8080", SOGUEM_CLI_CA_BUNDLE: "/etc/ca.pem" });
    expect(shell).toEqual({ HTTPS_PROXY: "http://me:secret@proxy.test:8080", SOGUEM_CLI_CA_BUNDLE: "/etc/ca.pem" });
    const check = shellCheck(shell, { HTTPS_PROXY: "http://other.test:3128" });
    expect(check).toMatchObject({ name: "env.shell", status: "warn" });
    expect(check.detail).toBe("HTTPS_PROXY 셸 http://***@proxy.test:8080 · 서버 http://other.test:3128, SOGUEM_CLI_CA_BUNDLE 셸에만 있음");
    expect(check.hint).toContain("launchctl setenv <이름> <값>");
    expect(JSON.stringify(check)).not.toContain("secret");
  });

  test("같으면 견준 이름을, 셸에 건 것이 없으면 없다고 알린다. 이 서버가 모르는 이름은 견주지 않는다", () => {
    const env = { HTTPS_PROXY: "http://proxy.test:8080", SOGUEM_CLI_CA_BUNDLE: "/etc/ca.pem" };
    expect(shellCheck({ ...doctorEnvSnapshot(env), SOGUEM_CLI_NEW_THING: "1" }, env)).toEqual({
      name: "env.shell", status: "ok", detail: "셸과 서버가 같습니다 (HTTPS_PROXY, SOGUEM_CLI_CA_BUNDLE)",
    });
    expect(shellCheck({}, env)).toEqual({ name: "env.shell", status: "ok", detail: "셸에 건 프록시·CA env 가 없습니다" });
  });
});

describe("commands", () => {
  interface Listed {
    namespace: string;
    commands: {
      name: string;
      usage: string;
      mutating: boolean;
      writesApp: boolean;
      flags: { name: string; type: string; alias?: string; required?: boolean; choices?: string[]; default?: string }[];
    }[];
  }

  test("--format json 은 레지스트리의 모든 커맨드와 플래그 선언(별칭·필수·선택지·기본값)을 싣는다", async () => {
    const { code, stdout } = await runCli(["commands", "--format", "json", "--no-spool"]);
    expect(code).toBe(0);
    const listed = (JSON.parse(stdout) as Listed[]).flatMap((ns) => ns.commands);
    expect(listed.map((c) => c.name)).toEqual(entries.map((e) => e.path));
    for (const { cmd, path } of entries) {
      const row = listed.find((c) => c.name === path)!;
      expect([row.usage, row.mutating, row.writesApp], path).toEqual([cmd.usage, cmd.mutating ?? false, cmd.writesApp ?? false]);
      expect(row.flags.map((f) => f.name), path).toEqual((cmd.flags ?? []).map((f) => f.name));
    }
    const flag = (path: string, name: string) => listed.find((c) => c.name === path)!.flags.find((f) => f.name === name)!;
    expect(flag("meeting show", "part")).toMatchObject({ type: "string", default: "summary", choices: expect.arrayContaining(["summary"]) });
    expect(Object.keys(flag("meeting show", "part")).sort()).toEqual(["choices", "default", "description", "name", "type"]);
  });

  test("기본 출력은 네임스페이스마다 머리 한 줄과 커맨드 줄이고 쓰기 커맨드에 표시를 단다", async () => {
    const { code, stdout } = await runCli(["commands", "--no-spool"]);
    expect(code).toBe(0);
    expect(stdout).toStartWith("# (최상위) — 최상위 커맨드\n");
    expect(stdout).toContain("# meeting — ");
    expect(stdout).toMatch(/soguem meeting delete .* \[쓰기\]\n/);
  });

  test("임계를 넘는 JSON 은 캐시 폴더의 스풀 파일로 가고 stdout 에는 요약과 경로만 남는다", async () => {
    const { code, stdout } = await runCli(["commands", "--format", "json", "--spool-threshold", "50"]);
    expect(code).toBe(0);
    const path = /: (\S+\.json)\n/.exec(stdout)?.[1];
    expect(path).toStartWith(join(box.cacheDir, "out", "commands-"));
    expect(stdout).toStartWith(`${entries.length}개 커맨드\n출력이 커서 파일로 저장했습니다`);
    expect(JSON.parse(readFileSync(path!, "utf8"))).toBeArray();
  });
});

describe("permissions", () => {
  test("쓰기 커맨드를 뺀 나머지를 Bash 규칙으로 낸다", async () => {
    const { code, stdout } = await runCli(["permissions", "--format", "json"]);
    expect(code).toBe(0);
    const rules = JSON.parse(stdout) as string[];
    const expected = entries
      .filter(({ cmd }) => !cmd.mutating && !cmd.writesApp)
      .map(({ path }) => `Bash(soguem ${path}:*)`);
    expect(rules).toEqual(expected);
    expect(rules).toContain("Bash(soguem doctor:*)");
    expect(rules).not.toContain("Bash(soguem meeting delete:*)");
  });

  test("기본 출력은 한 줄에 규칙 하나다", async () => {
    const json = JSON.parse((await runCli(["permissions", "--format", "json"])).stdout) as string[];
    expect((await runCli(["permissions"])).stdout).toBe(`${json.join("\n")}\n`);
  });

  test("commands·permissions 는 CLI 의 레지스트리만 본다 — 서버를 부르지 않는다", async () => {
    await runCli(["permissions"]);
    await runCli(["commands", "--no-spool"]);
    expect(gateway.calls).toEqual([]);
  });
});

describe("voice", () => {
  const host = { settings: newIntegrationSettings() };
  let voiced: InProcessGateway;
  beforeAll(() => {
    voiced = inProcessGateway({ namespaces: [register], host: host as Partial<AppHost> });
  });
  afterAll(() => voiced.restore());

  test("말투 스킬이 비었으면 skill·path 가 null 이고 글은 비었다고 알린다", async () => {
    host.settings = newIntegrationSettings({ voiceSkill: "  " });
    expect(JSON.parse((await runCli(["voice", "--format", "json"])).stdout)).toEqual({ skill: null, path: null });
    expect((await runCli(["voice"])).stdout).toContain("말투 스킬 없음");
  });

  test("팩 스킬은 세션이 싣는 팩의 <플러그인>/skills/<이름> 에서 찾고 설정의 soguem 레포는 보지 않는다", async () => {
    const repo = temp("voice-repo-");
    mkdirSync(join(repo, "server", "packs", "soguem", "skills", "cli"), { recursive: true });
    writeFileSync(join(repo, "server", "packs", "soguem", "skills", "cli", "SKILL.md"), "");
    host.settings = newIntegrationSettings({ voiceSkill: "soguem:cli", soguemRepoPath: repo });
    expect(JSON.parse((await runCli(["voice", "--format", "json"])).stdout)).toEqual({ skill: "soguem:cli", path: join(serverPacksRoot(), "soguem", "skills", "cli") });
    host.settings = newIntegrationSettings({ voiceSkill: "soguem:missing", soguemRepoPath: repo });
    expect((await runCli(["voice"])).stdout).toBe("soguem:missing\n(폴더를 찾지 못했습니다)\n");
  });

  test("맨 이름은 전역 스킬 폴더에서, 플러그인 이름은 팩 폴더에서 찾는다", () => {
    const home = temp("voice-home-");
    mkdirSync(join(home, ".claude", "skills", "my-tone"), { recursive: true });
    writeFileSync(join(home, ".claude", "skills", "my-tone", "SKILL.md"), "");
    const packs = temp("voice-packs-");
    mkdirSync(join(packs, "acme", "skills", "tone"), { recursive: true });
    writeFileSync(join(packs, "acme", "skills", "tone", "SKILL.md"), "");
    expect(voiceSkillPath("my-tone", home, packs)).toBe(join(home, ".claude", "skills", "my-tone"));
    expect(voiceSkillPath("other", home, packs)).toBeNull();
    expect(voiceSkillPath("acme:tone", home, packs)).toBe(join(packs, "acme", "skills", "tone"));
    expect(voiceSkillPath("acme:missing", home, packs)).toBeNull();
    mkdirSync(join(home, ".agents", "skills", "agy-tone"), { recursive: true });
    writeFileSync(join(home, ".agents", "skills", "agy-tone", "SKILL.md"), "");
    mkdirSync(join(home, ".agents", "skills", "my-tone"), { recursive: true });
    writeFileSync(join(home, ".agents", "skills", "my-tone", "SKILL.md"), "");
    expect(voiceSkillPath("agy-tone", home, packs)).toBe(join(home, ".agents", "skills", "agy-tone"));
    expect(voiceSkillPath("my-tone", home, packs)).toBe(join(home, ".claude", "skills", "my-tone"));
  });
});
