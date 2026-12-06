import { createHash } from "node:crypto";
import { z } from "zod";
import type { TokenEvent, TokenLedgerFile, TokenLedgers } from "../../../drivers/index.ts";
import type { LocalStore } from "../../core/data/local-store.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { localDayStamp } from "../../../shared/time-text.ts";

export const LEDGER_RETENTION_DAYS = 400;
const DAY_MS = 24 * 60 * 60 * 1000;

const bucketSchema = z.object({
  day: z.string(),
  model: z.string(),
  project: z.string(),
  input: z.number(),
  cacheRead: z.number(),
  cacheWrite: z.number(),
  output: z.number(),
  responses: z.number(),
});
export type LedgerBucket = z.infer<typeof bucketSchema>;

const rowSchema = z.object({
  id: z.string(),
  agent: z.string(),
  path: z.string(),
  size: z.number(),
  modifiedAt: z.number(),
  offset: z.number(),
  keys: z.array(z.string()),
  buckets: z.array(bucketSchema),
});
type LedgerRow = z.infer<typeof rowSchema>;

export interface LedgerSource {
  agent: string;
  ledgers: TokenLedgers;
}

export interface AgentBucket extends LedgerBucket {
  agent: string;
}

export interface LedgerScan {
  files: number;
  read: number;
  failed: number;
  error?: string;
}

function keyHash(agent: string, key: string): string {
  return createHash("sha1").update(`${agent}\n${key}`).digest("base64url").slice(0, 11);
}

function bucketKey(day: string, model: string, project: string): string {
  return `${day}\u0000${model}\u0000${project}`;
}

export class TokenLedger {
  private rows: Map<string, LedgerRow> | undefined;
  private readonly seen = new Set<string>();
  private running: Promise<LedgerScan> | undefined;

  constructor(
    private readonly store: LocalStore,
    private readonly sources: () => readonly LedgerSource[],
    private readonly now: () => Date = () => new Date(),
  ) {}

  buckets(): AgentBucket[] {
    const out: AgentBucket[] = [];
    for (const row of this.load().values()) for (const bucket of row.buckets) out.push({ ...bucket, agent: row.agent });
    return out;
  }

  scan(): Promise<LedgerScan> {
    this.running ??= this.run().finally(() => { this.running = undefined; });
    return this.running;
  }

  private load(): Map<string, LedgerRow> {
    if (this.rows !== undefined) return this.rows;
    const rows = new Map<string, LedgerRow>();
    for (const row of this.store.fetchAll("usageLedger", rowSchema)) {
      rows.set(row.id, row);
      for (const key of row.keys) this.seen.add(key);
    }
    this.rows = rows;
    return rows;
  }

  private async run(): Promise<LedgerScan> {
    const rows = this.load();
    const scan: LedgerScan = { files: 0, read: 0, failed: 0 };
    for (const source of this.sources()) {
      let files: TokenLedgerFile[];
      try {
        files = source.ledgers.list().sort((lhs, rhs) => lhs.modifiedAt - rhs.modifiedAt || (lhs.path < rhs.path ? -1 : 1));
      } catch (error) {
        scan.failed += 1;
        scan.error ??= errorMessage(error);
        continue;
      }
      scan.files += files.length;
      const present = new Set<string>();
      for (const file of files) {
        const id = `${source.agent}:${file.path}`;
        present.add(id);
        const known = rows.get(id);
        if (known !== undefined && known.size === file.size && known.modifiedAt === file.modifiedAt) continue;
        try {
          rows.set(id, await this.read(source, file, id, known));
          scan.read += 1;
        } catch (error) {
          scan.failed += 1;
          scan.error ??= errorMessage(error);
        }
      }
      this.prune(source.agent, present);
    }
    return scan;
  }

  private async read(source: LedgerSource, file: TokenLedgerFile, id: string, known: LedgerRow | undefined): Promise<LedgerRow> {
    const rewritten = known !== undefined && file.size < known.offset;
    const base = rewritten ? undefined : known;
    if (rewritten) for (const key of known.keys) this.seen.delete(key);
    const buckets = new Map<string, LedgerBucket>();
    for (const bucket of base?.buckets ?? []) buckets.set(bucketKey(bucket.day, bucket.model, bucket.project), { ...bucket });
    const added: string[] = [];
    const feed = (event: TokenEvent): void => {
      if (event.key !== undefined) {
        const hash = keyHash(source.agent, event.key);
        if (this.seen.has(hash)) return;
        this.seen.add(hash);
        added.push(hash);
      }
      const day = localDayStamp(new Date(event.at));
      const project = event.project ?? "";
      const key = bucketKey(day, event.model, project);
      let bucket = buckets.get(key);
      if (bucket === undefined) {
        bucket = { day, model: event.model, project, input: 0, cacheRead: 0, cacheWrite: 0, output: 0, responses: 0 };
        buckets.set(key, bucket);
      }
      bucket.input += event.input;
      bucket.cacheRead += event.cacheRead;
      bucket.cacheWrite += event.cacheWrite;
      bucket.output += event.output;
      bucket.responses += 1;
    };
    let offset: number;
    try {
      offset = await source.ledgers.read(file, base?.offset ?? 0, feed);
    } catch (error) {
      for (const hash of added) this.seen.delete(hash);
      if (rewritten) for (const key of known.keys) this.seen.add(key);
      throw error;
    }
    const row: LedgerRow = {
      id, agent: source.agent, path: file.path, size: file.size, modifiedAt: file.modifiedAt, offset,
      keys: [...(base?.keys ?? []), ...added], buckets: [...buckets.values()],
    };
    this.store.upsert("usageLedger", row);
    return row;
  }

  private prune(agent: string, present: ReadonlySet<string>): void {
    const rows = this.load();
    const cutoff = localDayStamp(new Date(this.now().getTime() - LEDGER_RETENTION_DAYS * DAY_MS));
    for (const row of [...rows.values()]) {
      if (row.agent !== agent || present.has(row.id)) continue;
      const newest = row.buckets.reduce((latest, bucket) => (bucket.day > latest ? bucket.day : latest), "");
      if (newest >= cutoff) continue;
      for (const key of row.keys) this.seen.delete(key);
      rows.delete(row.id);
      this.store.delete("usageLedger", row.id);
    }
  }
}
