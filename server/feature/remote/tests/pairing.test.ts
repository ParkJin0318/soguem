import { afterEach, describe, expect, test } from "bun:test";
import { LocalStore } from "../../../core/data/local-store.ts";
import { PAIR_CODE_TTL_MS, PAIR_COOKIE, PAIR_MAX_FAILURES, RemotePairing, cookieValue, needsPairing } from "../pairing.ts";

const stores: LocalStore[] = [];

function setup(start = 1_000_000) {
  const store = LocalStore.temporary();
  stores.push(store);
  let now = start;
  const pairing = new RemotePairing({ store, now: () => now });
  return { store, pairing, advance: (ms: number) => { now += ms; } };
}

function cookieOf(pairing: RemotePairing): string {
  return pairing.cookie(true).split(";")[0]!;
}

afterEach(() => {
  for (const store of stores.splice(0)) store.close();
});

describe("연결 코드", () => {
  test("여섯 자리 코드를 만들고 만료 시각을 알린다", () => {
    const { pairing } = setup();
    const code = pairing.start();
    expect(code.code).toMatch(/^\d{6}$/);
    expect(Date.parse(code.expiresAt)).toBe(1_000_000 + PAIR_CODE_TTL_MS);
    expect(pairing.current()).toEqual(code);
  });

  test("맞는 코드는 만료 전까지 여러 기기가 쓸 수 있다", () => {
    const { pairing } = setup();
    const { code } = pairing.start();
    expect(pairing.redeem(code)).toBe("paired");
    expect(pairing.redeem(code)).toBe("paired");
  });

  test("만료된 코드와 만들지 않은 코드는 expired 다", () => {
    const { pairing, advance } = setup();
    expect(pairing.redeem("123456")).toBe("expired");
    const { code } = pairing.start();
    advance(PAIR_CODE_TTL_MS);
    expect(pairing.current()).toBeUndefined();
    expect(pairing.redeem(code)).toBe("expired");
  });

  test(`${PAIR_MAX_FAILURES}번 틀리면 코드를 버린다`, () => {
    const { pairing } = setup();
    const { code } = pairing.start();
    const wrong = code === "000000" ? "000001" : "000000";
    for (let attempt = 0; attempt < PAIR_MAX_FAILURES; attempt += 1) expect(pairing.redeem(wrong)).toBe("wrong");
    expect(pairing.current()).toBeUndefined();
    expect(pairing.redeem(code)).toBe("expired");
  });

  test("형식이 다른 입력은 틀린 것으로 센다", () => {
    const { pairing } = setup();
    pairing.start();
    expect(pairing.redeem("12345")).toBe("wrong");
    expect(pairing.redeem("abcdef")).toBe("wrong");
  });
});

describe("연결 쿠키", () => {
  test("쿠키의 비밀키가 맞을 때만 들인다", () => {
    const { pairing } = setup();
    const cookie = cookieOf(pairing);
    expect(pairing.authorized(`theme=dark; ${cookie}`)).toBe(true);
    expect(pairing.authorized(null)).toBe(false);
    expect(pairing.authorized(`${PAIR_COOKIE}=nope`)).toBe(false);
  });

  test("비밀키는 저장돼서 다시 띄워도 같다", () => {
    const { store, pairing } = setup();
    const cookie = cookieOf(pairing);
    expect(new RemotePairing({ store }).authorized(cookie)).toBe(true);
  });

  test("모두 끊으면 비밀키가 바뀌고 남은 코드도 버린다", () => {
    const { store, pairing } = setup();
    const cookie = cookieOf(pairing);
    pairing.start();
    pairing.reset();
    expect(pairing.authorized(cookie)).toBe(false);
    expect(pairing.current()).toBeUndefined();
    expect(new RemotePairing({ store }).authorized(cookie)).toBe(false);
  });

  test("HttpOnly·SameSite=Strict 이고 https 에서만 Secure 를 붙인다", () => {
    const { pairing } = setup();
    expect(pairing.cookie(true)).toContain("; HttpOnly; SameSite=Strict; Secure");
    expect(pairing.cookie(false)).not.toContain("Secure");
  });

  test("쿠키 머리에서 이름이 같은 값만 꺼낸다", () => {
    expect(cookieValue("a=1; soguem_remote=xyz; b=2", PAIR_COOKIE)).toBe("xyz");
    expect(cookieValue("soguem_remote_old=1", PAIR_COOKIE)).toBeUndefined();
  });
});

describe("연결이 필요한 길", () => {
  test("소켓과 /api 는 연결이 필요하고 PWA 파일과 연결 길은 아니다", () => {
    expect(needsPairing("/api/stream", true)).toBe(true);
    expect(needsPairing("/api/push/key", false)).toBe(true);
    expect(needsPairing("/api/push/resubscribe", false)).toBe(true);
    expect(needsPairing("/api/pair", false)).toBe(false);
    expect(needsPairing("/", false)).toBe(false);
    expect(needsPairing("/assets/index.js", false)).toBe(false);
  });
});
