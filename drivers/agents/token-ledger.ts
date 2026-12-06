export interface TokenLedgerFile {
  path: string;
  size: number;
  modifiedAt: number;
}

export interface TokenEvent {
  at: number;
  model: string;
  project?: string;
  key?: string;
  input: number;
  cacheRead: number;
  cacheWrite: number;
  output: number;
}

export interface TokenLedgers {
  list(): TokenLedgerFile[];
  read(file: TokenLedgerFile, from: number, feed: (event: TokenEvent) => void): Promise<number>;
}

const NEWLINE = 10;

export async function eachLineFrom(path: string, from: number, feed: (line: Buffer) => void): Promise<number> {
  let offset = from;
  let pending: Buffer[] = [];
  let pendingBytes = 0;
  for await (const chunk of Bun.file(path).slice(from).stream()) {
    const data = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    let start = 0;
    for (;;) {
      const end = data.indexOf(NEWLINE, start);
      if (end === -1) break;
      const piece = data.subarray(start, end);
      const line = pending.length === 0 ? piece : Buffer.concat([...pending, piece]);
      offset += pendingBytes + piece.length + 1;
      pending = [];
      pendingBytes = 0;
      feed(line);
      start = end + 1;
    }
    if (start < data.length) {
      const rest = Buffer.from(data.subarray(start));
      pending.push(rest);
      pendingBytes += rest.length;
    }
  }
  return offset;
}

export function tokenCount(value: unknown): number {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0;
}
