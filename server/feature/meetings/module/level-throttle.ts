const LEVEL_INTERVAL_MS = 50;

export class LevelThrottle {
  private readonly emit: (level: number) => void;
  private readonly now: () => number;
  private readonly setTimer: (callback: () => void, ms: number) => () => void;
  private lastAt = Number.NEGATIVE_INFINITY;
  private held: number | undefined;
  private cancelTimer: (() => void) | undefined;

  constructor(init: {
    emit: (level: number) => void;
    now?: () => number;
    setTimer?: (callback: () => void, ms: number) => () => void;
  }) {
    this.emit = init.emit;
    this.now = init.now ?? (() => Date.now());
    this.setTimer = init.setTimer ?? ((callback, ms) => {
      const timer = setTimeout(callback, ms);
      return () => clearTimeout(timer);
    });
  }

  push(level: number): void {
    const now = this.now();
    if (now - this.lastAt >= LEVEL_INTERVAL_MS && this.held === undefined) {
      this.lastAt = now;
      this.emit(level);
      return;
    }
    this.held = Math.max(this.held ?? 0, level);
    this.cancelTimer ??= this.setTimer(() => this.flush(), Math.max(0, LEVEL_INTERVAL_MS - (now - this.lastAt)));
  }

  private flush(): void {
    this.cancelTimer = undefined;
    const level = this.held;
    this.held = undefined;
    if (level === undefined) return;
    this.lastAt = this.now();
    this.emit(level);
  }

  stop(): void {
    this.cancelTimer?.();
    this.cancelTimer = undefined;
    this.held = undefined;
    this.lastAt = Number.NEGATIVE_INFINITY;
  }
}
