import { describe, expect, test } from "bun:test";
import { gate, type GatePolicy } from "../gate.ts";

const POLICY: GatePolicy = { allowedLogins: ["me@example.com"], allowLocalhost: true, funnelOn: false, trustedHosts: ["mac.tail1234.ts.net"] };

function check(headers: Record<string, string>, options: { method?: string; upgrade?: boolean; policy?: Partial<GatePolicy> } = {}) {
  return gate({ method: options.method ?? "GET", headers: new Headers(headers), upgrade: options.upgrade ?? false }, { ...POLICY, ...options.policy });
}

describe("폰 리스너의 문지기", () => {
  test("모르는 호스트는 421 — DNS 리바인딩", () => {
    expect(check({ host: "evil.example.com" })).toMatchObject({ ok: false, status: 421 });
  });

  test("serve 로 온 허용 로그인은 들인다 — 대소문자를 가리지 않는다", () => {
    expect(check({ host: "mac.tail1234.ts.net", "tailscale-user-login": "Me@Example.com" })).toEqual({ ok: true, viaServe: true, login: "Me@Example.com" });
  });

  test("serve 가 Host 를 127.0.0.1 로 바꿔 넘겨도 로그인 머리로 serve 임을 안다", () => {
    expect(check({ host: "127.0.0.1:47615", "tailscale-user-login": "other@example.com" })).toMatchObject({ ok: false, status: 403 });
  });

  test("로그인 머리가 없는 serve 요청(태그 기기)은 막는다", () => {
    expect(check({ host: "mac.tail1234.ts.net", "x-forwarded-for": "100.64.0.2" })).toMatchObject({ ok: false, status: 403 });
  });

  test("Funnel 이 켜져 있으면 허용 로그인이어도 막는다", () => {
    expect(check({ host: "mac.tail1234.ts.net", "tailscale-user-login": "me@example.com" }, { policy: { funnelOn: true } }))
      .toMatchObject({ ok: false, status: 403 });
  });

  test("이 맥에서 바로 여는 접속은 설정이 허용할 때만", () => {
    expect(check({ host: "127.0.0.1:47615" })).toEqual({ ok: true, viaServe: false });
    expect(check({ host: "127.0.0.1:47615" }, { policy: { allowLocalhost: false } })).toMatchObject({ ok: false, status: 403 });
  });

  test("소켓과 쓰기 요청은 Origin 이 자기 주소일 때만 — serve 가 Host 를 바꿔도 MagicDNS 이름으로 알아본다", () => {
    const serve = { host: "127.0.0.1:47615", "tailscale-user-login": "me@example.com" };
    expect(check({ ...serve, origin: "https://mac.tail1234.ts.net" }, { upgrade: true })).toMatchObject({ ok: true });
    expect(check({ ...serve, origin: "https://evil.example.com" }, { upgrade: true })).toMatchObject({ ok: false, status: 403 });
    expect(check({ host: "127.0.0.1:47615", origin: "http://localhost:3000" }, { method: "POST" })).toMatchObject({ ok: false, status: 403 });
  });

  test("읽기 요청은 Origin 을 보지 않는다", () => {
    expect(check({ host: "127.0.0.1:47615", origin: "http://localhost:3000" })).toMatchObject({ ok: true });
  });
});
