import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";
import { AgentError, AgentUnsupported } from "../connection/errors.ts";
import { t } from "../../shared/i18n.ts";

const SERVICE = "exa.language_server_pb.LanguageServerService";
const PORT_LINE = /listening on random port at (\d+) for HTTP\s*$/m;
const LOG_PREFIX = "acp-server-";

export const AGY_CSRF_ENV = "ANTIGRAVITY_SERVER_CSRF_TOKEN";

const sleep = (milliseconds: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, milliseconds));

export class AgyLanguageServer {
  private port: number | undefined;

  constructor(private readonly init: { csrf: string; home: string; pid: () => number | undefined; dataRoot?: string }) {}

  private logFile(): string | undefined {
    const pid = this.init.pid();
    if (pid === undefined) return undefined;
    const directory = join(this.init.dataRoot ?? join(this.init.home, ".gemini", "antigravity-cli"), "log");
    try {
      const name = readdirSync(directory).find((entry) => entry.startsWith(LOG_PREFIX) && entry.endsWith(`-${pid}.log`));
      return name === undefined ? undefined : join(directory, name);
    } catch {
      return undefined;
    }
  }

  private readPort(): number | undefined {
    const file = this.logFile();
    if (file === undefined) return undefined;
    try {
      const match = PORT_LINE.exec(readFileSync(file, "utf8").slice(0, 64 * 1024));
      return match === null ? undefined : Number(match[1]);
    } catch {
      return undefined;
    }
  }

  async available(timeoutMs = 3_000): Promise<boolean> {
    if (this.port !== undefined) return true;
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      this.port = this.readPort();
      if (this.port !== undefined) return true;
      if (this.init.pid() === undefined || Date.now() >= deadline) return false;
      await sleep(100);
    }
  }

  async call(method: string, body: JSONObject = {}, timeoutMs = 30_000): Promise<JSONValue> {
    if (!(await this.available(0))) throw new AgentUnsupported(t("Couldn't connect to the agy server."));
    const response = await fetch(`http://127.0.0.1:${this.port}/${SERVICE}/${method}`, {
      method: "POST",
      headers: { "content-type": "application/json", "connect-protocol-version": "1", "x-codeium-csrf-token": this.init.csrf },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
    const text = await response.text();
    let parsed: JSONValue;
    try {
      parsed = text === "" ? {} : JSON.parse(text) as JSONValue;
    } catch {
      parsed = text;
    }
    if (!response.ok) {
      const message = typeof parsed === "object" && parsed !== null && !Array.isArray(parsed) && typeof parsed.message === "string" ? parsed.message : text;
      throw new AgentError("rejected", message.replace(/\s*\(error ID: [0-9a-f]+\)\s*$/, "").replace(/^[a-z_]+: /, ""));
    }
    return parsed;
  }

  async *stream(method: string, body: JSONObject, signal: AbortSignal): AsyncGenerator<JSONValue> {
    if (!(await this.available(0))) throw new AgentUnsupported(t("Couldn't connect to the agy server."));
    const json = new TextEncoder().encode(JSON.stringify(body));
    const envelope = new Uint8Array(ENVELOPE_HEAD + json.length);
    new DataView(envelope.buffer).setUint32(1, json.length, false);
    envelope.set(json, ENVELOPE_HEAD);
    let response: Response;
    try {
      response = await fetch(`http://127.0.0.1:${this.port}/${SERVICE}/${method}`, {
        method: "POST",
        headers: { "content-type": "application/connect+json", "connect-protocol-version": "1", "x-codeium-csrf-token": this.init.csrf },
        body: envelope, signal,
      });
    } catch (error) {
      if (signal.aborted) return;
      throw error;
    }
    if (!response.ok || response.body === null) throw new AgentError("rejected", t("The agy server rejected {method} ({status}).", { method, status: response.status }));
    const frames = new EnvelopeReader();
    try {
      for await (const chunk of response.body as unknown as AsyncIterable<Uint8Array>) {
        for (const frame of frames.push(chunk)) {
          if (!frame.end) {
            yield frame.message;
            continue;
          }
          const message = frame.message;
          const error = typeof message === "object" && message !== null && !Array.isArray(message) ? message.error : undefined;
          if (error !== undefined && error !== null) {
            const text = typeof error === "object" && !Array.isArray(error) && typeof error.message === "string" ? error.message : JSON.stringify(error);
            throw new AgentError("rejected", text);
          }
          return;
        }
      }
    } catch (error) {
      if (signal.aborted) return;
      throw error;
    }
  }
}

const ENVELOPE_HEAD = 5;
const END_STREAM = 0x02;

export class EnvelopeReader {
  private chunks: Uint8Array[] = [];
  private buffered = 0;

  push(chunk: Uint8Array): { end: boolean; message: JSONValue }[] {
    this.chunks.push(chunk);
    this.buffered += chunk.length;
    const frames: { end: boolean; message: JSONValue }[] = [];
    for (;;) {
      if (this.buffered < ENVELOPE_HEAD) return frames;
      const head = this.peek(ENVELOPE_HEAD);
      const length = new DataView(head.buffer, head.byteOffset, head.byteLength).getUint32(1, false);
      if (this.buffered < ENVELOPE_HEAD + length) return frames;
      const whole = this.take(ENVELOPE_HEAD + length);
      const text = new TextDecoder().decode(whole.subarray(ENVELOPE_HEAD));
      let message: JSONValue;
      try {
        message = text === "" ? {} : JSON.parse(text) as JSONValue;
      } catch {
        message = {};
      }
      frames.push({ end: (whole[0]! & END_STREAM) !== 0, message });
    }
  }

  private peek(count: number): Uint8Array {
    const first = this.chunks[0]!;
    if (first.length >= count) return first.subarray(0, count);
    this.chunks = [concat(this.chunks, this.buffered)];
    return this.chunks[0]!.subarray(0, count);
  }

  private take(count: number): Uint8Array {
    if (this.chunks.length > 1 || this.chunks[0]!.length < count) this.chunks = [concat(this.chunks, this.buffered)];
    const all = this.chunks[0]!;
    const taken = all.subarray(0, count);
    this.buffered -= count;
    this.chunks = this.buffered > 0 ? [all.subarray(count)] : [];
    return taken;
  }
}

function concat(chunks: readonly Uint8Array[], total: number): Uint8Array {
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.length;
  }
  return merged;
}
