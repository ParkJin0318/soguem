import { connect, type ClientHttp2Session, type ClientHttp2Stream } from "node:http2";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { t } from "../../../shared/i18n.ts";

const SERVICE = "/android.emulation.control.EmulatorController";
const JWT_ISSUER = "gradle-utp-emulator-control";
const JWT_LIFETIME_SECONDS = 3_600;
const JWK_PICKUP_MS = 5_000;
const UNARY_TIMEOUT_MS = 15_000;

const EMULATOR_METHODS = [
  "getStatus", "getScreenshot", "streamScreenshot", "sendTouch", "sendKey", "sendMouse", "setClipboard", "getDisplayConfigurations",
  "setPhysicalModel",
] as const;
export type EmulatorMethod = (typeof EMULATOR_METHODS)[number];

export interface EmulatorAuth {
  port: number;
  token?: string;
  jwks?: string;
  jwkActive?: string;
}

export interface ServerStream {
  cancel(): void;
}

class GrpcError extends Error {
  constructor(readonly code: number, message: string) {
    super(message);
  }
}

export class GrpcFrameReader {
  private chunks: Uint8Array[] = [];
  private size = 0;

  push(chunk: Uint8Array, emit: (message: Uint8Array) => void): void {
    this.chunks.push(chunk);
    this.size += chunk.length;
    for (;;) {
      if (this.size < 5) return;
      const head = this.peek(5);
      const length = new DataView(head.buffer, head.byteOffset, 5).getUint32(1);
      if (this.size < 5 + length) return;
      const frame = this.take(5 + length);
      emit(frame.subarray(5));
    }
  }

  private peek(count: number): Uint8Array {
    if (this.chunks[0]!.length >= count) return this.chunks[0]!.subarray(0, count);
    return this.join(count, false);
  }

  private take(count: number): Uint8Array {
    return this.join(count, true);
  }

  private join(count: number, consume: boolean): Uint8Array {
    const first = this.chunks[0]!;
    if (first.length >= count) {
      const out = first.subarray(0, count);
      if (consume) {
        if (first.length === count) this.chunks.shift();
        else this.chunks[0] = first.subarray(count);
        this.size -= count;
      }
      return out;
    }
    const out = new Uint8Array(count);
    let filled = 0;
    let index = 0;
    while (filled < count) {
      const chunk = this.chunks[index]!;
      const part = Math.min(chunk.length, count - filled);
      out.set(chunk.subarray(0, part), filled);
      filled += part;
      if (consume) {
        if (part === chunk.length) {
          this.chunks.shift();
        } else {
          this.chunks[index] = chunk.subarray(part);
          index += 1;
        }
      } else {
        index += 1;
      }
    }
    if (consume) this.size -= count;
    return out;
  }
}

function frame(message: Uint8Array): Uint8Array {
  const out = new Uint8Array(message.length + 5);
  new DataView(out.buffer).setUint32(1, message.length);
  out.set(message, 5);
  return out;
}

function base64url(bytes: Uint8Array | string): string {
  return Buffer.from(bytes).toString("base64url");
}

export class EmulatorChannel {
  private session: ClientHttp2Session | undefined;
  private jwt: { value: string; expires: number } | undefined;
  private key: Promise<CryptoKey> | undefined;
  private readonly streams = new Set<ClientHttp2Stream>();

  constructor(private readonly auth: EmulatorAuth) {}

  async unary(method: EmulatorMethod, request: Uint8Array): Promise<Uint8Array> {
    const stream = await this.open(method);
    return new Promise((resolve, reject) => {
      const reader = new GrpcFrameReader();
      let reply: Uint8Array | undefined;
      const timer = setTimeout(() => { stream.close(); reject(new GrpcError(4, t("{method}: no response", { method }))); }, UNARY_TIMEOUT_MS);
      stream.on("data", (chunk: Buffer) => reader.push(chunk, (message) => { reply = message; }));
      this.onStatus(stream, method, (error) => {
        clearTimeout(timer);
        if (error !== undefined) reject(error);
        else resolve(reply ?? new Uint8Array(0));
      });
      stream.end(frame(request));
    });
  }

  async serverStream(
    method: EmulatorMethod, request: Uint8Array, onMessage: (message: Uint8Array) => void, onEnd: (error?: Error) => void,
  ): Promise<ServerStream> {
    const stream = await this.open(method);
    const reader = new GrpcFrameReader();
    stream.on("data", (chunk: Buffer) => reader.push(chunk, onMessage));
    this.onStatus(stream, method, onEnd);
    stream.end(frame(request));
    return { cancel: () => stream.close() };
  }

  close(): void {
    for (const stream of this.streams) stream.close();
    this.streams.clear();
    this.session?.close();
    this.session = undefined;
  }

  private async open(method: EmulatorMethod): Promise<ClientHttp2Stream> {
    const authorization = `Bearer ${await this.credential()}`;
    if (this.session === undefined || this.session.closed || this.session.destroyed) {
      const session = connect(`http://127.0.0.1:${this.auth.port}`);
      session.on("error", () => undefined);
      session.on("close", () => { if (this.session === session) this.session = undefined; });
      this.session = session;
    }
    const stream = this.session.request({
      ":method": "POST", ":path": `${SERVICE}/${method}`, "content-type": "application/grpc", te: "trailers", authorization,
    });
    this.streams.add(stream);
    stream.on("close", () => this.streams.delete(stream));
    return stream;
  }

  private onStatus(stream: ClientHttp2Stream, method: string, done: (error?: Error) => void): void {
    let finished = false;
    const finish = (error?: Error) => {
      if (finished) return;
      finished = true;
      done(error);
    };
    const check = (headers: Record<string, unknown>) => {
      const status = headers["grpc-status"];
      if (status === undefined) return;
      const code = Number(status);
      if (code === 0) finish();
      else finish(new GrpcError(code, `${method}: ${decodeURIComponent(String(headers["grpc-message"] ?? t("gRPC status {code}", { code })))}`));
    };
    stream.on("response", (headers) => {
      const status = headers[":status"];
      if (status !== undefined && status !== 200) finish(new GrpcError(14, `${method}: HTTP ${status}`));
      else check(headers);
    });
    stream.on("trailers", check);
    stream.on("error", (error) => finish(error));
    stream.on("close", () => finish(new GrpcError(1, t("{method}: connection lost", { method }))));
  }

  private async credential(): Promise<string> {
    if (this.auth.token !== undefined) return this.auth.token;
    const now = Math.floor(Date.now() / 1000);
    if (this.jwt !== undefined && this.jwt.expires - 60 > now) return this.jwt.value;
    if (this.auth.jwks === undefined) throw new Error(t("The emulator's gRPC credentials (token or JWK folder) are missing"));
    this.key ??= this.registerKey(this.auth.jwks, this.auth.jwkActive);
    const key = await this.key;
    const header = base64url(JSON.stringify({ alg: "ES256", kid: KEY_ID }));
    const payload = base64url(JSON.stringify({
      iss: JWT_ISSUER, aud: EMULATOR_METHODS.map((name) => `${SERVICE}/${name}`), iat: now - 5, exp: now + JWT_LIFETIME_SECONDS,
    }));
    const signature = new Uint8Array(await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key, new TextEncoder().encode(`${header}.${payload}`)));
    this.jwt = { value: `${header}.${payload}.${base64url(signature)}`, expires: now + JWT_LIFETIME_SECONDS };
    return this.jwt.value;
  }

  private async registerKey(directory: string, active: string | undefined): Promise<CryptoKey> {
    const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]) as CryptoKeyPair;
    const { kty, crv, x, y } = await crypto.subtle.exportKey("jwk", pair.publicKey);
    writeFileSync(join(directory, `${KEY_ID}.jwk`), JSON.stringify({ keys: [{ kty, crv, x, y, kid: KEY_ID, alg: "ES256", use: "sig" }] }), { mode: 0o600 });
    if (active !== undefined) {
      const deadline = Date.now() + JWK_PICKUP_MS;
      while (Date.now() < deadline) {
        if (existsSync(active) && readFileSync(active, "utf8").includes(KEY_ID)) break;
        await Bun.sleep(100);
      }
    }
    return pair.privateKey;
  }
}

const KEY_ID = `soguem-${process.pid}`;
