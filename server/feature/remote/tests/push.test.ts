import { describe, expect, test } from "bun:test";
import { LocalStore } from "../../../core/data/local-store.ts";
import { PhonePush } from "../push.ts";
import { base64url, encryptPayload, fromBase64url, vapidAuthorization, generateVapidKeys } from "../web-push.ts";

const encoder = new TextEncoder();

async function hkdf(salt: Uint8Array<ArrayBuffer>, ikm: Uint8Array<ArrayBuffer>, info: Uint8Array<ArrayBuffer>, length: number) {
  const key = await crypto.subtle.importKey("raw", ikm, "HKDF", false, ["deriveBits"]);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt, info }, key, length * 8));
}

async function decrypt(body: Uint8Array, receiver: CryptoKeyPair, auth: Uint8Array<ArrayBuffer>): Promise<string> {
  const salt = body.slice(0, 16);
  const idLength = body[20]!;
  const senderPublic = body.slice(21, 21 + idLength);
  const ciphertext = body.slice(21 + idLength);
  const receiverPublic = new Uint8Array(await crypto.subtle.exportKey("raw", receiver.publicKey));
  const senderKey = await crypto.subtle.importKey("raw", senderPublic, { name: "ECDH", namedCurve: "P-256" }, false, []);
  const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: "ECDH", public: senderKey }, receiver.privateKey, 256));
  const info = new Uint8Array([...encoder.encode("WebPush: info\0"), ...receiverPublic, ...senderPublic]);
  const ikm = await hkdf(auth, shared, info, 32);
  const cek = await hkdf(salt, ikm, encoder.encode("Content-Encoding: aes128gcm\0"), 16);
  const nonce = await hkdf(salt, ikm, encoder.encode("Content-Encoding: nonce\0"), 12);
  const key = await crypto.subtle.importKey("raw", cek, "AES-GCM", false, ["decrypt"]);
  const plain = new Uint8Array(await crypto.subtle.decrypt({ name: "AES-GCM", iv: nonce }, key, ciphertext));
  expect(plain[plain.length - 1]).toBe(0x02);
  return new TextDecoder().decode(plain.slice(0, -1));
}

async function receiver() {
  const pair = await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveBits"]) as CryptoKeyPair;
  const auth = crypto.getRandomValues(new Uint8Array(16));
  const p256dh = base64url(new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)));
  return { pair, auth, keys: { p256dh, auth: base64url(auth) } };
}

describe("Web Push 본문", () => {
  test("받는 쪽 키로 풀면 보낸 글이 그대로 나온다", async () => {
    const phone = await receiver();
    const body = await encryptPayload({ endpoint: "https://push.example/1", keys: phone.keys }, encoder.encode("{\"title\":\"질문\"}"));
    expect(await decrypt(body, phone.pair, fromBase64url(phone.keys.auth))).toBe("{\"title\":\"질문\"}");
  });

  test("VAPID 머리는 푸시 서비스의 출처를 aud 로 싣고 공개 키를 붙인다", async () => {
    const keys = await generateVapidKeys();
    const header = await vapidAuthorization("https://web.push.apple.com/abc", keys, "mailto:me@example.com", 0);
    const [, token = "", key = ""] = /^vapid t=([^,]+), k=(.+)$/.exec(header) ?? [];
    expect(key).toBe(keys.publicKey);
    const claims = JSON.parse(new TextDecoder().decode(fromBase64url(token.split(".")[1]!)));
    expect(claims).toEqual({ aud: "https://web.push.apple.com", exp: 12 * 3600, sub: "mailto:me@example.com" });
  });
});

describe("폰 푸시", () => {
  function make() {
    const store = LocalStore.temporary();
    const sent: { endpoint: string; headers: Record<string, string> }[] = [];
    let status = 201;
    let now = 1_000_000;
    let changes = 0;
    const push = new PhonePush({
      store,
      changed: () => { changes += 1; },
      origin: () => "https://mac.tail1234.ts.net",
      fetcher: async (url, init) => {
        sent.push({ endpoint: url, headers: init.headers as Record<string, string> });
        return new Response("", { status });
      },
      now: () => now,
    });
    return {
      push, store, sent,
      setStatus: (next: number) => { status = next; },
      advance: (ms: number) => { now += ms; },
      changes: () => changes,
    };
  }

  test("VAPID 키는 한 번 만들어 DB 에 두고 다시 읽는다", async () => {
    const { push, store } = make();
    const first = await push.keys();
    const again = new PhonePush({ store, changed: () => {}, origin: () => undefined });
    expect((await again.keys()).publicKey).toBe(first.publicKey);
  });

  test("구독한 기기마다 보내고, 그 세션을 보고 있는 기기는 임차가 끝날 때까지 뺀다", async () => {
    const { push, sent, advance } = make();
    const phone = await receiver();
    const pad = await receiver();
    push.subscribe({ deviceId: "phone-0001", label: "iPhone", subscription: { endpoint: "https://push.example/phone", keys: phone.keys } });
    push.subscribe({ deviceId: "ipad-00001", label: "iPad", subscription: { endpoint: "https://push.example/ipad", keys: pad.keys } });
    push.setViewing("phone-0001", "s1");

    expect(await push.notify({ title: "질문", body: "세션 — 고를 것이 있습니다", sessionID: "s1" })).toEqual({ sent: 1, failed: 0 });
    expect(sent.map((entry) => entry.endpoint)).toEqual(["https://push.example/ipad"]);
    expect(sent[0]!.headers.Authorization).toContain("vapid t=");

    advance(46_000);
    expect(await push.notify({ title: "질문", body: "다시", sessionID: "s1" })).toEqual({ sent: 2, failed: 0 });
  });

  test("구독이 사라졌다고 하면(410) 구독을 지우고 까닭을 남긴다 — 기기는 남는다", async () => {
    const { push, setStatus } = make();
    const phone = await receiver();
    push.subscribe({ deviceId: "phone-0001", subscription: { endpoint: "https://push.example/phone", keys: phone.keys } });
    setStatus(410);
    expect(await push.notify({ title: "응답 완료", body: "끝", sessionID: "s1" })).toEqual({ sent: 0, failed: 1 });
    expect(push.devices()).toEqual([expect.objectContaining({ id: "phone-0001", label: "폰", subscribed: false, lastError: "410" })]);
  });

  test("시험 푸시는 그 기기 하나에만 가고, 구독이 없으면 까닭을 답한다", async () => {
    const { push, sent } = make();
    const phone = await receiver();
    expect(await push.test("phone-0001")).toMatchObject({ ok: false });
    push.subscribe({ deviceId: "phone-0001", subscription: { endpoint: "https://push.example/phone", keys: phone.keys } });
    push.subscribe({ deviceId: "ipad-00001", subscription: { endpoint: "https://push.example/ipad", keys: phone.keys } });
    expect(await push.test("phone-0001")).toEqual({ ok: true });
    expect(sent.map((entry) => entry.endpoint)).toEqual(["https://push.example/phone"]);
  });

  test("서비스 워커가 구독을 갈면 옛 endpoint 로 기기를 찾아 바꾼다", async () => {
    const { push } = make();
    const phone = await receiver();
    push.subscribe({ deviceId: "phone-0001", subscription: { endpoint: "https://push.example/old", keys: phone.keys } });
    expect(push.resubscribe("https://push.example/old", { endpoint: "https://push.example/new", keys: phone.keys })).toBe(true);
    expect(push.resubscribe("https://push.example/unknown", { endpoint: "https://push.example/x", keys: phone.keys })).toBe(false);
    push.remove("phone-0001");
    expect(push.devices()).toEqual([]);
  });
});
