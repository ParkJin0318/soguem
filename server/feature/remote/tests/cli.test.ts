import { describe, expect, test } from "bun:test";
import { AppHost, type HostServer } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { REMOTE_INTENTS, REMOTE_PAIR_CODE, type RemoteServe, type RemoteStatus, type RemoteTailscale } from "../../../../shared/protocol/remote.ts";
import { APP_OPERATIONS, type AppRemotePair, type AppRemoteServe, type AppRemoteStatus } from "../../../../tools/src/app/protocol.ts";
import { install } from "../module.ts";
import type { Tailscale } from "../tailscale.ts";

const URL = "https://mac.tail1234.ts.net";

class FakeServer implements HostServer {
  intents = new Map<string, IntentHandler>();
  publish(): void {}
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
  run(name: string, args: unknown = {}): Promise<unknown> { return Promise.resolve(this.intents.get(name)!(args)); }
}

class FakeTailscale {
  served = 0;
  serve: RemoteServe = { configured: false, funnel: false };
  async status(): Promise<RemoteTailscale> {
    return { installed: true, loggedIn: true, dnsName: "mac.tail1234.ts.net", loginName: "me@example.com", httpsEnabled: true, phones: [] };
  }
  async serveStatus(): Promise<RemoteServe> {
    return this.serve;
  }
  async registerServe(): Promise<{ ok: boolean; output: string; serve: RemoteServe }> {
    this.served += 1;
    this.serve = { configured: true, funnel: false, url: URL };
    return { ok: true, output: "Available within your tailnet", serve: this.serve };
  }
}

function make(): { host: AppHost; server: FakeServer; tailscale: FakeTailscale } {
  const server = new FakeServer();
  const host = new AppHost({
    server, store: LocalStore.temporary(), assemble: () => ({}) as unknown as BaseServices,
    defaultSettings: () => newIntegrationSettings({ modules: ["remote"] }),
  });
  const tailscale = new FakeTailscale();
  host.use(install(host, { tailscale: tailscale as unknown as Tailscale, pwaRoot: "/nonexistent" }));
  return { host, server, tailscale };
}

describe("폰 원격 CLI 연산 — 앱 설정 화면의 intent 와 같은 일을 한다", () => {
  test("pair 는 앱의 연결 코드와 같은 코드를 만들고 status 는 코드 없이 만료 시각만 싣는다", async () => {
    const { host, server } = make();
    const paired = await host.callCli(APP_OPERATIONS.remotePair, {}) as AppRemotePair;
    expect(paired.code).toMatch(REMOTE_PAIR_CODE);
    expect(Date.parse(paired.expiresAt)).toBeGreaterThan(Date.now());
    expect(paired.url).toBeUndefined();

    const status = await host.callCli(APP_OPERATIONS.remoteStatus, {}) as AppRemoteStatus;
    expect(status.pairing).toEqual({ expiresAt: paired.expiresAt });
    expect(status.allowedLogins).toEqual(["me@example.com"]);
    expect(JSON.stringify(status)).not.toContain(paired.code);

    const reset = await server.run(REMOTE_INTENTS.pairReset) as RemoteStatus;
    expect(reset.pairing).toBeUndefined();
  });

  test("serve 는 --confirm 없이는 미리 보기만 하고 tailscale 을 건드리지 않는다", async () => {
    const { host, tailscale } = make();
    await expect(host.callCli(APP_OPERATIONS.remoteServe, {})).rejects.toThrow("dry-run: tailscale serve 등록");
    expect(tailscale.served).toBe(0);

    const served = await host.callCli(APP_OPERATIONS.remoteServe, { confirm: true }) as AppRemoteServe;
    expect(tailscale.served).toBe(1);
    expect(served).toMatchObject({ ok: true, status: { serve: { configured: true, url: URL } } });
    expect((await host.callCli(APP_OPERATIONS.remotePair, {}) as AppRemotePair).url).toBe(URL);
  });

  test("pair reset 도 --confirm 이 있어야 연결을 끊는다", async () => {
    const { host } = make();
    await host.callCli(APP_OPERATIONS.remotePair, {});
    await expect(host.callCli(APP_OPERATIONS.remotePairReset, {})).rejects.toThrow("dry-run: 폰 연결을 모두 끊는다");
    expect((await host.callCli(APP_OPERATIONS.remoteStatus, {}) as AppRemoteStatus).pairing).toBeDefined();
    const reset = await host.callCli(APP_OPERATIONS.remotePairReset, { confirm: true }) as AppRemoteStatus;
    expect(reset.pairing).toBeUndefined();
  });
});
