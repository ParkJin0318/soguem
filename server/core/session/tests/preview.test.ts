import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PreviewService, detectConfiguration, withPort, type SpawnedServer } from "../preview.ts";
import { parseLaunchFile, type PreviewState } from "../../../../shared/session/preview.ts";
import { previewMcpServer } from "../preview-tools.ts";

const roots: string[] = [];
afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function folder(): string {
  const root = mkdtempSync(join(tmpdir(), "preview-"));
  roots.push(root);
  return root;
}

class FakeServer implements SpawnedServer {
  readonly pid = 4242;
  signals: string[] = [];
  private output: ((text: string) => void) | undefined;
  onOutput(listener: (text: string) => void): void { this.output = listener; }
  onExit(): void {}
  kill(signal: NodeJS.Signals): void { this.signals.push(signal); }
  print(text: string): void { this.output?.(text); }
}

function world(root: string) {
  const spawned: { command: string; args: string[]; cwd: string; env: Record<string, string>; server: FakeServer }[] = [];
  const published: PreviewState[] = [];
  const busy = new Set([3000]);
  const service = new PreviewService({
    publish: (_id, state) => published.push(state),
    environment: async () => ({ PATH: "/bin" }),
    seams: {
      spawn: (command, args, options) => {
        const server = new FakeServer();
        spawned.push({ command, args, ...options, server });
        return server;
      },
      listening: async (port) => port === 3001,
      free: async (port) => !busy.has(port),
    },
    timeouts: { ready: 2_000 },
  });
  service.track("s1", root);
  return { service, spawned, published };
}

describe("launch.json", () => {
  test("주석과 끝 쉼표를 받고, 명령도 주소도 없는 설정은 버린다", () => {
    const parsed = parseLaunchFile(`{
      // 개발 서버
      "version": "0.0.1",
      "autoVerify": false,
      "configurations": [
        { "name": "web", "runtimeExecutable": "npm", "runtimeArgs": ["run", "dev"], "port": 5173, }, /* 붙기만 */
        { "name": "remote", "url": "http://localhost:8080" },
        { "name": "broken" },
      ],
    }`);
    expect(parsed).toEqual({
      version: "0.0.1", autoVerify: false,
      configurations: [
        { name: "web", runtimeExecutable: "npm", runtimeArgs: ["run", "dev"], port: 5173 },
        { name: "remote", url: "http://localhost:8080" },
      ],
    });
  });

  test("파일이 없으면 package.json 의 dev 스크립트와 프레임워크 포트로 짐작한다", () => {
    const root = folder();
    writeFileSync(join(root, "package.json"), JSON.stringify({ scripts: { dev: "vite", build: "vite build" } }));
    writeFileSync(join(root, "bun.lock"), "");
    expect(detectConfiguration(root)).toEqual({ name: "dev", runtimeExecutable: "bun", runtimeArgs: ["run", "dev"], port: 5173, autoPort: true });
    expect(withPort(["run", "dev", "--port", "5173", "--host"], 5174)).toEqual(["run", "dev", "--port", "5174", "--host"]);
  });
});

describe("PreviewService", () => {
  test("포트가 차 있으면 다음 빈 포트로 띄우고 PORT·--port 를 그 포트로 준다 — 짐작한 설정은 파일로 남는다", async () => {
    const root = folder();
    writeFileSync(join(root, "package.json"), JSON.stringify({ scripts: { dev: "next dev --port 3000" } }));
    const { service, spawned } = world(root);
    expect(service.state("s1")).toMatchObject({ configurations: ["dev"], detected: true });
    const server = await service.start("s1");
    expect(server).toEqual({ name: "dev", status: "running", url: "http://localhost:3001", port: 3001 });
    expect(spawned[0]).toMatchObject({ command: "npm", args: ["run", "dev"], cwd: root, env: { PATH: "/bin", PORT: "3001" } });
    expect(JSON.parse(readFileSync(join(root, ".claude", "launch.json"), "utf8")).configurations[0].name).toBe("dev");
    spawned[0]!.server.print("ready in 300ms\nlocal: http://localhost:3001\n");
    expect(service.logs("s1")).toBe("ready in 300ms\nlocal: http://localhost:3001");
    expect(service.stop("s1").map((state) => state.status)).toEqual(["stopped"]);
    expect(spawned[0]!.server.signals).toEqual(["SIGTERM"]);
  });

  test("preview_start 는 여는 길이 있으면 그 세션의 브라우저에 열고, 없으면 주소만 알린다", async () => {
    const root = folder();
    mkdirSync(join(root, ".claude"));
    writeFileSync(join(root, ".claude", "launch.json"), JSON.stringify({ configurations: [{ name: "app", url: "http://localhost:4000" }] }));
    const { service } = world(root);
    const start = previewMcpServer("s1", service).tools.find((each) => each.name === "preview_start")!;
    const text = (result: Awaited<ReturnType<typeof start.call>>) => result.content.map((part) => (part.type === "text" ? part.text : "")).join("");

    const closed = await start.call({ name: "app" });
    expect(closed.isError).toBeFalsy();
    expect(text(closed)).toContain("not open anywhere");
    expect(service.canOpen()).toBe(false);

    const opened: { session: string; url: string }[] = [];
    service.setOpener((session, url) => { opened.push({ session, url }); return true; });
    expect(text(await start.call({ name: "app" }))).toContain("open in the browser panel");
    expect(opened).toEqual([{ session: "s1", url: "http://localhost:4000" }]);

    service.setOpener(undefined);
    expect(service.open("s1", "http://localhost:4000")).toBe(false);
  });

  test("그 자리를 쓰는 세션이 다 닫히면 서버를 내린다", async () => {
    const root = folder();
    writeFileSync(join(root, "package.json"), JSON.stringify({ scripts: { start: "node server.js" } }));
    const { service, spawned } = world(root);
    await service.start("s1");
    service.retain(new Set());
    expect(spawned[0]!.server.signals).toEqual(["SIGTERM"]);
  });
});
