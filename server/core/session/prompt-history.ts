import { createHash } from "node:crypto";
import { appendFileSync, closeSync, existsSync, fstatSync, mkdirSync, openSync, readFileSync, readSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const RECENT_LIMIT = 100;
const SEARCH_LIMIT = 1_000;
const TAIL_BYTES = 2 * 1024 * 1024;
const INLINE_PASTE_LIMIT = 1024;

export interface PromptHistoryEntry {
  display: string;
  project: string;
  sessionID?: string;
  timestamp: number;
  pastes?: Readonly<Record<number, string>>;
}

export interface PromptActivity {
  timestamp: number;
  project?: string;
  sessionID?: string;
}

export interface RecalledPrompt {
  display: string;
  pastes?: Record<number, string>;
}

export class PromptHistory {
  constructor(private readonly path: string) {}

  static at(home: string): PromptHistory {
    return new PromptHistory(join(home, ".claude", "history.jsonl"));
  }

  private get pasteCache(): string {
    return join(dirname(this.path), "paste-cache");
  }

  recent(project: string, limit = RECENT_LIMIT): RecalledPrompt[] {
    return this.read((recordProject) => recordProject === project).slice(-limit);
  }

  everywhere(limit = SEARCH_LIMIT): RecalledPrompt[] {
    return this.read(() => true).slice(-limit);
  }

  activity(since: number): PromptActivity[] {
    let text: string;
    try {
      text = readFileSync(this.path, "utf8");
    } catch {
      return [];
    }
    const out: PromptActivity[] = [];
    for (const line of text.split("\n")) {
      if (line === "") continue;
      let record: unknown;
      try {
        record = JSON.parse(line);
      } catch {
        continue;
      }
      if (typeof record !== "object" || record === null) continue;
      const { timestamp, project, sessionId } = record as { timestamp?: unknown; project?: unknown; sessionId?: unknown };
      if (typeof timestamp !== "number" || !Number.isFinite(timestamp) || timestamp < since) continue;
      out.push({
        timestamp,
        ...(typeof project === "string" ? { project } : {}),
        ...(typeof sessionId === "string" ? { sessionID: sessionId } : {}),
      });
    }
    return out;
  }

  append(entry: PromptHistoryEntry): void {
    mkdirSync(dirname(this.path), { recursive: true });
    const record = {
      display: entry.display, pastedContents: this.pastedContents(entry), timestamp: entry.timestamp, project: entry.project,
      ...(entry.sessionID !== undefined ? { sessionId: entry.sessionID } : {}),
    };
    appendFileSync(this.path, `${JSON.stringify(record)}\n`);
  }

  private pastedContents(entry: PromptHistoryEntry): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    for (const [key, content] of Object.entries(entry.pastes ?? {})) {
      const id = Number(key);
      if (!entry.display.includes(`[Pasted text #${id}`)) continue;
      if (content.length <= INLINE_PASTE_LIMIT) {
        out[key] = { id, type: "text", content };
        continue;
      }
      const hash = createHash("sha256").update(content).digest("hex").slice(0, 16);
      try {
        mkdirSync(this.pasteCache, { recursive: true });
        const file = join(this.pasteCache, `${hash}.txt`);
        if (!existsSync(file)) writeFileSync(file, content);
        out[key] = { id, type: "text", contentHash: hash };
      } catch {
        out[key] = { id, type: "text", content };
      }
    }
    return out;
  }

  private read(include: (project: unknown) => boolean): RecalledPrompt[] {
    const prompts: RecalledPrompt[] = [];
    for (const line of this.tailLines()) {
      let record: unknown;
      try {
        record = JSON.parse(line);
      } catch {
        continue;
      }
      if (typeof record !== "object" || record === null) continue;
      const { display, project, pastedContents } = record as { display?: unknown; project?: unknown; pastedContents?: unknown };
      if (!include(project) || typeof display !== "string" || display.trim() === "") continue;
      if (prompts.at(-1)?.display === display) continue;
      const pastes = this.recallPastes(pastedContents);
      prompts.push({ display, ...(pastes !== undefined ? { pastes } : {}) });
    }
    return prompts;
  }

  private recallPastes(pastedContents: unknown): Record<number, string> | undefined {
    if (typeof pastedContents !== "object" || pastedContents === null) return undefined;
    const pastes: Record<number, string> = {};
    for (const [key, value] of Object.entries(pastedContents)) {
      if (typeof value !== "object" || value === null) continue;
      const { type, content, contentHash } = value as { type?: unknown; content?: unknown; contentHash?: unknown };
      if (type !== "text") continue;
      if (typeof content === "string") pastes[Number(key)] = content;
      else if (typeof contentHash === "string" && /^[0-9a-f]{16}$/.test(contentHash)) {
        try {
          pastes[Number(key)] = readFileSync(join(this.pasteCache, `${contentHash}.txt`), "utf8");
        } catch {
        }
      }
    }
    return Object.keys(pastes).length === 0 ? undefined : pastes;
  }

  private tailLines(): string[] {
    let fd: number;
    try {
      fd = openSync(this.path, "r");
    } catch {
      return [];
    }
    try {
      const size = fstatSync(fd).size;
      const length = Math.min(size, TAIL_BYTES);
      const buffer = Buffer.alloc(length);
      readSync(fd, buffer, 0, length, size - length);
      const lines = buffer.toString("utf8").split("\n");
      if (length < size) lines.shift();
      return lines.filter((line) => line !== "");
    } finally {
      closeSync(fd);
    }
  }
}
