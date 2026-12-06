import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Database } from "bun:sqlite";
import { postmasterPID } from "../../core/data/postgres/cluster.ts";
import { INTEGRATION_SETTINGS_ID, newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { callApp, readEndpoint } from "../../../tools/src/app/client.ts";
import { connect } from "node:net";
import { controlSocketPath, type ControlMessage } from "../../../shared/protocol/server.ts";
import { APP_ENDPOINT_FILE, APP_OPERATIONS, type AppCalendarEvents, type AppEndpoint } from "../../../tools/src/app/protocol.ts";

const main = join(import.meta.dir, "../main.ts");
const homes: string[] = [];
type Daemon = Bun.Subprocess<"pipe", "pipe", "pipe">;
const procs: Daemon[] = [];
afterEach(() => {
  for (const p of procs.splice(0)) p.kill("SIGKILL");
  for (const h of homes.splice(0)) {
    const pid = postmasterPID(join(h, "database"));
    if (pid !== undefined) {
      try {
        process.kill(pid, "SIGQUIT");
      } catch {
      }
    }
    rmSync(h, { recursive: true, force: true });
  }
});

function seedLegacyStore(dir: string, rows: { kind: string; id: string; value: unknown }[]): void {
  const db = new Database(join(dir, "soguem.sqlite3"));
  db.exec("CREATE TABLE entities (kind TEXT NOT NULL, id TEXT NOT NULL, json TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (kind, id));");
  for (const row of rows) db.query("INSERT INTO entities VALUES (?1, ?2, ?3, ?4)").run(row.kind, row.id, JSON.stringify(row.value), new Date().toISOString());
  db.close();
}

function home() {
  const dir = mkdtempSync(join(tmpdir(), "inv-home-"));
  homes.push(dir);
  return dir;
}

const DAEMON_TEST_TIMEOUT = 30_000;

function spawnDaemon(dir: string, env: Record<string, string> = {}): Daemon {
  const proc = Bun.spawn(["bun", "run", main], {
    env: { ...process.env, SOGUEM_HOME: dir, SOGUEM_CORE_TOKEN: "t", ...env },
    stdin: "pipe", stdout: "pipe", stderr: "pipe",
  });
  procs.push(proc);
  return proc;
}

async function ready(proc: Daemon): Promise<{ port: number }> {
  const reader = proc.stdout.getReader();
  let text = "";
  while (!text.includes("\n")) {
    const { value, done } = await reader.read();
    if (done) throw new Error(`daemon exited before ready: ${text}`);
    text += new TextDecoder().decode(value);
  }
  reader.releaseLock();
  return JSON.parse(text.split("\n")[0]!);
}

describe("데몬 수명", () => {
  test("준비되면 포트를 알리고 토큰으로 붙을 수 있다", async () => {
    const proc = spawnDaemon(home());
    const { port } = await ready(proc);
    expect((await fetch(`http://127.0.0.1:${port}/?token=x`)).status).toBe(401);
    const ws = new WebSocket(`ws://127.0.0.1:${port}/?token=t`);
    await new Promise<void>((resolve, reject) => { ws.onopen = () => resolve(); ws.onerror = () => reject(new Error("ws")); });
    ws.close();
  }, DAEMON_TEST_TIMEOUT);

  test("stdin 이 닫혀도 남고(launchd 아래의 stdin 은 처음부터 닫혀 있다), SIGTERM 에 내려가며 락을 지운다", async () => {
    const dir = home();
    const proc = spawnDaemon(dir);
    const { port } = await ready(proc);
    expect(existsSync(join(dir, "daemon.lock"))).toBe(true);
    proc.stdin.end();
    await Bun.sleep(300);
    expect((await fetch(`http://127.0.0.1:${port}/?token=x`)).status).toBe(401);
    const postgres = postmasterPID(join(dir, "database"));
    expect(postgres).toBeNumber();
    proc.kill("SIGTERM");
    expect(await proc.exited).toBe(0);
    expect(existsSync(join(dir, "daemon.lock"))).toBe(false);
    for (let i = 0; i < 100 && postmasterPID(join(dir, "database")) !== undefined; i += 1) await Bun.sleep(50);
    expect(postmasterPID(join(dir, "database"))).toBeUndefined();
  }, DAEMON_TEST_TIMEOUT);

  test("같은 데이터 폴더에 둘째 서버는 뜨지 않고 0 으로 끝난다 — launchd 가 다시 띄우지 않는다", async () => {
    const dir = home();
    await ready(spawnDaemon(dir));
    const second = spawnDaemon(dir);
    expect(await second.exited).toBe(0);
  }, DAEMON_TEST_TIMEOUT);

  test("강제 종료된 데몬이 남긴 락은 다음 기동이 걷어낸다", async () => {
    const dir = home();
    const first = spawnDaemon(dir);
    await ready(first);
    const postgres = postmasterPID(join(dir, "database"));
    first.kill("SIGKILL");
    await first.exited;
    expect(existsSync(join(dir, "daemon.lock"))).toBe(true);
    await ready(spawnDaemon(dir));
    expect(postmasterPID(join(dir, "database"))).toBe(postgres!);
  }, DAEMON_TEST_TIMEOUT);

  test("화면 토큰을 주지 않으면 스스로 짓는다 — 디스크에는 없다", async () => {
    const dir = home();
    const proc = spawnDaemon(dir, { SOGUEM_CORE_TOKEN: "" });
    const { port } = await ready(proc);
    expect((await fetch(`http://127.0.0.1:${port}/?token=`)).status).toBe(401);
    expect(readFileSync(join(dir, APP_ENDPOINT_FILE), "utf8")).not.toContain("\"t\"");
  }, DAEMON_TEST_TIMEOUT);
});

async function control(dir: string, op: string): Promise<ControlMessage> {
  const path = controlSocketPath(dir, tmpdir());
  for (let attempt = 0; !existsSync(path) && attempt < 50; attempt++) await Bun.sleep(50);
  return new Promise((resolve, reject) => {
    const socket = connect(path);
    let buffer = "";
    socket.setEncoding("utf8");
    socket.on("error", reject);
    socket.on("connect", () => socket.write(`${JSON.stringify({ op })}\n`));
    socket.on("data", (chunk: string) => {
      buffer += chunk;
      const newline = buffer.indexOf("\n");
      if (newline < 0) return;
      resolve(JSON.parse(buffer.slice(0, newline)) as ControlMessage);
      socket.destroy();
    });
  });
}

function ownRequirement(): string {
  const result = Bun.spawnSync(["/usr/bin/codesign", "-d", "-r-", process.execPath]);
  const line = `${result.stdout}\n${result.stderr}`.split("\n").find((text) => /designated =>/.test(text)) ?? "";
  return line.replace(/^.*designated =>\s*/, "").trim();
}

describe("제어 소켓", () => {
  test("서명이 클라이언트 요건과 맞는 상대에게만 화면 접속 정보를 준다", async () => {
    const dir = home();
    const proc = spawnDaemon(dir, { SOGUEM_CLIENT_REQUIREMENT: ownRequirement() });
    const { port } = await ready(proc);
    expect(await control(dir, "hello")).toMatchObject({ event: "welcome", port, token: "t", pid: proc.pid });
  }, DAEMON_TEST_TIMEOUT);

  test("요건이 다르거나 없으면 거절하고, ping 은 확인 없이 토큰 없이 답한다", async () => {
    const dir = home();
    await ready(spawnDaemon(dir, { SOGUEM_CLIENT_REQUIREMENT: 'identifier "com.example.nope"' }));
    expect(await control(dir, "hello")).toMatchObject({ event: "refused" });
    const pong = await control(dir, "ping");
    expect(pong).toMatchObject({ event: "pong", attended: 0 });
    expect(JSON.stringify(pong)).not.toContain("token");

    const bare = home();
    await ready(spawnDaemon(bare));
    expect(await control(bare, "hello")).toMatchObject({ event: "refused" });
  }, DAEMON_TEST_TIMEOUT);
});

describe("CLI 접속 정보", () => {
  const endpointOf = (dir: string) => JSON.parse(readFileSync(join(dir, APP_ENDPOINT_FILE), "utf8")) as AppEndpoint;

  test("준비되면 포트·CLI 토큰·pid 를 0600 파일로 알리고, 내려갈 때 지운다", async () => {
    const dir = home();
    const proc = spawnDaemon(dir);
    const { port } = await ready(proc);
    const endpoint = endpointOf(dir);
    expect(endpoint).toMatchObject({ port, pid: proc.pid });
    expect(endpoint.token.length).toBeGreaterThanOrEqual(40);
    expect(endpoint.token).not.toBe("t");
    expect(statSync(join(dir, APP_ENDPOINT_FILE)).mode & 0o777).toBe(0o600);
    proc.kill("SIGTERM");
    expect(await proc.exited).toBe(0);
    expect(existsSync(join(dir, APP_ENDPOINT_FILE))).toBe(false);
  }, DAEMON_TEST_TIMEOUT);

  test("켠 모듈의 연산을 CLI 클라이언트가 부르고, 켜지 않은 모듈의 연산은 쓸 수 없다고 답한다", async () => {
    const dir = home();
    seedLegacyStore(dir, [{ kind: "setting", id: INTEGRATION_SETTINGS_ID, value: { ...newIntegrationSettings({ modules: ["calendar"] }), id: INTEGRATION_SETTINGS_ID } }]);
    await ready(spawnDaemon(dir));
    expect(readdirSync(dir).some((name) => name.startsWith("soguem.sqlite3.migrated-"))).toBe(true);

    const endpoint = readEndpoint(dir);
    const events = await callApp<AppCalendarEvents>(APP_OPERATIONS.calendarEvents, { days: 1 }, endpoint);
    expect(events).toMatchObject({ events: [] });
    await expect(callApp(APP_OPERATIONS.meetingList, {}, endpoint)).rejects.toThrow("이 서버에서 쓸 수 없는 명령입니다 (meeting.list)");
  }, DAEMON_TEST_TIMEOUT);

  test("강제 종료된 데몬이 남긴 접속 정보는 CLI 가 떠 있지 않은 것으로 읽는다", async () => {
    const dir = home();
    const proc = spawnDaemon(dir);
    await ready(proc);
    proc.kill("SIGKILL");
    await proc.exited;
    expect(existsSync(join(dir, APP_ENDPOINT_FILE))).toBe(true);
    expect(() => readEndpoint(dir)).toThrow("soguem 서버가 떠 있지 않습니다");
  }, DAEMON_TEST_TIMEOUT);
});
