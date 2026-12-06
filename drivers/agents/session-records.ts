export interface SessionRecord {
  ref: string;
  path: string;
  modifiedAt: number;
  size: number;
  directory: string;
  title?: string;
  cwd?: string;
}

export interface SessionRecordTurn {
  at?: string;
  human: string;
  reply: string;
}

export interface SessionRecordTranscript {
  title?: string;
  cwd?: string;
  turns: SessionRecordTurn[];
  startedAt?: string;
  endedAt?: string;
}

export interface SessionRecords {
  list(since: number): SessionRecord[];
  head(record: SessionRecord): { title?: string; cwd?: string };
  read(record: SessionRecord): Promise<SessionRecordTranscript>;
}

export const TEMP_CWD = /^\/(?:private\/)?var\/folders\/.+?\/T\//;

export async function eachLine(path: string, feed: (line: string) => void): Promise<void> {
  const decoder = new TextDecoder();
  let rest = "";
  for await (const chunk of Bun.file(path).stream()) {
    const text = rest + decoder.decode(chunk, { stream: true });
    const lines = text.split("\n");
    rest = lines.pop() ?? "";
    for (const line of lines) feed(line);
  }
  rest += decoder.decode();
  if (rest !== "") feed(rest);
}
