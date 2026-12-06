import { totalmem } from "node:os";
import type { SessionHead } from "../../../shared/protocol/sessions.ts";

export function defaultSessionCap(): number {
  return Math.max(6, Math.floor(totalmem() / (3 * 1024 ** 3)));
}

export class SessionTimes {
  private readonly signature = new Map<string, string>();
  private readonly activeAt = new Map<string, number>();
  private readonly turnAt = new Map<string, number>();
  private readonly createdAt = new Map<string, number>();

  constructor(private readonly now: () => number = Date.now) {}

  launched(id: string): void {
    const at = this.now();
    this.activeAt.set(id, at);
    this.turnAt.set(id, at);
    this.createdAt.set(id, at);
  }

  inherit(fromID: string, toID: string): void {
    const createdAt = this.createdAt.get(fromID);
    const turnAt = this.turnAt.get(fromID);
    if (createdAt !== undefined) this.createdAt.set(toID, createdAt);
    if (turnAt !== undefined) this.turnAt.set(toID, turnAt);
  }

  note(id: string, head: Pick<SessionHead, "phase" | "itemCount" | "status">): boolean {
    const turnStartedAt = head.status.turnStartedAt;
    if (turnStartedAt !== undefined && turnStartedAt > (this.turnAt.get(id) ?? 0)) this.turnAt.set(id, turnStartedAt);
    const signature = `${head.phase.kind}:${head.itemCount}`;
    if (this.signature.get(id) === signature) return false;
    this.signature.set(id, signature);
    this.activeAt.set(id, this.now());
    return true;
  }

  activity(id: string): { createdAt?: number; activeAt?: number } {
    const createdAt = this.createdAt.get(id);
    const activeAt = this.turnAt.get(id);
    return { ...(createdAt !== undefined ? { createdAt } : {}), ...(activeAt !== undefined ? { activeAt } : {}) };
  }

  lastActiveAt(id: string): number {
    return this.activeAt.get(id) ?? 0;
  }

  retain(ids: ReadonlySet<string>): void {
    for (const record of [this.signature, this.activeAt, this.turnAt, this.createdAt]) {
      for (const id of [...record.keys()]) if (!ids.has(id)) record.delete(id);
    }
  }
}

interface Capped {
  id: string;
  isRunning: boolean;
  phase: { kind: string };
}

export function sessionsOverCap<S extends Capped>(
  sessions: readonly S[], keep: S, cap: number, times: SessionTimes, held: (session: S) => boolean = () => false,
): S[] {
  const running = sessions.filter((session) => session.isRunning);
  const excess = running.length - cap;
  if (excess <= 0) return [];
  return running
    .filter((session) => session !== keep && session.phase.kind === "ready" && !held(session))
    .sort((a, b) => times.lastActiveAt(a.id) - times.lastActiveAt(b.id))
    .slice(0, excess);
}
