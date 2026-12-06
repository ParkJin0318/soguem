import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { checkTools, runDoctor } from "../core/doctor.ts";
import { sandbox, withEnv, type Sandbox } from "../../../../../tools/tests/support/sandbox.ts";

let box: Sandbox;

beforeEach(() => {
  box = sandbox();
});
afterEach(() => {
  box.restore();
});

describe("env", () => {
  test("런타임·프록시·CA·경로·도구 다섯을 이 순서로 보고, 실패가 없다", async () => {
    const results = await runDoctor("env");
    expect(results.map((r) => r.name)).toEqual(["runtime", "proxy", "tls", "paths", "tools"]);
    for (const r of results) {
      expect(["ok", "warn"]).toContain(r.status);
      expect(r.detail).not.toBe("");
    }
    expect(results[0]!.detail).toBe(`bun ${Bun.version} · ${process.platform}/${process.arch}`);
    expect(results.some((r) => r.status === "fail")).toBe(false);
  });

  test("도구는 서버가 찾는 PATH 로 보고, 없으면 실패 대신 그 도구가 드는 커맨드를 경고로 알린다", () => {
    expect(checkTools(() => true)).toEqual({ name: "tools", status: "ok", detail: "git · gh · uv · pandoc (서버의 PATH)" });
    const missing = checkTools((name) => name !== "uv" && name !== "gh");
    expect(missing).toMatchObject({ status: "warn", detail: "서버의 PATH 에 없음: gh(Git 탭의 GitHub 클론), uv(wiki extract·transcribe·add·setup)" });
    expect(missing.hint).toContain("~/.local/bin·/opt/homebrew/bin·/usr/local/bin");
  });

  test("경로는 캐시 폴더를 보인다", async () => {
    const paths = (await runDoctor("env")).find((r) => r.name === "paths")!;
    expect(paths.detail).toBe(`cache=${box.cacheDir}`);
  });

  test("캐시 폴더를 만들 수 없으면 경로가 실패하고 HOME·XDG 를 보라고 한다", async () => {
    const file = join(box.cacheDir, "not-a-dir");
    mkdirSync(box.cacheDir, { recursive: true });
    writeFileSync(file, "");
    await withEnv({ SOGUEM_CLI_CACHE_DIR: join(file, "cache") }, async () => {
      const results = await runDoctor("env");
      const paths = results.find((r) => r.name === "paths")!;
      expect(paths.status).toBe("fail");
      expect(paths.detail).toStartWith("캐시 디렉터리를 만들 수 없습니다:");
      expect(paths.hint).toContain("XDG_CACHE_HOME");
      expect(results.some((r) => r.status === "fail")).toBe(true);
    });
  });

  test("프록시는 HTTPS_PROXY 가 있으면 그 값을, 없으면 직접 연결이라고 보인다", async () => {
    const proxy = async () => (await runDoctor("env")).find((r) => r.name === "proxy")!.detail;
    await withEnv({ HTTPS_PROXY: undefined, https_proxy: undefined }, async () => {
      expect(await proxy()).toBe("HTTPS_PROXY 미설정 (직접 연결)");
    });
    await withEnv({ HTTPS_PROXY: undefined, https_proxy: "http://proxy.test:8080" }, async () => {
      expect(await proxy()).toBe("HTTPS_PROXY=http://proxy.test:8080");
    });
  });

  test("NODE_TLS_REJECT_UNAUTHORIZED=0 이면 CA 와 상관없이 경고하고 끄라고 한다", async () => {
    await withEnv({ NODE_TLS_REJECT_UNAUTHORIZED: "0" }, async () => {
      const tls = (await runDoctor("env")).find((r) => r.name === "tls")!;
      expect([tls.status, tls.detail]).toEqual(["warn", "NODE_TLS_REJECT_UNAUTHORIZED=0 — 인증서 검증이 꺼져 있습니다"]);
      expect(tls.hint).toContain("해제하세요");
    });
  });
});
