import { afterEach, describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ProcessResult, ProcessRunning } from "../../core/data/process-runner.ts";
import { controlSocketPath, folderKey, serviceLabel, SERVER_SERVICE } from "../../../shared/protocol/server.ts";
import { ensureService, installCliLauncher, installRuntime, plistEnvironmentValue, plistText, removeService, runtimeBuild, runtimeExecutable, serviceSpec } from "../service.ts";
import { findPostgres } from "../../core/data/postgres/distribution.ts";
import { serverCliPath, serverLabel } from "../../core/data/paths.ts";

const roots: string[] = [];
afterEach(() => { for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true }); });

function root(): string {
  const dir = mkdtempSync(join(tmpdir(), "inv-service-"));
  roots.push(dir);
  return dir;
}

function resources(at: string, main = "console.log(1)"): string {
  const dir = join(at, "soguem.app", "Contents", "Resources");
  mkdirSync(join(dir, "bin"), { recursive: true });
  mkdirSync(join(dir, "server"), { recursive: true });
  mkdirSync(join(dir, "meeting", "resources"), { recursive: true });
  mkdirSync(join(dir, "bin", "soguem-server.app", "Contents", "MacOS"), { recursive: true });
  writeFileSync(join(dir, "bin", "soguem-server.app", "Contents", "MacOS", "soguem-server"), "bun");
  writeFileSync(join(dir, "bin", "soguem-server.app", "Contents", "Info.plist"), "plist");
  writeFileSync(join(dir, "bin", "meeting-audio"), "helper");
  writeFileSync(join(dir, "server", "main.js"), main);
  mkdirSync(join(dir, "cli"), { recursive: true });
  writeFileSync(join(dir, "cli", "soguem.js"), "// cli");
  writeFileSync(join(dir, "meeting", "resources", "a.py"), "print()");
  writeFileSync(join(dir, "build.json"), "{}");
  return dir;
}

const EIO = { exitCode: 5, stdout: "", stderr: "Bootstrap failed: 5: Input/output error\nTry re-running the command as root for richer errors.\n" };

class Launchctl implements ProcessRunning {
  readonly calls: string[][] = [];
  loaded = false;
  linger = 0;
  bootstrapFailures: ProcessResult[] = [];
  private lingering = 0;
  async run(executable: string, args: string[]): Promise<ProcessResult> {
    this.calls.push([executable, ...args]);
    const ok = { exitCode: 0, stdout: "", stderr: "" };
    switch (args[0]) {
      case "print":
        if (this.lingering > 0) { this.lingering -= 1; return ok; }
        return { exitCode: this.loaded ? 0 : 113, stdout: "", stderr: "" };
      case "bootout":
        if (!this.loaded) return { exitCode: 3, stdout: "", stderr: "Boot-out failed: 3: No such process\n" };
        this.loaded = false;
        this.lingering = this.linger;
        return ok;
      case "bootstrap":
        if (this.lingering > 0) return EIO;
        if (this.bootstrapFailures.length > 0) return this.bootstrapFailures.shift()!;
        this.loaded = true;
        return ok;
      default:
        return ok;
    }
  }
  verbs(): string[] {
    return this.calls.map((call) => call[1]!);
  }
}

describe("자리와 이름", () => {
  test("실데이터 폴더의 서버만 맨 이름이고 나머지는 폴더 열쇠를 붙인다", () => {
    expect(serviceLabel("/Users/a/Library/Application Support/soguem", "/Users/a/Library/Application Support/soguem")).toBe(SERVER_SERVICE);
    expect(serviceLabel("/tmp/x", "/live")).toBe(`${SERVER_SERVICE}.${folderKey("/tmp/x")}`);
    expect(folderKey("/tmp/x")).toMatch(/^[0-9a-f]{8}$/);
  });

  test("제어 소켓은 데이터 폴더 안에 두고, 경로가 소켓 상한을 넘으면 임시 폴더에 둔다", () => {
    expect(controlSocketPath("/Users/a/inv", "/tmp/")).toBe("/Users/a/inv/server.sock");
    const long = `/Users/a/${"x".repeat(120)}`;
    expect(controlSocketPath(long, "/var/T/")).toBe(`/var/T/soguem-server-${folderKey(long)}.sock`);
  });
});

describe("실행본", () => {
  test("번들의 서버를 해시 이름 폴더로 복사하고 current 가 가리킨다 — 같은 실행본은 다시 복사하지 않는다", () => {
    const at = root();
    const home = join(at, "home");
    const from = resources(at);
    const { build, directory } = installRuntime(from, home);
    expect(build).toBe(runtimeBuild(join(from, "server", "main.js")));
    expect(readlinkSync(join(home, "server", "current"))).toBe(build);
    expect(readFileSync(join(directory, "bin", "meeting-audio"), "utf8")).toBe("helper");
    expect(existsSync(join(directory, "meeting", "resources", "a.py"))).toBe(true);
    expect(JSON.parse(readFileSync(join(directory, "bundle.json"), "utf8"))).toEqual({ app: join(at, "soguem.app") });
    expect(readFileSync(join(directory, "cli", "soguem.js"), "utf8")).toBe("// cli");
    writeFileSync(join(directory, "marker"), "kept");
    installRuntime(from, home);
    expect(existsSync(join(directory, "marker"))).toBe(true);
  });

  test("번들의 표식 파일이 실행본의 이름이고 팩도 함께 깐다 — 서버 코드가 같아도 팩·CLI 가 바뀐 빌드는 새 실행본이다", () => {
    const at = root();
    const home = join(at, "home");
    const from = resources(at);
    mkdirSync(join(from, "packs", "soguem", ".claude-plugin"), { recursive: true });
    writeFileSync(join(from, "packs", "soguem", ".claude-plugin", "plugin.json"), "{}");
    writeFileSync(join(from, "server", "build-id"), "0123456789ab\n");
    const first = installRuntime(from, home);
    expect(first.build).toBe("0123456789ab");
    expect(runtimeBuild(join(home, "server", "current", "main.js"))).toBe("0123456789ab");
    expect(existsSync(join(home, "server", "current", "packs", "soguem", ".claude-plugin", "plugin.json"))).toBe(true);
    writeFileSync(join(from, "server", "build-id"), "ba9876543210");
    expect(installRuntime(from, home).build).toBe("ba9876543210");
    expect(readlinkSync(join(home, "server", "current"))).toBe("ba9876543210");
    writeFileSync(join(from, "server", "build-id"), "../escape");
    const main = readFileSync(join(from, "server", "main.js"));
    expect(installRuntime(from, home).build).toBe(createHash("sha256").update(main).digest("hex").slice(0, 12));
  });

  test("서버 앱은 빌드 폴더 밖 한 자리다 — 빌드가 바뀌어도 같은 파일이면 그대로 두고, 하나라도 다르면 통째로 옮겨 바꾼다", () => {
    const at = root();
    const home = join(at, "home");
    const executable = runtimeExecutable(home);
    expect(executable).toBe(join(home, "server", "bin", "soguem-server.app", "Contents", "MacOS", "soguem-server"));

    const first = installRuntime(resources(join(at, "a"), "console.log('a')"), home);
    expect(existsSync(join(first.directory, "bin", "soguem-server.app"))).toBe(false);
    expect(readFileSync(executable, "utf8")).toBe("bun");
    const kept = statSync(executable).ino;

    installRuntime(resources(join(at, "b"), "console.log('b')"), home);
    expect(statSync(executable).ino).toBe(kept);

    const next = resources(join(at, "c"), "console.log('c')");
    writeFileSync(join(next, "bin", "soguem-server.app", "Contents", "Info.plist"), "plist 2");
    mkdirSync(join(home, "server", "bin", "soguem-server.app.123.old"));
    installRuntime(next, home);
    expect(readFileSync(join(home, "server", "bin", "soguem-server.app", "Contents", "Info.plist"), "utf8")).toBe("plist 2");
    expect(statSync(executable).ino).not.toBe(kept);
    expect(readdirSync(join(home, "server", "bin"))).toEqual(["soguem-server.app"]);
  });

  test("번들에 서버 앱이 없으면 깔지 않고 멈춘다", () => {
    const at = root();
    const from = resources(at);
    rmSync(join(from, "bin", "soguem-server.app"), { recursive: true });
    expect(() => installRuntime(from, join(at, "home"))).toThrow("번들에 서버 앱이 없습니다");
  });

  test("번들의 데이터베이스 실행본을 판의 열쇠 자리로 깔고, 다 짓지 않은 자리는 깔지 않는다", () => {
    const at = root();
    const home = join(at, "home");
    const from = resources(at);
    const postgres = join(from, "postgres");
    mkdirSync(join(postgres, "bin"), { recursive: true });
    mkdirSync(join(postgres, "lib"), { recursive: true });
    writeFileSync(join(postgres, "bin", "postgres"), "pg");
    writeFileSync(join(postgres, "lib", "libpq.5.dylib"), "pq");
    writeFileSync(join(postgres, ".key"), "pg-test-key\n");
    installRuntime(from, home);
    expect(existsSync(join(home, "postgres"))).toBe(false);
    writeFileSync(join(postgres, ".complete"), "");
    installRuntime(from, home);
    expect(readFileSync(join(home, "postgres", "pg-test-key", "bin", "postgres"), "utf8")).toBe("pg");
    expect(findPostgres(home, { SOGUEM_POSTGRES: join(home, "postgres", "pg-test-key") })?.key).toBe("pg-test-key");
  });

  test("레포 서버는 실행본이 없으면 빌드 스크립트를 돌리고, 지어도 없으면 멈춘다", async () => {
    const at = root();
    const seams = { runner: { run: async () => ({ exitCode: 0, stdout: "", stderr: "" }) } as never, uid: 501, launchAgents: join(at, "agents") };
    const built: string[] = [];
    await expect(ensureService({ home: join(at, "home"), source: { kind: "repo", root: "/repo", bun: "bun" } }, {
      ...seams, findPostgres: () => undefined, buildPostgres: (script) => { built.push(script); return 0; },
    })).rejects.toThrow("PostgreSQL 실행본을 짓지 못했습니다");
    expect(built).toEqual(["/repo/scripts/build-postgres.sh"]);
  });

  test("새 실행본을 깔면 지금 것과 바로 앞의 것만 남긴다 — 앞의 것으로 아직 서버가 돈다", () => {
    const at = root();
    const home = join(at, "home");
    const builds = ["a", "b", "c"].map((text) => installRuntime(resources(join(at, text), `console.log("${text}")`), home).build);
    expect(readdirSync(join(home, "server")).sort()).toEqual([builds[1]!, builds[2]!, "bin", "current"].sort());
    expect(readlinkSync(join(home, "server", "current"))).toBe(builds[2]!);
  });
});

function echoExecutable(path: string): void {
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, '#!/bin/sh\necho "home=$SOGUEM_CLI_APP_HOME"\nfor a in "$@"; do echo "arg=$a"; done\n');
  chmodSync(path, 0o755);
}

function runCli(path: string, args: string[], env: Record<string, string> = {}) {
  const proc = Bun.spawnSync([path, ...args], { env: { PATH: "/usr/bin:/bin", ...env }, stdout: "pipe", stderr: "pipe" });
  return { code: proc.exitCode, out: proc.stdout.toString().trim().split("\n"), err: proc.stderr.toString() };
}

describe("CLI", () => {
  test("번들 서버의 CLI 는 빌드와 무관한 한 자리에서 current 의 CLI 를 서버 앱의 bun 으로 돌리고 이 데이터 폴더의 서버에 붙는다", () => {
    const home = join(root(), "Application Support", "it's");
    installCliLauncher(home, { kind: "bundle", resources: "/R" });
    echoExecutable(runtimeExecutable(home));
    mkdirSync(join(home, "server", "current", "cli"), { recursive: true });
    writeFileSync(join(home, "server", "current", "cli", "soguem.js"), "");
    const cli = serverCliPath(home);
    expect(statSync(cli).mode & 0o777).toBe(0o755);
    expect(runCli(cli, ["conf", "get", "A 1"])).toEqual({
      code: 0, out: [`home=${home}`, `arg=${join(home, "server", "current", "cli", "soguem.js")}`, "arg=conf", "arg=get", "arg=A 1"], err: "",
    });
    expect(runCli(cli, ["doctor"], { SOGUEM_CLI_APP_HOME: "/dev-home" }).out[0]).toBe("home=/dev-home");
  });

  test("CLI 를 싣지 않은 실행본이면 까닭과 할 일을 알리고 127 로 끝난다 — 그 전 빌드로 되돌아간 앱", () => {
    const home = join(root(), "home");
    installCliLauncher(home, { kind: "bundle", resources: "/R" });
    echoExecutable(runtimeExecutable(home));
    const result = runCli(serverCliPath(home), ["doctor"]);
    expect(result.code).toBe(127);
    expect(result.err).toContain("이 서버 실행본에는 soguem CLI 가 없습니다");
    expect(result.err).toContain("soguem 앱을 다시 설치");
  });

  test("레포 서버의 CLI 는 그 레포의 소스를 bun 으로 돌린다", () => {
    const at = root();
    const home = join(at, "home");
    const bun = join(at, "bin", "bun");
    echoExecutable(bun);
    installCliLauncher(home, { kind: "repo", root: "/repo", bun });
    expect(runCli(serverCliPath(home), ["work", "list"]).out).toEqual([`home=${home}`, "arg=/repo/tools/src/cli.ts", "arg=work", "arg=list"]);
  });

  test("같은 글이면 다시 쓰지 않고, 다르면 옮겨 바꾼다 — 도는 CLI 가 반쯤 쓴 파일을 읽지 않는다", () => {
    const home = join(root(), "home");
    installCliLauncher(home, { kind: "bundle", resources: "/R" });
    const cli = serverCliPath(home);
    const first = statSync(cli).ino;
    installCliLauncher(home, { kind: "bundle", resources: "/other" });
    expect(statSync(cli).ino).toBe(first);
    installCliLauncher(home, { kind: "repo", root: "/repo", bun: "/bin/bun" });
    expect(statSync(cli).ino).not.toBe(first);
    expect(readFileSync(cli, "utf8")).toContain("/repo/tools/src/cli.ts");
    expect(readdirSync(join(home, "server", "bin"))).toEqual(["soguem"]);
  });

  test("에이전트를 세우면 CLI 도 깐다 — 번들과 레포 둘 다", async () => {
    const at = root();
    const seams = { runner: new Launchctl(), uid: 501, launchAgents: join(at, "LaunchAgents") };
    const bundled = join(at, "bundled");
    await ensureService({ home: bundled, source: { kind: "bundle", resources: resources(at) } }, seams);
    expect(readFileSync(serverCliPath(bundled), "utf8")).toContain(join(bundled, "server", "current", "cli", "soguem.js"));
    const repo = join(at, "repo-home");
    await ensureService({ home: repo, source: { kind: "repo", root: "/repo", bun: "/bin/bun" } }, { ...seams, findPostgres: () => ({}) as never });
    expect(readFileSync(serverCliPath(repo), "utf8")).toContain("/repo/tools/src/cli.ts");
  });
});

describe("에이전트", () => {
  test("번들 실행본은 한 자리의 서버 앱으로 current 를 돌리고 리소스·헬퍼·요건을 env 로 받는다", () => {
    const spec = serviceSpec({ home: "/h", source: { kind: "bundle", resources: "/R" } }, 'identifier "x"');
    expect(spec.program).toEqual(["/h/server/bin/soguem-server.app/Contents/MacOS/soguem-server", "/h/server/current/main.js"]);
    expect(spec.environment).toMatchObject({
      SOGUEM_HOME: "/h", MEETING_RESOURCES: "/h/server/current/meeting/resources", SOGUEM_CLIENT_REQUIREMENT: 'identifier "x"',
    });
    const text = plistText(spec);
    expect(text).toContain("<key>SuccessfulExit</key>\n\t\t<false/>");
    expect(plistEnvironmentValue(text, "SOGUEM_CLIENT_REQUIREMENT")).toBe('identifier "x"');
  });

  test("레포 설치는 소스를 bun 으로 돌린다", () => {
    const spec = serviceSpec({ home: "/h", source: { kind: "repo", root: "/repo", bun: "/bin/bun" } }, undefined);
    expect(spec.program).toEqual(["/bin/bun", "run", "/repo/server/app/main.ts"]);
    expect(spec.environment.SOGUEM_CLIENT_REQUIREMENT).toBeUndefined();
  });

  test("처음엔 싣고, 같으면 다시 싣지 않고 띄우기만 하며, 요건이 바뀌면 내렸다 다시 싣는다 — 요건을 안 주면 지난 것을 지킨다", async () => {
    const at = root();
    const launchctl = new Launchctl();
    const seams = { runner: launchctl, uid: 501, launchAgents: join(at, "LaunchAgents") };
    const options = { home: join(at, "home"), source: { kind: "repo" as const, root: "/repo", bun: "/bin/bun" } };
    const first = await ensureService({ ...options, clientRequirement: "A" }, seams);
    expect(first.reloaded).toBe(true);
    expect(launchctl.verbs()).toEqual(["print", "bootstrap"]);

    launchctl.calls.length = 0;
    expect((await ensureService(options, seams)).reloaded).toBe(false);
    expect(launchctl.verbs()).toEqual(["print", "kickstart"]);
    expect(plistEnvironmentValue(readFileSync(first.plist, "utf8"), "SOGUEM_CLIENT_REQUIREMENT")).toBe("A");

    launchctl.calls.length = 0;
    await ensureService({ ...options, clientRequirement: "B" }, seams);
    expect(launchctl.verbs()).toEqual(["print", "bootout", "print", "bootstrap"]);

    launchctl.calls.length = 0;
    await ensureService({ ...options, fresh: true }, seams);
    expect(launchctl.calls.at(-1)).toEqual(["/bin/launchctl", "kickstart", "-k", `gui/501/${first.label}`]);
  });

  function lingering(linger: number) {
    const at = root();
    const launchctl = new Launchctl();
    const slept: number[] = [];
    const seams = { runner: launchctl, uid: 501, launchAgents: join(at, "LaunchAgents"), sleep: async (ms: number) => { slept.push(ms); } };
    const options = { home: join(at, "home"), source: { kind: "repo" as const, root: "/repo", bun: "/bin/bun" } };
    launchctl.linger = linger;
    return { launchctl, slept, seams, options };
  }

  test("요건이 바뀌어 다시 실을 때 옛 서버가 빠질 때까지 기다린 뒤 싣는다 — 빠지는 중의 bootstrap 은 5 로 실패한다", async () => {
    const { launchctl, slept, seams, options } = lingering(3);
    await ensureService({ ...options, clientRequirement: "A" }, seams);
    launchctl.calls.length = 0;

    const result = await ensureService({ ...options, clientRequirement: "B" }, seams);
    expect(result.reloaded).toBe(true);
    expect(launchctl.loaded).toBe(true);
    expect(launchctl.verbs()).toEqual(["print", "bootout", "print", "print", "print", "print", "bootstrap"]);
    expect(slept).toEqual([200, 200, 200]);
    expect(plistEnvironmentValue(readFileSync(result.plist, "utf8"), "SOGUEM_CLIENT_REQUIREMENT")).toBe("B");
  });

  test("빠진 뒤에도 5 면 잠깐 더 시도하고, 끝내 5 면 까닭을 올린다 — 5 가 아닌 실패는 다시 시도하지 않는다", async () => {
    const retried = lingering(0);
    retried.launchctl.bootstrapFailures = [EIO, EIO];
    expect((await ensureService({ ...retried.options, clientRequirement: "A" }, retried.seams)).reloaded).toBe(true);
    expect(retried.launchctl.verbs()).toEqual(["print", "bootstrap", "bootstrap", "bootstrap"]);
    expect(retried.slept).toEqual([500, 500]);

    const stuck = lingering(0);
    stuck.launchctl.bootstrapFailures = Array.from({ length: 20 }, () => EIO);
    await expect(ensureService({ ...stuck.options, clientRequirement: "A" }, stuck.seams)).rejects.toThrow("서버 에이전트를 싣지 못했습니다: Bootstrap failed: 5");
    expect(stuck.launchctl.verbs().filter((verb) => verb === "bootstrap")).toHaveLength(6);

    const broken = lingering(0);
    broken.launchctl.bootstrapFailures = [{ exitCode: 37, stdout: "", stderr: "Bootstrap failed: 37: Operation already in progress\n" }];
    await expect(ensureService({ ...broken.options, clientRequirement: "A" }, broken.seams)).rejects.toThrow("Bootstrap failed: 37");
    expect(broken.launchctl.verbs()).toEqual(["print", "bootstrap"]);
  });

  test("옛 서버가 끝내 빠지지 않으면 30초 기다린 뒤 싣기를 시도하고 실패를 알린다", async () => {
    const { launchctl, slept, seams, options } = lingering(10_000);
    await ensureService({ ...options, clientRequirement: "A" }, seams);
    await expect(ensureService({ ...options, clientRequirement: "B" }, seams)).rejects.toThrow("Bootstrap failed: 5");
    expect(slept.filter((ms) => ms === 200).reduce((sum, ms) => sum + ms, 0)).toBe(30_000);
    expect(launchctl.verbs().filter((verb) => verb === "bootstrap")).toHaveLength(1 + 6);
  });

  test("지우기는 서버가 빠질 때까지 기다린 뒤 plist 를 지운다 — 바로 뒤의 ensure 가 빠지는 중인 서비스에 걸리지 않는다", async () => {
    const { launchctl, seams, options } = lingering(2);
    const first = await ensureService({ ...options, clientRequirement: "A" }, seams);
    launchctl.calls.length = 0;
    await removeService(options.home, seams);
    expect(launchctl.verbs()).toEqual(["bootout", "print", "print", "print"]);
    expect(existsSync(first.plist)).toBe(false);

    launchctl.calls.length = 0;
    expect((await ensureService({ ...options, clientRequirement: "A" }, seams)).reloaded).toBe(true);
    expect(launchctl.verbs()).toEqual(["print", "bootstrap"]);
  });

  test("맨 bun 으로 돌던 에이전트는 서버 앱으로 다시 싣고, 실은 뒤에 옛 bun 을 거둔다", async () => {
    const at = root();
    const home = join(at, "home");
    const launchctl = new Launchctl();
    launchctl.loaded = true;
    const seams = { runner: launchctl, uid: 501, launchAgents: join(at, "LaunchAgents") };
    const legacy = join(home, "server", "bin", "bun");
    mkdirSync(join(home, "server", "bin"), { recursive: true });
    writeFileSync(legacy, "bun");
    mkdirSync(seams.launchAgents, { recursive: true });
    const spec = serviceSpec({ home, source: { kind: "bundle", resources: "/R" } }, "A");
    writeFileSync(join(seams.launchAgents, `${serverLabel(home)}.plist`), plistText({ ...spec, program: [legacy, spec.program[1]!] }));
    const result = await ensureService({ home, source: { kind: "bundle", resources: resources(at) } }, seams);
    expect(launchctl.verbs()).toEqual(["print", "bootout", "print", "bootstrap"]);
    expect(readFileSync(result.plist, "utf8")).toContain(runtimeExecutable(home));
    expect(existsSync(legacy)).toBe(false);
    expect(readdirSync(join(home, "server", "bin")).sort()).toEqual(["soguem", "soguem-server.app"]);
  });
});
