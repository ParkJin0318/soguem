import type { Embedder } from "./embedder.ts";
import type { IndexDocument, KnowledgeIndex } from "./knowledge-index.ts";

export const DEFAULT_DUTY = 0.5;
export const DEFAULT_BATCH = 8;
const PAUSE_POLL_MS = 10_000;
const YIELD_POLL_MS = 50;

export interface SyncResult {
  added: number;
  changed: number;
  removed: number;
}

export async function syncSource(
  index: KnowledgeIndex,
  source: string,
  entries: readonly { ref: string; hash: string }[],
  load: (ref: string) => Promise<IndexDocument | undefined> | IndexDocument | undefined,
): Promise<SyncResult> {
  const stored = index.hashes(source);
  const result: SyncResult = { added: 0, changed: 0, removed: 0 };
  const seen = new Set<string>();
  for (const entry of entries) {
    seen.add(entry.ref);
    const before = stored.get(entry.ref);
    if (before === entry.hash) continue;
    const doc = await load(entry.ref);
    if (doc === undefined) {
      if (before !== undefined) {
        index.remove(source, entry.ref);
        result.removed += 1;
      }
      continue;
    }
    index.put(doc);
    if (before === undefined) result.added += 1;
    else result.changed += 1;
  }
  for (const ref of stored.keys()) {
    if (seen.has(ref)) continue;
    index.remove(source, ref);
    result.removed += 1;
  }
  return result;
}

export interface EmbeddingQueueInit {
  index: KnowledgeIndex;
  embedder: () => Embedder | undefined;
  pauseReason?: () => string | undefined;
  yielding?: () => boolean;
  duty?: number;
  batch?: number;
  sleep?: (ms: number) => Promise<void>;
  now?: () => number;
  onChange?: () => void;
  onError?: (error: unknown) => void;
}

export interface EmbeddingProgress {
  running: boolean;
  paused?: string;
  embedded: number;
  busySeconds: number;
}

export class EmbeddingQueue {
  private running: Promise<void> | undefined;
  private again = false;
  private stopped = false;
  private pausedReason: string | undefined;
  private embeddedCount = 0;
  private busy = 0;

  constructor(private readonly init: EmbeddingQueueInit) {}

  progress(): EmbeddingProgress {
    return {
      running: this.running !== undefined,
      ...(this.pausedReason !== undefined ? { paused: this.pausedReason } : {}),
      embedded: this.embeddedCount,
      busySeconds: Math.round(this.busy * 10) / 10,
    };
  }

  kick(): Promise<void> {
    if (this.stopped) return Promise.resolve();
    if (this.running !== undefined) {
      this.again = true;
      return this.running;
    }
    this.running = this.loop().finally(() => {
      this.running = undefined;
      this.init.onChange?.();
      if (this.again && !this.stopped) {
        this.again = false;
        void this.kick();
      }
    });
    this.init.onChange?.();
    return this.running;
  }

  stop(): void {
    this.stopped = true;
  }

  private async loop(): Promise<void> {
    const sleep = this.init.sleep ?? ((ms: number) => Bun.sleep(ms));
    const now = this.init.now ?? (() => performance.now());
    const duty = Math.min(1, Math.max(0.05, this.init.duty ?? DEFAULT_DUTY));
    const size = this.init.batch ?? DEFAULT_BATCH;
    while (!this.stopped) {
      const embedder = this.init.embedder();
      if (embedder === undefined) return;
      const reason = this.init.pauseReason?.();
      if (reason !== undefined) {
        if (this.pausedReason !== reason) {
          this.pausedReason = reason;
          this.init.onChange?.();
        }
        await sleep(PAUSE_POLL_MS);
        continue;
      }
      if (this.pausedReason !== undefined) {
        this.pausedReason = undefined;
        this.init.onChange?.();
      }
      if (this.init.yielding?.() === true) {
        await sleep(YIELD_POLL_MS);
        continue;
      }
      this.init.index.useModel(embedder.modelID, embedder.dim);
      const batch = this.init.index.pendingEmbeddings(size);
      if (batch.length === 0) {
        this.init.index.collectGarbage();
        return;
      }
      const started = now();
      let vectors: Float32Array[];
      try {
        vectors = await embedder.documents(batch);
      } catch (error) {
        this.init.onError?.(error);
        return;
      }
      const elapsed = now() - started;
      this.busy += elapsed / 1000;
      this.init.index.putVectors(batch.map((item, i) => ({ key: item.key, vector: vectors[i]! })));
      this.embeddedCount += batch.length;
      this.init.onChange?.();
      if (duty < 1) await sleep(elapsed * (1 / duty - 1));
    }
  }
}
