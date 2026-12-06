import { QUIT_CONTINUATION } from "../../../shared/session/auto-continuation.ts";

export const QUIT_RESUME = {
  ...QUIT_CONTINUATION,
  withinMs: 24 * 60 * 60 * 1000,
  limit: 4,
} as const;

export interface InterruptedTurn {
  at: number;
  resume(automatic: { prompt: string; display: string }): Promise<void>;
  dismiss(): void;
}

export function pickInterrupted(turns: readonly InterruptedTurn[], now: number): { resume: InterruptedTurn[]; dismiss: InterruptedTurn[] } {
  const ordered = [...turns].sort((a, b) => b.at - a.at);
  const resume = ordered.filter((turn) => now - turn.at <= QUIT_RESUME.withinMs).slice(0, QUIT_RESUME.limit);
  return { resume, dismiss: ordered.filter((turn) => !resume.includes(turn)) };
}

export interface SleepWatchTarget {
  id: string;
  turnStartedAt(): number | undefined;
  revision(): number;
  waiting(): boolean;
  continueAfterSleep(): void;
}

export interface SleepWatchInit {
  sessions: () => readonly SleepWatchTarget[];
  now?: () => number;
  tickMs?: number;
  gapMs?: number;
  graceMs?: number;
}

export class SleepWatch {
  private timer: ReturnType<typeof setInterval> | undefined;
  private lastTick: number | undefined;
  private readonly marks = new Map<string, { wokeAt: number; revision: number }>();
  private readonly lastContinued = new Map<string, number>();
  private readonly now: () => number;

  constructor(private readonly init: SleepWatchInit) {
    this.now = init.now ?? Date.now;
  }

  start(): void {
    if (this.timer !== undefined) return;
    this.lastTick = this.now();
    this.timer = setInterval(() => this.tick(), this.init.tickMs ?? 5_000);
    this.timer.unref?.();
  }

  stop(): void {
    if (this.timer !== undefined) clearInterval(this.timer);
    this.timer = undefined;
  }

  tick(at: number = this.now()): void {
    const previous = this.lastTick;
    this.lastTick = at;
    if (previous !== undefined && at - previous > (this.init.gapMs ?? 30_000)) this.woke(previous, at);
    this.settle(at);
  }

  private woke(lastTick: number, wokeAt: number): void {
    const latestSleep = lastTick + (this.init.tickMs ?? 5_000);
    for (const session of this.init.sessions()) {
      const startedAt = session.turnStartedAt();
      if (startedAt === undefined || startedAt > latestSleep) continue;
      this.marks.set(session.id, { wokeAt, revision: session.revision() });
    }
  }

  private settle(at: number): void {
    if (this.marks.size === 0) return;
    const sessions = new Map(this.init.sessions().map((session) => [session.id, session]));
    for (const [id, mark] of [...this.marks]) {
      if (at - mark.wokeAt < (this.init.graceMs ?? 60_000)) continue;
      this.marks.delete(id);
      const session = sessions.get(id);
      if (session === undefined || session.turnStartedAt() === undefined || session.revision() !== mark.revision || session.waiting()) continue;
      const last = this.lastContinued.get(id);
      if (last !== undefined && at - last < 60_000) continue;
      this.lastContinued.set(id, at);
      session.continueAfterSleep();
    }
  }
}
