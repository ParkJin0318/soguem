import { afterEach, describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ProcessResult, ProcessRunning } from "../../core/data/process-runner.ts";
import type { AppUpdateStateValue } from "../../../shared/protocol/app.ts";
import { AppUpdater, TRUSTED_REQUIREMENT, UPDATE_CHANNEL, UPDATE_MANIFEST, runningBundle, type AppUpdateSeams } from "../app-update.ts";
import { applyCommand } from "../app-update-apply.ts";

const REPO = "example/soguem";
const DR = 'identifier "com.example.soguem" and certificate leaf = H"d9908d0ba58549d62b54db9ada609c1f651c528d"';
const CURRENT = { version: "0.1.0", build: 42, commit: "abc1234aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", committedAt: "2026-10-18T03:00:00Z", repo: REPO };
const NEXT = { version: "0.1.0", build: 43, commit: "def5678bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", committedAt: "2026-10-19T03:00:00Z", repo: REPO };
const BUNDLE_ID = "com.example.soguem";
const LOCAL = { version: "0.1.0", commit: CURRENT.commit, committedAt: CURRENT.committedAt, bundleId: BUNDLE_ID, repo: REPO, local: true };
const SIGNER_NOTE = "이 기기에서 지은 빌드와 서명 신원이 달라 처음 열 때 마이크·시스템 오디오·화면 기록 권한을 다시 물을 수 있습니다.";
const ZIP = new TextEncoder().encode("zip-bytes");

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

class FakeRunner implements ProcessRunning {
  calls: string[][] = [];
  constructor(private readonly respond: (command: string[]) => Partial<ProcessResult> | Promise<Partial<ProcessResult>>) {}

  async run(executable: string, args: string[]): Promise<ProcessResult> {
    const command = [executable, ...args];
    this.calls.push(command);
    return { exitCode: 0, stdout: "", stderr: "", ...(await this.respond(command)) };
  }
}

interface World {
  current?: object;
  dr?: string;
  release?: object | string;
  zip?: Uint8Array;
  inside?: object;
  insideLive?: boolean;
  deepVerify?: Partial<ProcessResult>;
  requirementVerify?: Partial<ProcessResult>;
  identifierVerify?: Partial<ProcessResult>;
  bundle?: boolean;
}

function manifest(stamp: typeof NEXT, overrides: object = {}) {
  return {
    ...stamp, tag: `desktop-build-${stamp.build}`, asset: `soguem-${stamp.build}.zip`,
    sha256: createHash("sha256").update(ZIP).digest("hex"), size: ZIP.length, ...overrides,
  };
}

function make(world: World = {}) {
  const root = mkdtempSync(join(tmpdir(), "soguem-update-"));
  roots.push(root);
  const bundle = join(root, "Applications", "soguem.app");
  const resources = join(bundle, "Contents", "Resources");
  mkdirSync(resources, { recursive: true });
  if (world.current !== undefined) writeFileSync(join(resources, "build.json"), JSON.stringify(world.current));
  writeFileSync(join(resources, "live"), "");
  const directory = join(root, "updates");
  const release = world.release ?? manifest(NEXT);
  const runner = new FakeRunner(async (command) => {
    const [executable, ...args] = command;
    if (executable === "codesign" && args[0] === "-d") return { stdout: `designated => ${world.dr ?? DR}\n`, stderr: `Executable=${bundle}/Contents/MacOS/soguem\n` };
    if (executable === "gh" && args.includes(UPDATE_MANIFEST)) {
      return typeof release === "string" ? { exitCode: 1, stderr: `${release}\n` } : { stdout: JSON.stringify(release) };
    }
    if (executable === "gh" && args.includes("--dir")) {
      const dir = args[args.indexOf("--dir") + 1]!;
      mkdirSync(dir, { recursive: true });
      writeFileSync(join(dir, args[args.indexOf("--pattern") + 1]!), world.zip ?? ZIP);
      return {};
    }
    if (executable === "ditto") {
      const app = join(args[3]!, "soguem.app", "Contents", "Resources");
      mkdirSync(app, { recursive: true });
      writeFileSync(join(app, "build.json"), JSON.stringify(world.inside ?? NEXT));
      if (world.insideLive ?? true) writeFileSync(join(app, "live"), "");
      return {};
    }
    if (executable === "codesign" && args.includes("--deep")) return world.deepVerify ?? {};
    if (executable === "codesign" && args.includes(`=identifier "${BUNDLE_ID}"`)) return world.identifierVerify ?? {};
    if (executable === "codesign" && args.includes("-R")) return world.requirementVerify ?? {};
    return {};
  });
  const states: AppUpdateStateValue[] = [];
  const notices: string[] = [];
  const detached: { executable: string; args: string[]; log: string }[] = [];
  let busy: string | undefined;
  let clock = Date.parse("2026-10-19T05:00:00Z");
  const seams: AppUpdateSeams = {
    runner, bundlePath: world.bundle === false ? undefined : bundle, directory,
    dataDirectory: join(root, "data"), backupDirectory: join(root, "backup"), snapshot: () => undefined,
    now: () => clock,
    detach: (executable, args, log) => { detached.push({ executable, args, log }); },
  };
  const updater = new AppUpdater({
    changed: (state) => states.push(state), ready: (message) => notices.push(message), busy: () => busy,
  }, seams);
  return {
    root, bundle, directory, runner, states, notices, detached, updater, seams,
    setBusy: (reason: string | undefined) => { busy = reason; },
    advance: (ms: number) => { clock += ms; },
    commands: () => runner.calls.map((call) => call.slice(0, 2).join(" ")),
  };
}

describe("받지 않는 설치본", () => {
  test("번들은 서버 실행본의 main.js 옆 bundle.json 이 말한다 — 레포의 main.ts 는 개발 실행이다", () => {
    const root = mkdtempSync(join(tmpdir(), "soguem-bundle-"));
    roots.push(root);
    const app = join(root, "soguem.app");
    mkdirSync(app);
    const runtime = join(root, "home", "server", "abc123");
    mkdirSync(runtime, { recursive: true });
    writeFileSync(join(runtime, "bundle.json"), JSON.stringify({ app }));
    expect(runningBundle(join(runtime, "main.js"))).toBe(app);
    writeFileSync(join(runtime, "bundle.json"), JSON.stringify({ app: join(root, "gone.app") }));
    expect(runningBundle(join(runtime, "main.js"))).toBeUndefined();
    writeFileSync(join(root, "bundle.json"), JSON.stringify({ app }));
    expect(runningBundle(join(root, "main.ts"))).toBeUndefined();
    expect(runningBundle(undefined)).toBeUndefined();
  });

  test("개발 실행은 묻지 않고 꺼 둔다", async () => {
    const { updater, runner } = make({ bundle: false });
    await updater.start();
    await updater.check();
    expect(updater.value).toEqual({
      current: "개발 실행", status: "off", detail: "개발 실행이라 업데이트를 받지 않습니다.", canCheck: false, canRestart: false,
    });
    expect(runner.calls).toEqual([]);
  });

  test("예전에 지은 빌드(받을 레포도 표식도 없다)는 받지 않는다", async () => {
    const { updater, runner } = make({ current: { ...CURRENT, build: undefined, repo: undefined } });
    await updater.start();
    await updater.check();
    expect(updater.value.status).toBe("off");
    expect(updater.value.current).toBe("0.1.0 · abc1234 · 이 기기에서 지은 빌드");
    expect(updater.value.detail).toContain("이 기기에서 예전에 지은 빌드라 업데이트를 받지 않습니다.");
    expect(runner.calls).toEqual([]);
  });

  test("번들 ID 를 바꿔 지은 빌드(표식은 있고 받을 레포가 없다)는 받지 않는다", async () => {
    const { updater, runner } = make({ current: { ...LOCAL, repo: undefined } });
    await updater.start();
    await updater.check();
    expect(updater.value).toMatchObject({ status: "off", current: "0.1.0 · abc1234 · 이 기기에서 지은 빌드", canCheck: false });
    expect(updater.value.detail).toContain("이 기기에서 지은 빌드인데 받을 릴리스가 없어");
    expect(runner.calls).toEqual([]);
  });

  test("빌드 정보가 없는 번들은 받지 않는다", async () => {
    const { updater } = make();
    await updater.start();
    expect(updater.value.status).toBe("off");
    expect(updater.value.detail).toBe("번들의 빌드 정보(build.json)를 읽지 못해 업데이트를 받지 않습니다.");
  });

  test("ad-hoc 서명은 새 빌드의 서명을 대조할 수 없어 받지 않는다", async () => {
    const { updater, commands } = make({ current: CURRENT, dr: 'cdhash H"0123456789abcdef0123456789abcdef01234567"' });
    await updater.start();
    await updater.check();
    expect(updater.value.status).toBe("off");
    expect(updater.value.detail).toContain("서명 신원 없이 지은 빌드라");
    expect(commands()).toEqual(["codesign -d"]);
  });
});

describe("확인", () => {
  test("명세의 커밋이 지금 것과 같으면 최신이다", async () => {
    const { updater, commands } = make({ current: CURRENT, release: manifest(CURRENT) });
    await updater.start();
    expect(updater.value).toEqual({
      current: "0.1.0 · 빌드 42 · abc1234", status: "idle", detail: "곧 새 빌드를 확인합니다.", canCheck: true, canRestart: false,
    });
    await updater.check();
    expect(updater.value.status).toBe("idle");
    expect(updater.value.detail).toStartWith("최신입니다. ");
    expect(commands()).toEqual(["codesign -d", "gh release"]);
  });

  test("커밋 시각이 지금 것보다 이르면 받지 않는다 — 더 새로 지은 설치본을 되돌리지 않는다", async () => {
    const { updater, runner } = make({ current: NEXT, release: manifest({ ...CURRENT }) });
    await updater.start();
    await updater.check();
    expect(updater.value.status).toBe("idle");
    expect(runner.calls.some((call) => call[0] === "ditto")).toBe(false);
  });

  test("gh 가 실패하면 그 까닭을 남기고 다시 확인할 수 있다", async () => {
    const { updater } = make({ current: CURRENT, release: "release not found" });
    await updater.start();
    await updater.check();
    expect(updater.value).toMatchObject({ status: "failed", detail: "확인하지 못했습니다. release not found", canCheck: true });
  });

  test("겹친 확인은 한 번만 돈다", async () => {
    const { updater, runner } = make({ current: CURRENT, release: manifest(CURRENT) });
    await updater.start();
    await Promise.all([updater.check(), updater.check()]);
    expect(runner.calls.filter((call) => call[0] === "gh")).toHaveLength(1);
  });
});

describe("받기", () => {
  test("새 빌드를 받아 체크섬·서명·빌드 정보를 대조한 뒤 받아 두고 한 번 알린다", async () => {
    const { updater, runner, directory, notices, states, bundle } = make({ current: CURRENT });
    await updater.start();
    await updater.check();
    const zip = join(directory, "download", "soguem-43.zip");
    expect(runner.calls.map((call) => call.join(" "))).toEqual([
      `codesign -d -r- ${bundle}`,
      `gh release download ${UPDATE_CHANNEL} --repo ${REPO} --pattern ${UPDATE_MANIFEST} --output -`,
      `gh release download desktop-build-43 --repo ${REPO} --pattern soguem-43.zip --dir ${join(directory, "download")} --clobber`,
      `ditto -x -k ${zip} ${join(directory, "staged.tmp")}`,
      `xattr -dr com.apple.quarantine ${join(directory, "staged.tmp", "soguem.app")}`,
      `codesign --verify --deep --strict ${join(directory, "staged.tmp", "soguem.app")}`,
      `codesign --verify -R =${DR} ${join(directory, "staged.tmp", "soguem.app")}`,
    ]);
    expect(updater.value).toEqual({
      current: "0.1.0 · 빌드 42 · abc1234", status: "ready", detail: "빌드 43(def5678)을 받아 두었습니다. 앱을 끄면 바뀝니다.",
      canCheck: true, canRestart: true,
    });
    expect(states.map((state) => state.status)).toEqual(["idle", "checking", "downloading", "ready"]);
    expect(notices).toEqual(["새 빌드(빌드 43)를 받았습니다. 앱을 끄면 바뀝니다."]);
    expect(existsSync(join(directory, "staged", "soguem.app"))).toBe(true);
    expect(JSON.parse(readFileSync(join(directory, "staged", "release.json"), "utf8")).commit).toBe(NEXT.commit);
    expect(readdirSync(directory).sort()).toEqual([TRUSTED_REQUIREMENT, "staged"]);
    expect(readFileSync(join(directory, TRUSTED_REQUIREMENT), "utf8")).toBe(`${DR}\n`);

    await updater.check();
    expect(runner.calls.filter((call) => call[0] === "ditto")).toHaveLength(1);
    expect(notices).toHaveLength(1);
    expect(updater.value.status).toBe("ready");
  });

  test.each([
    ["체크섬이 다르면", { zip: new TextEncoder().encode("tampered") }, "받은 파일의 체크섬이 명세와 다릅니다."],
    ["서명이 온전하지 않으면", { deepVerify: { exitCode: 1, stderr: "a sealed resource is missing or invalid\n" } }, "서명이 온전하지 않습니다. a sealed resource is missing or invalid"],
    ["지정 요건을 만족하지 않으면", { requirementVerify: { exitCode: 3, stderr: "test-requirement: code failed to satisfy specified code requirement(s)\n" } }, "서명이 이 설치본과 다릅니다."],
    ["번들의 커밋이 명세와 다르면", { inside: CURRENT }, "번들의 빌드 정보가 명세와 다릅니다."],
    ["실데이터 폴더 표식이 다르면", { insideLive: false }, "실데이터 폴더 표식이 이 설치본과 다릅니다."],
  ])("%s 받지 않고 아무것도 남기지 않는다", async (_name, world, reason) => {
    const { updater, directory, notices } = make({ current: CURRENT, ...world });
    await updater.start();
    await updater.check();
    expect(updater.value).toMatchObject({ status: "failed", detail: `빌드 43(def5678)을 받지 않았습니다. ${reason}`, canRestart: false });
    expect(existsSync(join(directory, "staged"))).toBe(false);
    expect(existsSync(join(directory, "staged.tmp"))).toBe(false);
    expect(existsSync(join(directory, "download"))).toBe(false);
    expect(notices).toEqual([]);
  });
});

describe("이 기기에서 지은 빌드", () => {
  function trusted(directory: string, requirement: string): void {
    mkdirSync(directory, { recursive: true });
    writeFileSync(join(directory, TRUSTED_REQUIREMENT), `${requirement}\n`);
  }

  test("릴리스를 받는다 — 믿는 요건이 없으면 번들 ID 가 같고 서명 신원이 있는 첫 릴리스를 믿고 그 요건을 적는다", async () => {
    const { updater, runner, directory, notices } = make({ current: LOCAL });
    await updater.start();
    expect(runner.calls).toEqual([]);
    expect(updater.value).toEqual({
      current: "0.1.0 · abc1234 · 이 기기에서 지은 빌드", status: "idle", detail: "곧 새 빌드를 확인합니다.", canCheck: true, canRestart: false,
    });
    await updater.check();
    const app = join(directory, "staged.tmp", "soguem.app");
    expect(runner.calls.map((call) => call.join(" ")).slice(4)).toEqual([
      `codesign --verify --deep --strict ${app}`,
      `codesign --verify -R =identifier "${BUNDLE_ID}" ${app}`,
      `codesign -d -r- ${app}`,
      `codesign --verify -R =${DR} ${app}`,
    ]);
    expect(updater.value).toMatchObject({ status: "ready", detail: `빌드 43(def5678)을 받아 두었습니다. 앱을 끄면 바뀝니다. ${SIGNER_NOTE}`, canRestart: true });
    expect(notices).toEqual([`새 빌드(빌드 43)를 받았습니다. 앱을 끄면 바뀝니다. ${SIGNER_NOTE}`]);
    expect(readFileSync(join(directory, TRUSTED_REQUIREMENT), "utf8")).toBe(`${DR}\n`);
  });

  test("믿는 요건이 있으면 그것으로 대조한다 — 다른 신원의 릴리스는 받지 않는다", async () => {
    const { updater, runner, directory } = make({
      current: LOCAL, requirementVerify: { exitCode: 3, stderr: "test-requirement: code failed to satisfy specified code requirement(s)\n" },
    });
    trusted(directory, DR);
    await updater.start();
    await updater.check();
    expect(updater.value).toMatchObject({ status: "failed", detail: "빌드 43(def5678)을 받지 않았습니다. 서명이 이 맥이 믿는 릴리스의 신원과 다릅니다." });
    expect(runner.calls.filter((call) => call[0] === "codesign").map((call) => call.slice(0, 3).join(" "))).toEqual([
      "codesign --verify --deep", `codesign --verify -R`,
    ]);
    expect(runner.calls.at(-1)).toContain(`=${DR}`);
    expect(existsSync(join(directory, "staged"))).toBe(false);
  });

  test.each([
    ["번들 ID 가 다르면", { identifierVerify: { exitCode: 3 } }, "번들 ID 가 이 설치본과 다릅니다."],
    ["서명 신원 없이 지었으면", { dr: 'cdhash H"0123456789abcdef0123456789abcdef01234567"' }, "서명 신원 없이 지은 빌드입니다."],
  ])("처음 받는 릴리스는 %s 믿지 않는다", async (_name, world, reason) => {
    const { updater, directory } = make({ current: LOCAL, ...world });
    await updater.start();
    await updater.check();
    expect(updater.value).toMatchObject({ status: "failed", detail: `빌드 43(def5678)을 받지 않았습니다. ${reason}` });
    expect(existsSync(join(directory, TRUSTED_REQUIREMENT))).toBe(false);
    expect(existsSync(join(directory, "staged"))).toBe(false);
  });

  test("더 늦게 커밋된 것을 지은 빌드는 이른 릴리스로 덮지 않는다", async () => {
    const { updater, runner } = make({ current: { ...LOCAL, commit: "fff0000ccccccccccccccccccccccccccccccccc", committedAt: "2026-10-20T03:00:00Z" } });
    await updater.start();
    await updater.check();
    expect(updater.value.status).toBe("idle");
    expect(runner.calls.some((call) => call[0] === "ditto")).toBe(false);
  });
});

describe("기동", () => {
  test("받아 둔 빌드를 되살린다 — 다시 알리지 않는다", async () => {
    const first = make({ current: CURRENT });
    await first.updater.start();
    await first.updater.check();
    const again = new AppUpdater({ changed: () => {}, ready: () => { throw new Error("다시 알렸다"); }, busy: () => undefined }, first.seams);
    await again.start();
    expect(again.value).toMatchObject({ status: "ready", canRestart: true });
  });

  test("이미 갈아 끼운 빌드(지금 커밋과 같다)와 풀다 만 자리는 지운다", async () => {
    const { updater, directory } = make({ current: NEXT });
    mkdirSync(join(directory, "staged", "soguem.app"), { recursive: true });
    writeFileSync(join(directory, "staged", "release.json"), JSON.stringify(manifest(NEXT)));
    mkdirSync(join(directory, "staged.tmp"), { recursive: true });
    mkdirSync(join(directory, "download"), { recursive: true });
    await updater.start();
    expect(updater.value.status).toBe("idle");
    expect(readdirSync(directory)).toEqual([TRUSTED_REQUIREMENT]);
  });
});

describe("다시 시작과 갈아 끼우기", () => {
  test("받아 둔 빌드가 없으면 다시 시작도, 끌 때 갈아 끼우기도 없다", async () => {
    const { updater, detached } = make({ current: CURRENT, release: manifest(CURRENT) });
    await updater.start();
    expect(() => updater.restart()).toThrow("받아 둔 빌드가 없습니다.");
    expect(updater.handOff(100)).toBe(false);
    expect(detached).toEqual([]);
  });

  test("미팅이 녹음·정리 중이면 다시 시작을 거절한다", async () => {
    const { updater, setBusy } = make({ current: CURRENT });
    await updater.start();
    await updater.check();
    setBusy("미팅을 녹음하는 중입니다.");
    expect(() => updater.restart()).toThrow("미팅을 녹음하는 중입니다.");
  });

  test("앱이 끝날 때 떼어 띄운 셸이 앱 껍데기를 기다려 갈아 끼운다 — 다시 시작을 누른 직후에만 다시 띄운다", async () => {
    const { updater, detached, directory, bundle, root, advance } = make({ current: CURRENT });
    await updater.start();
    await updater.check();

    expect(updater.handOff(100)).toBe(true);
    const plan = { shellPID: 100, daemonPID: 100, directory, target: bundle, dataDirectory: join(root, "data"), backupDirectory: join(root, "backup") };
    expect(detached[0]).toEqual({ ...applyCommand({ ...plan, relaunch: false }), log: join(directory, "apply.log") });

    updater.restart();
    advance(30_000);
    updater.handOff(100);
    expect(detached[1]!.args).toEqual(applyCommand({ ...plan, relaunch: true }).args);

    advance(60_000);
    updater.handOff(100);
    expect(detached[2]!.args).toEqual(applyCommand({ ...plan, relaunch: false }).args);
  });

  test("서버가 뜬 DB 사본이 있으면 셸은 그 사본을 백업한다", async () => {
    const { updater, detached, directory, seams } = make({ current: CURRENT });
    seams.snapshot = (at) => at;
    await updater.start();
    await updater.check();
    updater.handOff(100);
    expect(detached[0]!.args).toContain(join(directory, "db-snapshot"));
  });
});

describe("릴리스 빌드와의 약속", () => {
  const repoRoot = join(import.meta.dir, "..", "..", "..");

  test("명세 이름은 릴리스 스크립트가 쓰는 이름과 같다", () => {
    expect(readFileSync(join(repoRoot, "scripts", "release-bundle.sh"), "utf8")).toContain(`$OUT/${UPDATE_MANIFEST}`);
  });

  test("명세를 읽는 채널은 CI 가 명세를 덮어 올리는 릴리스와 같다", () => {
    const workflow = readFileSync(join(repoRoot, ".github", "workflows", "desktop-release.yml"), "utf8");
    expect(workflow).toContain(`channel=${UPDATE_CHANNEL}`);
    expect(workflow).toContain(`dist/release/${UPDATE_MANIFEST} --clobber`);
  });

  test("패키징은 이 기기에서 지은 빌드에 표식과 번들 ID 를 싣고, 번들 ID 가 릴리스와 같을 때만 체크아웃의 릴리스 레포를 싣는다", () => {
    const script = readFileSync(join(repoRoot, "scripts", "package-app.sh"), "utf8");
    expect(script).toContain('STAMP_LOCAL="" STAMP_REPO="${SOGUEM_RELEASE_REPO:-}"');
    expect(script).toContain('if [[ "$BUNDLE_ID" == "$RELEASE_BUNDLE_ID" ]]; then STAMP_REPO="$(./scripts/release-repo.sh "$ROOT")"; fi');
    expect(script).toContain("stamp.bundleId = e.STAMP_BUNDLE_ID;");
    expect(script).toContain("if (e.STAMP_REPO) stamp.repo = e.STAMP_REPO;");
    expect(script).toContain("if (e.STAMP_LOCAL) stamp.local = true;");
  });

  test("체크아웃의 릴리스 레포는 release 브랜치를 받아 오는 GitHub 원격이다 — 여럿이면 origin", () => {
    const root = mkdtempSync(join(tmpdir(), "soguem-release-repo-"));
    roots.push(root);
    const env = {
      ...process.env, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1",
      GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@example.com", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@example.com",
    };
    const git = (...args: string[]): string => {
      const result = Bun.spawnSync(["git", "-C", root, ...args], { env });
      if (result.exitCode !== 0) throw new Error(result.stderr.toString());
      return result.stdout.toString().trim();
    };
    const releaseRepo = (): string => {
      const result = Bun.spawnSync([join(repoRoot, "scripts", "release-repo.sh"), root], { env });
      expect(result.exitCode).toBe(0);
      return result.stdout.toString().trim();
    };
    git("init", "-q");
    const commit = git("commit-tree", git("hash-object", "-t", "tree", "-w", "/dev/null"), "-m", "x");
    expect(releaseRepo()).toBe("");

    git("remote", "add", "company", "https://github.com/acme/soguem.git");
    git("update-ref", "refs/remotes/company/main", commit);
    expect(releaseRepo()).toBe("");
    git("update-ref", "refs/remotes/company/release", commit);
    expect(releaseRepo()).toBe("acme/soguem");

    git("remote", "add", "origin", "git@github.com:me/soguem.git");
    git("update-ref", "refs/remotes/origin/main", commit);
    expect(releaseRepo()).toBe("acme/soguem");
    git("update-ref", "refs/remotes/origin/release", commit);
    expect(releaseRepo()).toBe("me/soguem");

    git("remote", "set-url", "origin", "ssh://git@github.com/me/soguem");
    expect(releaseRepo()).toBe("me/soguem");
    git("remote", "set-url", "origin", "https://gitlab.com/me/soguem.git");
    expect(releaseRepo()).toBe("");
  });
});

describe("갈아 끼우기 셸", () => {
  function deadPID(): number {
    const child = Bun.spawnSync(["/bin/sh", "-c", "echo $$"]);
    return Number(child.stdout.toString().trim());
  }

  function lay() {
    const root = mkdtempSync(join(tmpdir(), "soguem-apply-"));
    roots.push(root);
    const directory = join(root, "updates");
    const target = join(root, "Applications", "soguem.app");
    mkdirSync(join(directory, "staged", "soguem.app"), { recursive: true });
    writeFileSync(join(directory, "staged", "soguem.app", "marker"), "new");
    writeFileSync(join(directory, "staged", "release.json"), "{}");
    mkdirSync(target, { recursive: true });
    writeFileSync(join(target, "marker"), "old");
    const data = join(root, "data");
    mkdirSync(data);
    writeFileSync(join(data, "soguem.sqlite3"), "db");
    writeFileSync(join(data, "soguem.sqlite3-wal"), "wal");
    const backup = join(root, "backup");
    for (const stamp of ["20260101-000000", "20260102-000000", "20260103-000000"]) mkdirSync(join(backup, `db-${stamp}`), { recursive: true });
    return { root, directory, target, data, backup };
  }

  test("앱이 내려간 뒤 DB 를 복사해 두고 받아 둔 번들로 갈아 끼운다", () => {
    const { directory, target, data, backup } = lay();
    const { executable, args } = applyCommand({
      shellPID: deadPID(), daemonPID: deadPID(), directory, target, dataDirectory: data, backupDirectory: backup, relaunch: false,
    });
    const result = Bun.spawnSync([executable, ...args]);
    expect(result.exitCode).toBe(0);
    expect(readFileSync(join(target, "marker"), "utf8")).toBe("new");
    expect(existsSync(join(directory, "staged"))).toBe(false);
    expect(existsSync(join(directory, "previous.app"))).toBe(false);
    const backups = readdirSync(backup).sort();
    expect(backups).toHaveLength(3);
    expect(backups.slice(0, 2)).toEqual(["db-20260102-000000", "db-20260103-000000"]);
    expect(readdirSync(join(backup, backups[2]!)).sort()).toEqual(["soguem.sqlite3", "soguem.sqlite3-wal"]);
  });

  test("앱이 내려가지 않으면 갈아 끼우지 않는다 — 다음에 끌 때 다시 한다", () => {
    const { directory, target, data, backup } = lay();
    const { executable, args } = applyCommand({
      shellPID: process.pid, daemonPID: deadPID(), directory, target, dataDirectory: data, backupDirectory: backup, relaunch: false, waitTicks: 2,
    });
    const result = Bun.spawnSync([executable, ...args]);
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain("앱이 내려가지 않아");
    expect(readFileSync(join(target, "marker"), "utf8")).toBe("old");
    expect(existsSync(join(directory, "staged", "soguem.app"))).toBe(true);
  });
});
