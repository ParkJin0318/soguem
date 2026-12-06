import type { SessionItemsPatch, SessionItemsSnapshot } from "../../../shared/protocol/sessions.ts";
import type { ConversationItem } from "../../../shared/session/conversation-model.ts";

export interface ItemsState {
  seq: number;
  items: readonly ConversationItem[];
}

export const EMPTY_ITEMS: ItemsState = { seq: -1, items: [] };

export function fromSnapshot(snapshot: SessionItemsSnapshot): ItemsState {
  return { seq: snapshot.seq, items: snapshot.items };
}

export type PatchResult =
  | { kind: "applied"; state: ItemsState }
  | { kind: "stale" }
  | { kind: "gap" };

export function applyPatch(state: ItemsState, patch: SessionItemsPatch): PatchResult {
  if (state.seq < 0) return { kind: "gap" };
  if (patch.seq <= state.seq) return { kind: "stale" };
  if (patch.seq !== state.seq + 1) return { kind: "gap" };

  const changed = new Map<string, ConversationItem>();
  for (const item of patch.upsert) changed.set(item.id, item);

  if (patch.ids === undefined) {
    const next: ConversationItem[] = [];
    for (const item of state.items) {
      const replacement = changed.get(item.id);
      if (replacement === undefined) {
        next.push(item);
      } else {
        next.push(replacement);
        changed.delete(item.id);
      }
    }
    for (const item of changed.values()) next.push(item);
    return { kind: "applied", state: { seq: patch.seq, items: next } };
  }

  const known = new Map<string, ConversationItem>();
  for (const item of state.items) known.set(item.id, item);
  const next: ConversationItem[] = [];
  for (const id of patch.ids) {
    const item = changed.get(id) ?? known.get(id);
    if (item === undefined) return { kind: "gap" };
    next.push(item);
  }
  return { kind: "applied", state: { seq: patch.seq, items: next } };
}

export function settle(snapshot: SessionItemsSnapshot, buffered: readonly SessionItemsPatch[]): { state: ItemsState; gap: boolean } {
  let state = fromSnapshot(snapshot);
  const ordered = [...buffered].sort((lhs, rhs) => lhs.seq - rhs.seq);
  for (const patch of ordered) {
    const result = applyPatch(state, patch);
    if (result.kind === "applied") state = result.state;
    else if (result.kind === "gap") return { state, gap: true };
  }
  return { state, gap: false };
}

type Fetch = () => Promise<SessionItemsSnapshot>;

export class SessionItemsStore {
  private state: ItemsState = EMPTY_ITEMS;
  private readonly listeners = new Set<() => void>();
  private buffered: SessionItemsPatch[] = [];
  private fetching = false;
  private refetchQueued = false;
  private disposed = false;
  private failures = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(private readonly fetch: Fetch) {}

  snapshot = (): ItemsState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  get loaded(): boolean {
    return this.state.seq >= 0;
  }

  dispose(): void {
    this.disposed = true;
    if (this.retryTimer) clearTimeout(this.retryTimer);
  }

  refetch(): void {
    if (this.disposed) return;
    if (this.fetching) {
      this.refetchQueued = true;
      return;
    }
    this.fetching = true;
    this.buffered = [];
    this.fetch().then(
      (snapshot) => {
        this.fetching = false;
        if (this.disposed) return;
        this.failures = 0;
        const { state, gap } = settle(snapshot, this.buffered);
        this.buffered = [];
        this.set(state);
        if (gap || this.refetchQueued) {
          this.refetchQueued = false;
          this.refetch();
        }
      },
      () => {
        this.fetching = false;
        if (this.disposed) return;
        this.refetchQueued = false;
        const delay = Math.min(5000, 300 * 2 ** this.failures);
        this.failures += 1;
        this.retryTimer = setTimeout(() => this.refetch(), delay);
      },
    );
  }

  receive(patch: SessionItemsPatch): void {
    if (this.disposed) return;
    if (this.fetching || !this.loaded) {
      this.buffered.push(patch);
      if (!this.fetching) this.refetch();
      return;
    }
    const result = applyPatch(this.state, patch);
    if (result.kind === "applied") this.set(result.state);
    else if (result.kind === "gap") this.refetch();
  }

  reconcile(headSeq: number): void {
    if (this.fetching || !this.loaded) return;
    if (headSeq > this.state.seq) this.refetch();
  }

  private set(state: ItemsState): void {
    if (state === this.state) return;
    this.state = state;
    for (const listener of this.listeners) listener();
  }
}
