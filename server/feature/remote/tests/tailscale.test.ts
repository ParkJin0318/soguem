import { describe, expect, test } from "bun:test";
import type { ProcessResult, ProcessRunning } from "../../../core/data/process-runner.ts";
import { Tailscale, parseServeStatus, parseStatus } from "../tailscale.ts";

const STATUS = {
  BackendState: "Running",
  Self: { DNSName: "mac.tail1234.ts.net.", UserID: 7 },
  User: { "7": { LoginName: "me@example.com" }, "9": { LoginName: "colleague@example.com" } },
  CertDomains: ["mac.tail1234.ts.net"],
  Peer: {
    a: { OS: "iOS", HostName: "iPhone", UserID: 7, Online: true },
    b: { OS: "iOS", HostName: "colleague-phone", UserID: 9, Online: true },
    c: { OS: "linux", HostName: "server", UserID: 7, Online: true },
  },
};

describe("tailscale status 읽기", () => {
  test("로그인·MagicDNS 이름·HTTPS 와 이 맥 소유자의 폰만 센다", () => {
    expect(parseStatus(STATUS)).toEqual({
      loggedIn: true, dnsName: "mac.tail1234.ts.net", loginName: "me@example.com", httpsEnabled: true,
      phones: [{ name: "iPhone", online: true }],
    });
  });

  test("serve 가 이 포트로 프록시하면 PWA 주소를 낸다 — 443 은 포트를 붙이지 않는다", () => {
    const json = { Web: { "mac.tail1234.ts.net:443": { Handlers: { "/": { Proxy: "http://127.0.0.1:47615" } } } } };
    expect(parseServeStatus(json, 47615)).toEqual({ configured: true, funnel: false, url: "https://mac.tail1234.ts.net" });
    expect(parseServeStatus(json, 5173)).toEqual({ configured: false, funnel: false });
  });

  test("Funnel 이 하나라도 켜져 있으면 알린다", () => {
    expect(parseServeStatus({ AllowFunnel: { "mac.tail1234.ts.net:443": true } }, 47615)).toMatchObject({ funnel: true });
  });
});

describe("Tailscale", () => {
  function runner(stdout: string, exitCode = 0): ProcessRunning & { calls: { args: string[]; environment?: Readonly<Record<string, string>> }[] } {
    const calls: { args: string[]; environment?: Readonly<Record<string, string>> }[] = [];
    return {
      calls,
      run: async (_executable, args, options): Promise<ProcessResult> => {
        calls.push({ args, ...(options?.environment !== undefined ? { environment: options.environment } : {}) });
        return { exitCode, stdout, stderr: "" } as ProcessResult;
      },
    };
  }

  test("설치되지 않았으면 부르지 않고 없다고 답한다", async () => {
    const run = runner("{}");
    const tailscale = new Tailscale(run, () => false, () => "");
    expect(await tailscale.status()).toEqual({ installed: false, loggedIn: false, httpsEnabled: false, phones: [] });
    expect(run.calls).toEqual([]);
  });

  test("CLI 로 뜨게 TAILSCALE_BE_CLI 를 넘긴다 — launchd 가 띄운 서버에는 TERM 이 없다", async () => {
    const run = runner(JSON.stringify(STATUS));
    const tailscale = new Tailscale(run, (path) => path === "/opt/homebrew/bin/tailscale", () => "");
    expect(await tailscale.status()).toMatchObject({ installed: true, loggedIn: true });
    expect(run.calls[0]).toEqual({ args: ["status", "--json"], environment: { TAILSCALE_BE_CLI: "1" } });
  });

  test("status 가 JSON 이 아니면 그 글을 까닭으로 싣는다", async () => {
    const tailscale = new Tailscale(runner("not json"), () => true, () => "");
    expect(await tailscale.status()).toMatchObject({ installed: true, loggedIn: false, error: "not json" });
  });
});
