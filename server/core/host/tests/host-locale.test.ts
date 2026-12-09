import { afterEach, describe, expect, test } from "bun:test";
import type { CoreServices } from "../../../app/assembly.ts";
import { AppHost, type HostServer } from "../host.ts";
import { LOCALE_TOPIC, type LocaleStateValue } from "../../../../shared/protocol/app.ts";
import type { IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import type { Locale } from "../../../../shared/i18n.ts";
import { LocalStore } from "../../data/local-store.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];

  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value: structuredClone(value) });
  }

  emit(): void {}

  registerIntent(_name: string, _handler: IntentHandler): void {}

  last<T>(topic: string): T | undefined {
    return this.published.findLast((entry) => entry.topic === topic)?.value as T | undefined;
  }
}

const services = (): CoreServices => ({ packsRoot: "/packs", sources: [], meetingNotices: [], router: { handle: async () => true } }) as unknown as CoreServices;

const hosts: AppHost[] = [];
afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
});

function make(saved?: Locale) {
  const server = new FakeServer();
  const store = LocalStore.temporary();
  if (saved !== undefined) store.upsert("setting", newIntegrationSettings({ locale: saved }));
  const applied: Locale[] = [];
  const host = new AppHost({ server, store, assemble: services, locale: (locale) => applied.push(locale) });
  hosts.push(host);
  return { server, host, applied };
}

describe("언어 — 설정의 언어를 서버에 걸고 화면에 알린다", () => {
  test("저장된 언어를 띄울 때 바로 걸고 locale 주제로 낸다", async () => {
    const { server, host, applied } = make("ko");
    expect(applied).toEqual(["ko"]);
    await host.bootstrap();
    expect(server.last<LocaleStateValue>(LOCALE_TOPIC)).toEqual({ locale: "ko" });
  });

  test("언어를 바꿔 저장하면 서버의 언어와 locale 주제가 따라 바뀐다", async () => {
    const { server, host, applied } = make("en");
    await host.bootstrap();
    expect(server.last<LocaleStateValue>(LOCALE_TOPIC)).toEqual({ locale: "en" });
    await host.saveSettings({ ...host.settings, locale: "ko" });
    expect(applied.at(-1)).toBe("ko");
    expect(server.last<LocaleStateValue>(LOCALE_TOPIC)).toEqual({ locale: "ko" });
  });

  test("첫 설정 중에 고른 언어는 저장 전에도 바로 걸리고, 설정을 마친 뒤에는 미리보기로 바뀌지 않는다", async () => {
    const { server, host, applied } = make();
    await host.bootstrap();
    expect(server.last<LocaleStateValue>(LOCALE_TOPIC)).toEqual({ locale: "en" });
    host.previewLocale("ko");
    expect(applied.at(-1)).toBe("ko");
    expect(server.last<LocaleStateValue>(LOCALE_TOPIC)).toEqual({ locale: "ko" });
    await host.saveSettings({ ...host.settings, locale: "ko" });
    host.previewLocale("en");
    expect(server.last<LocaleStateValue>(LOCALE_TOPIC)).toEqual({ locale: "ko" });
  });

  test("첫 설정 중에 고른 언어로 모듈의 주제도 다시 낸다 — 앞 언어로 지은 이름이 화면에 남지 않는다", async () => {
    const { host, applied } = make();
    const republished: (Locale | undefined)[] = [];
    host.use({ name: "probe", reload: () => { republished.push(applied.at(-1)); } });
    await host.bootstrap();
    republished.length = 0;
    host.previewLocale("ko");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(republished).toEqual(["ko"]);
  });
});
