import { afterEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import type { CoreServices } from "../assembly.ts";
import { AppHost, type HostServer } from "../../core/host/host.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import { cliLinkStatus, syncCliLink, terminalCliPath } from "../../core/data/cli-link.ts";
import { serverCliPath } from "../../core/data/paths.ts";
import type { IntentHandler } from "../../../shared/protocol/daemon.ts";
import { INTEGRATION_SETTINGS_ID, newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { install } from "../terminal-cli.ts";

class FakeServer implements HostServer {
  publish(): void {}
  emit(): void {}
  registerIntent(_name: string, _handler: IntentHandler): void {}
}

const roots: string[] = [];
const hosts: AppHost[] = [];
afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function temporary(): string {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "terminal-cli-")));
  roots.push(dir);
  expect(dir.startsWith(realpathSync(homedir()))).toBe(false);
  return dir;
}

function serverCli(data: string): string {
  const path = serverCliPath(data);
  mkdirSync(join(path, ".."), { recursive: true });
  writeFileSync(path, "#!/bin/sh\necho server\n");
  chmodSync(path, 0o755);
  return path;
}

const OLD_COPY = "\x7fELF…/$bunfs/root/soguem…SOGUEM_CLI_PROXY_FIXED…x-soguem-protocol…";

describe("링크의 규칙", () => {
  test("비었으면 링크하고, 이미 가리키면 그대로 둔다", () => {
    const home = temporary();
    const target = serverCli(join(home, "data"));
    const path = terminalCliPath(home);
    expect(cliLinkStatus(path, target).state).toBe("missing");
    expect(syncCliLink(path, target)).toMatchObject({ state: "linked", changed: true });
    expect(readlinkSync(path)).toBe(target);
    expect(syncCliLink(path, target)).toMatchObject({ state: "linked", changed: false });
    expect(readdirSync(join(home, ".local", "bin"))).toEqual(["soguem"]);
  });

  test("옛 설치 스크립트가 복사한 실행 파일과 체크아웃의 빌드·다른 데이터 폴더를 가리키는 링크는 갈아 끼운다 — 가리키던 것은 지우지 않는다", () => {
    const home = temporary();
    const target = serverCli(join(home, "data"));
    const path = terminalCliPath(home);
    mkdirSync(join(path, ".."), { recursive: true });
    writeFileSync(path, OLD_COPY);
    expect(cliLinkStatus(path, target)).toMatchObject({ state: "stale", found: "옛 설치 스크립트가 복사한 실행 파일" });
    expect(syncCliLink(path, target)).toMatchObject({ state: "linked", changed: true });
    expect(lstatSync(path).isSymbolicLink()).toBe(true);

    const build = join(home, "src", "soguem", "tools", "dist", "soguem");
    mkdirSync(join(build, ".."), { recursive: true });
    writeFileSync(build, "build");
    for (const pointed of [build, join(home, "gone", "tools", "dist", "soguem"), serverCliPath(join(home, "dev-data"))]) {
      rmSync(path);
      symlinkSync(pointed, path);
      expect(syncCliLink(path, target)).toMatchObject({ state: "linked", changed: true });
      expect(readlinkSync(path)).toBe(target);
    }
    expect(readFileSync(build, "utf8")).toBe("build");
  });

  test("사람의 것(다른 파일·폴더·다른 이름을 가리키는 링크)은 건드리지 않고 막힘으로 알린다", () => {
    const home = temporary();
    const target = serverCli(join(home, "data"));
    const path = terminalCliPath(home);
    mkdirSync(join(path, ".."), { recursive: true });
    writeFileSync(path, "#!/bin/sh\necho mine\n");
    expect(syncCliLink(path, target)).toMatchObject({ state: "blocked", changed: false, found: "soguem CLI 가 아닌 파일" });
    expect(readFileSync(path, "utf8")).toContain("mine");
    rmSync(path);
    symlinkSync("/opt/tools/my-soguem", path);
    expect(syncCliLink(path, target)).toMatchObject({ state: "blocked", found: "링크 → /opt/tools/my-soguem" });
    rmSync(path);
    mkdirSync(path);
    expect(syncCliLink(path, target)).toMatchObject({ state: "blocked", found: "폴더" });
  });
});

function make(init: { automatic: boolean; installed?: boolean }) {
  const home = temporary();
  const data = join(home, "data");
  if (init.installed !== false) serverCli(data);
  const store = LocalStore.temporary();
  store.upsert("setting", { ...newIntegrationSettings({}), id: INTEGRATION_SETTINGS_ID });
  const host = new AppHost({ server: new FakeServer(), store, home, assemble: () => ({ sources: [], meetingNotices: [] }) as unknown as CoreServices });
  hosts.push(host);
  host.use(install(host, { automatic: init.automatic, dataDirectory: data }));
  return { host, home, data, path: terminalCliPath(home) };
}

describe("링크를 맞추는 때", () => {
  test("실데이터 폴더의 서버는 기동 뒤 터미널의 soguem 를 제 CLI 로 링크한다", async () => {
    const h = make({ automatic: true });
    await h.host.bootstrap();
    expect(readlinkSync(h.path)).toBe(serverCliPath(h.data));
  });

  test("개발 실행·테스트 서버는 만지지 않는다 — 같은 홈을 쓰면서 제 체크아웃의 CLI 를 가리킨다", async () => {
    const h = make({ automatic: false });
    await h.host.bootstrap();
    expect(existsSync(h.path)).toBe(false);
  });

  test("서버가 깐 CLI 가 없으면 링크하지 않는다 — 쓰던 설치본을 끊긴 링크로 바꾸지 않는다", async () => {
    const h = make({ automatic: true, installed: false });
    mkdirSync(join(h.path, ".."), { recursive: true });
    writeFileSync(h.path, OLD_COPY);
    await h.host.bootstrap();
    expect(lstatSync(h.path).isSymbolicLink()).toBe(false);
  });
});
