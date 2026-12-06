import { t } from "../../../../shared/i18n.ts";

export interface UnixHttpResponse {
  status: number;
  body: string;
}

export async function unixRequest(socket: string, method: "GET" | "POST", path: string, body?: string, timeoutMs = 600_000): Promise<UnixHttpResponse> {
  const payload = body === undefined ? new Uint8Array() : new TextEncoder().encode(body);
  const head = [
    `${method} ${path} HTTP/1.1`,
    "Host: localhost",
    "Connection: close",
    ...(body === undefined ? [] : ["Content-Type: application/json", `Content-Length: ${payload.length}`]),
    "",
    "",
  ].join("\r\n");
  const chunks: Uint8Array[] = [];
  let pending = concat([new TextEncoder().encode(head), payload]);
  const pump = (connection: { write(data: Uint8Array): number }): void => {
    while (pending.length > 0) {
      const written = connection.write(pending);
      if (written <= 0) return;
      pending = pending.subarray(written);
    }
  };
  const raw = await new Promise<Uint8Array>((resolve, reject) => {
    let settled = false;
    const finish = (error?: Error): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (error !== undefined) reject(error);
      else resolve(concat(chunks));
    };
    const timer = setTimeout(() => finish(new Error(t("No response within {timeoutMs}ms", { timeoutMs }))), timeoutMs);
    Bun.connect({
      unix: socket,
      socket: {
        open(connection) {
          pump(connection);
        },
        drain(connection) {
          pump(connection);
        },
        data(connection, data) {
          chunks.push(new Uint8Array(data));
          if (complete(concat(chunks))) {
            connection.end();
            finish();
          }
        },
        close() {
          finish();
        },
        end(connection) {
          connection.end();
        },
        error(_connection, error) {
          finish(error);
        },
        connectError(_connection, error) {
          finish(error);
        },
      },
    }).catch((error: unknown) => finish(error instanceof Error ? error : new Error(String(error))));
  });
  return parseResponse(raw);
}

export function complete(raw: Uint8Array): boolean {
  const split = indexOf(raw, [13, 10, 13, 10]);
  if (split < 0) return false;
  const head = new TextDecoder().decode(raw.subarray(0, split)).toLowerCase();
  const body = raw.subarray(split + 4);
  if (/\r\ntransfer-encoding:[^\r]*chunked/.test(head)) return indexOf(body, [48, 13, 10, 13, 10]) >= 0 && endsWithLastChunk(body);
  const length = /\r\ncontent-length:\s*(\d+)/.exec(head);
  return length !== null && body.length >= Number(length[1]);
}

function endsWithLastChunk(body: Uint8Array): boolean {
  const tail = [48, 13, 10, 13, 10];
  if (body.length < tail.length) return false;
  for (let i = 0; i < tail.length; i += 1) if (body[body.length - tail.length + i] !== tail[i]) return false;
  return body.length === tail.length || body[body.length - tail.length - 1] === 10;
}

function concat(chunks: readonly Uint8Array[]): Uint8Array {
  const out = new Uint8Array(chunks.reduce((sum, chunk) => sum + chunk.length, 0));
  let at = 0;
  for (const chunk of chunks) {
    out.set(chunk, at);
    at += chunk.length;
  }
  return out;
}

export function parseResponse(raw: Uint8Array): UnixHttpResponse {
  const split = indexOf(raw, [13, 10, 13, 10]);
  if (split < 0) throw new Error(t("The HTTP response headers didn't end"));
  const headLines = new TextDecoder().decode(raw.subarray(0, split)).split("\r\n");
  const status = Number(/^HTTP\/1\.[01] (\d{3})/.exec(headLines[0] ?? "")?.[1]);
  if (!Number.isInteger(status)) throw new Error(t("Couldn't read the HTTP status line: {headLines}", { headLines: headLines[0] }));
  const headers = new Map(headLines.slice(1).map((line) => {
    const colon = line.indexOf(":");
    return [line.slice(0, colon).trim().toLowerCase(), line.slice(colon + 1).trim()] as const;
  }));
  let rest = raw.subarray(split + 4);
  if (headers.get("transfer-encoding")?.toLowerCase().includes("chunked")) {
    const parts: Uint8Array[] = [];
    for (;;) {
      const line = indexOf(rest, [13, 10]);
      if (line < 0) break;
      const size = Number.parseInt(new TextDecoder().decode(rest.subarray(0, line)), 16);
      if (!Number.isFinite(size) || size === 0) break;
      parts.push(rest.subarray(line + 2, line + 2 + size));
      rest = rest.subarray(line + 2 + size + 2);
    }
    rest = concat(parts);
  } else {
    const length = Number(headers.get("content-length"));
    if (Number.isInteger(length)) rest = rest.subarray(0, length);
  }
  return { status, body: new TextDecoder().decode(rest) };
}

function indexOf(bytes: Uint8Array, pattern: readonly number[]): number {
  outer: for (let i = 0; i <= bytes.length - pattern.length; i += 1) {
    for (let j = 0; j < pattern.length; j += 1) if (bytes[i + j] !== pattern[j]) continue outer;
    return i;
  }
  return -1;
}
