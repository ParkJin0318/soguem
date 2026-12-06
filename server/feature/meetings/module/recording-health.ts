import type { RecordingLevels } from "../ports.ts";

export const STALL_SECONDS = 5;
export const SOUND_HOLD_SECONDS = 10;
const TICK_MS = 1000;

export type RecordingCondition = "ok" | "micLost" | "micGaveUp" | "interrupted";

export interface RecordingHealthState {
  condition: RecordingCondition;
  micActive: boolean;
  systemActive?: boolean;
}

export class RecordingHealthMonitor {
  private readonly onChange: () => void;
  private readonly now: () => number;
  private readonly every: (callback: () => void, ms: number) => () => void;
  private cancelTicker: (() => void) | undefined;
  private running = false;
  private current: RecordingHealthState | undefined;
  private lastSampleAt = 0;
  private lastTickAt = 0;
  private micHeardAt: number | undefined;
  private systemHeardAt: number | undefined;
  private measuresSystem = false;
  private dead = false;
  private gaveUp = false;

  constructor(init: {
    onChange: () => void;
    now?: () => number;
    every?: (callback: () => void, ms: number) => () => void;
  }) {
    this.onChange = init.onChange;
    this.now = init.now ?? (() => Date.now());
    this.every = init.every ?? ((callback, ms) => {
      const timer = setInterval(callback, ms);
      return () => clearInterval(timer);
    });
  }

  get state(): RecordingHealthState | undefined {
    return this.current;
  }

  start(): void {
    this.cancelTicker?.();
    const now = this.now();
    this.running = true;
    this.dead = false;
    this.gaveUp = false;
    this.measuresSystem = false;
    this.micHeardAt = undefined;
    this.systemHeardAt = undefined;
    this.lastSampleAt = now;
    this.lastTickAt = now;
    this.current = undefined;
    this.cancelTicker = this.every(() => this.tick(), TICK_MS);
    this.evaluate(now);
  }

  sample(levels: RecordingLevels): void {
    if (!this.running || this.dead) return;
    const now = this.now();
    this.lastSampleAt = now;
    this.gaveUp = false;
    if (levels.mic > 0) this.micHeardAt = now;
    if (levels.system !== undefined) {
      this.measuresSystem = true;
      if (levels.system > 0) this.systemHeardAt = now;
    }
    this.evaluate(now);
  }

  interrupted(): void {
    if (!this.running || this.dead) return;
    this.dead = true;
    this.cancelTicker?.();
    this.cancelTicker = undefined;
    this.evaluate(this.now());
  }

  micGaveUp(): void {
    if (!this.running || this.dead) return;
    this.gaveUp = true;
    this.evaluate(this.now());
  }

  retrying(): void {
    if (!this.running || this.dead || !this.gaveUp) return;
    this.gaveUp = false;
    this.evaluate(this.now());
  }

  tick(): void {
    if (!this.running || this.dead) return;
    const now = this.now();
    if (now - this.lastTickAt > TICK_MS * 3) this.lastSampleAt = now;
    this.lastTickAt = now;
    this.evaluate(now);
  }

  stop(): void {
    if (!this.running) return;
    this.running = false;
    this.cancelTicker?.();
    this.cancelTicker = undefined;
    this.current = undefined;
    this.onChange();
  }

  private evaluate(now: number): void {
    const heard = (at: number | undefined) => at !== undefined && now - at < SOUND_HOLD_SECONDS * 1000;
    const next: RecordingHealthState = {
      condition: this.dead ? "interrupted"
        : now - this.lastSampleAt >= STALL_SECONDS * 1000 ? (this.gaveUp ? "micGaveUp" : "micLost") : "ok",
      micActive: heard(this.micHeardAt),
      ...(this.measuresSystem ? { systemActive: heard(this.systemHeardAt) } : {}),
    };
    const previous = this.current;
    if (
      previous !== undefined && previous.condition === next.condition
      && previous.micActive === next.micActive && previous.systemActive === next.systemActive
    ) return;
    this.current = next;
    this.onChange();
  }
}
