import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runCli } from "../../../tools/tests/support/cli.ts";
import { APP_ENDPOINT_FILE } from "../../../tools/src/app/protocol.ts";
import { CLI_PROTOCOL } from "../../../shared/protocol/daemon.ts";
import { serverLabel } from "../../core/data/paths.ts";
import type { AppHost } from "../../core/host/host.ts";
import { inProcessGateway, type InProcessGateway } from "../../core/gateway/tests/support.ts";
import { cliSystemOperations, type CliSystemSeams } from "../cli-system.ts";

const root = realpathSync(mkdtempSync(join(tmpdir(), "soguem-cli-system-")));
const home = join(root, "home");
const launchAgents = join(root, "LaunchAgents");
const saved = { cli: process.env.SOGUEM_CLI_APP_HOME, server: process.env.SOGUEM_HOME };
const label = (): string => serverLabel(home);

let gateway: InProcessGateway;
let events: string[] = [];
let restartable = true;

function writeEndpoint(pid = process.pid): void {
  writeFileSync(join(home, APP_ENDPOINT_FILE), JSON.stringify({ port: 1, token: "t", pid }));
}

const seams: Partial<CliSystemSeams> = {
  loaded: async (domain) => {
    events.push(`loaded ${domain}`);
    return true;
  },
  stop: () => {
    events.push("stop");
    rmSync(join(home, APP_ENDPOINT_FILE), { force: true });
  },
  restart: () => {
    events.push("restart");
    if (!restartable) return false;
    writeEndpoint(process.ppid);
    return true;
  },
  launchAgents,
  uid: 501,
  build: () => "abc123def456",
  startedAt: "2026-11-10T01:02:03Z",
};

beforeAll(() => {
  mkdirSync(home, { recursive: true });
  mkdirSync(launchAgents, { recursive: true });
  process.env.SOGUEM_CLI_APP_HOME = home;
  process.env.SOGUEM_HOME = home;
  const host = { clients: { attended: 2 } } as unknown as Partial<AppHost>;
  gateway = inProcessGateway({ namespaces: [cliSystemOperations(seams)], host });
});

afterAll(() => {
  gateway.restore();
  rmSync(root, { recursive: true, force: true });
  if (saved.cli === undefined) delete process.env.SOGUEM_CLI_APP_HOME;
  else process.env.SOGUEM_CLI_APP_HOME = saved.cli;
  if (saved.server === undefined) delete process.env.SOGUEM_HOME;
  else process.env.SOGUEM_HOME = saved.server;
});

beforeEach(() => {
  writeFileSync(join(launchAgents, `${label()}.plist`), "<plist/>");
});

afterEach(() => {
  rmSync(join(home, APP_ENDPOINT_FILE), { force: true });
  rmSync(join(launchAgents, `${label()}.plist`), { force: true });
  gateway.calls.length = 0;
  events = [];
  restartable = true;
});

const operations = (): string[] => gateway.calls.map((call) => call.operation);
const dryRun = (action: string): string => `dry-run: ${action}\n\n${label()}\n\n실제로 실행하려면 --confirm 을 붙이세요.\n`;

describe("status", () => {
  test("떠 있으면 서버가 제 지금을 답한다 — pid·붙은 앱·실행본·시작 시각, 키 차례는 예전 그대로이고 CLI 가 본 계약 판이 끝에 붙는다", async () => {
    writeEndpoint();
    const json = await runCli(["server", "status", "--format", "json"]);
    expect(json.code).toBe(0);
    expect(json.stdout).toBe(`${JSON.stringify({
      label: label(), installed: true, loaded: true, home, reachable: true, pid: process.pid, attended: 2, startedAt: "2026-11-10T01:02:03Z", build: "abc123def456",
      protocol: { server: CLI_PROTOCOL, cli: CLI_PROTOCOL },
    }, null, 2)}\n`);
    expect(events).toEqual([`loaded gui/501/${label()}`]);
    expect((await runCli(["server", "status"])).stdout).toBe([
      `${label()}  도는 중 (pid ${process.pid})`, `데이터 폴더  ${home}`, "CLI·MCP 접속  됨", "붙은 앱  2개", "실행본  abc123def456", "시작  2026-11-10T01:02:03Z",
      `계약 판  ${CLI_PROTOCOL} (서버·CLI 같음)`, "",
    ].join("\n"));
    expect(operations()).toEqual(["system.server.status", "system.server.status"]);
  });

  test("내려가 있으면 깨우지 않고 접속 정보와 에이전트만 보고 알린다 — 연산을 부르지 않는다", async () => {
    const { code, stdout } = await runCli(["server", "status", "--format", "json"]);
    expect(code).toBe(0);
    expect(JSON.parse(stdout)).toEqual({ label: label(), installed: false, loaded: false, home, reachable: false });
    expect((await runCli(["server", "status"])).stdout).toStartWith(`서버가 설치되어 있지 않습니다 (${label()})\n`);
    expect(operations()).toEqual([]);
  });
});

describe("start", () => {
  test("에이전트가 없으면 깨우지 않고 설치할 길을 알린다", async () => {
    const { code, stderr } = await runCli(["server", "start"]);
    expect(code).toBe(1);
    expect(stderr).toBe("error: 서버가 설치되어 있지 않습니다.\nhint:  앱을 한 번 열거나 soguem 레포의 scripts/install-server.sh 를 실행하세요.\n");
    expect(operations()).toEqual([]);
  });
});

describe("stop", () => {
  test("--confirm 이 없으면 서버가 미리보기로 멈추고 내려가지 않는다", async () => {
    writeEndpoint();
    expect(await runCli(["server", "stop"])).toEqual({ code: 0, stdout: dryRun("서버 내리기 — 도는 세션·녹음 정리가 끊긴다"), stderr: "" });
    expect(events).toEqual([]);
    expect(gateway.calls.map((call) => call.args)).toEqual([{ confirm: false }]);
  });

  test("--confirm 이면 서버가 답한 뒤 스스로 내려가고, CLI 는 그 pid 의 접속 정보가 사라질 때까지 기다린다", async () => {
    writeEndpoint();
    expect(await runCli(["server", "stop", "--confirm"])).toEqual({ code: 0, stdout: `내렸습니다: ${label()}\n`, stderr: "" });
    expect(events).toEqual(["stop"]);
    expect(gateway.calls.map((call) => [call.operation, call.args])).toEqual([["system.server.stop", { confirm: true }]]);
  });

  test("이미 내려가 있으면 내리려고 깨우지 않는다", async () => {
    expect(await runCli(["server", "stop", "--confirm"])).toEqual({ code: 0, stdout: `이미 내려가 있습니다: ${label()}\n`, stderr: "" });
    expect(operations()).toEqual([]);
  });
});

describe("restart", () => {
  test("--confirm 이 없으면 서버가 미리보기로 멈춘다", async () => {
    writeEndpoint();
    expect(await runCli(["server", "restart", "--dry-run", "--confirm"])).toEqual({ code: 0, stdout: dryRun("서버 다시 띄우기 — 도는 세션·녹음 정리가 끊긴다"), stderr: "" });
    expect(events).toEqual([]);
  });

  test("--confirm 이면 서버가 75 로 내려가 다시 뜨고, CLI 는 다른 pid 의 서버가 선 뒤 그 지금을 보인다", async () => {
    writeEndpoint();
    const { code, stdout } = await runCli(["server", "restart", "--confirm", "--format", "json"]);
    expect(code).toBe(0);
    expect(events).toEqual(["restart", `loaded gui/501/${label()}`]);
    expect(operations()).toEqual(["system.server.restart", "system.server.status"]);
    expect(JSON.parse(stdout)).toMatchObject({ label: label(), reachable: true, attended: 2 });
  });

  test("스스로 다시 뜰 길이 없는 서버는 그렇다고 알린다", async () => {
    writeEndpoint();
    restartable = false;
    const { code, stderr } = await runCli(["server", "restart", "--confirm"]);
    expect(code).toBe(1);
    expect(stderr).toStartWith("error: 이 서버는 스스로 다시 뜰 수 없습니다.\n");
    expect(operations()).toEqual(["system.server.restart"]);
  });
});
